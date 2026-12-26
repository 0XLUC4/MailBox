//! Reading pane: action bar, subject, the other messages of the conversation (collapsed, click to
//! show one), then the shown message: header, attachments and its body filling the rest. HTML
//! bodies are shown exactly as sent by the system web engine on Windows (see `webview`), plain
//! text and other platforms use our renderer. Remote pictures follow the Mail privacy setting.

use crate::settings::{i18n::translate, prefs, tr};
use mailbox_core::dates::LocalizedFormat;
use mailbox_core::settings::Language;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use chrono::Local;
use gpui::component::Sizable as _;
use gpui::component::button::{Button as KitButton, ButtonVariants as _};
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui::prelude::FluentBuilder as _;
use gpui::*;
use mailbox_core::{
    Address, Attachment, Command, Folder, FolderRole, Id, Importance, Message, Store, mail_ops,
};

use super::attachment_preview::{self, Kind, Preview};
use super::html::{self, Block, RenderContext};
#[cfg(any(windows, target_os = "macos"))]
use super::webview::{self, MailWebView, WebEvent};
use super::{ComposeKind, message_menu, message_window, ops, sender_card};
use crate::app_state::AppState;
use crate::components::{
    Avatar, Badge, Button, EmptyState, Icon, IconButton, IconName, avatar_color, toolbar_separator,
    tooltip_above,
};
use crate::sync_bridge::MissingBody;
use crate::theme::{
    ICON_SIZE_SM, RADIUS_LG, RADIUS_MD, SPACE_1, SPACE_2, SPACE_3, SPACE_4, SPACE_6, TEXT_MD,
    TEXT_SM, TEXT_XL, TEXT_XS, Theme, hex, theme,
};
#[cfg(any(windows, target_os = "macos"))]
use mailbox_window_handle::ParentWindow;

/// Which message the pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSource {
    /// Follows the selection in `AppState` (main window).
    Selected,
    /// A fixed message (pop-out window).
    Fixed(Id),
}

/// The message shown in full, its conversation (newest first, without bodies) and their folder
/// roles.
type LoadedThread = (Rc<Message>, Rc<Vec<Message>>, Rc<HashMap<Id, FolderRole>>);

/// [`LoadedThread`] of a message (and the one viewed instead) at a `Store::revision`: render runs on every frame, the
/// store is read again only when the message or the store content changes.
struct ThreadCache {
    key: (Id, Option<Id>, (u64, i64)),
    loaded: Option<LoadedThread>,
}

pub struct ReadingPaneView {
    state: Entity<AppState>,
    source: PaneSource,
    /// Messages whose remote pictures the user allowed.
    show_pictures: HashSet<Id>,
    /// Messages whose page asked for remote content while it was blocked (from the webview).
    #[cfg(any(windows, target_os = "macos"))]
    blocked: HashSet<Id>,
    /// Conversation message the user clicked to show instead of the selected one…
    viewing: Option<Id>,
    /// …while this message is selected.
    viewing_for: Option<Id>,
    expanded: bool,
    thread_cache: Option<ThreadCache>,
    /// Available CSS viewport, excluding the reader padding.
    body_width: u16,
    /// Parsed bodies by message id, with the body length used to detect edits.
    bodies: HashMap<Id, (usize, Rc<Vec<Block>>)>,
    /// Attachments an HTML body shows inline (`cid:`), by message id (with the body length):
    /// not listed again above the body.
    inline_parts: HashMap<Id, (usize, Rc<HashSet<String>>)>,
    /// Previews of the shown message's attachments, by message id and file name.
    previews: HashMap<(Id, String), Preview>,
    /// Whether an HTML body loads remote content, by message id (with the body length).
    #[cfg(any(windows, target_os = "macos"))]
    remote: HashMap<Id, (usize, bool)>,
    /// Whether an HTML body sets its own colors, by message id (with the body length).
    #[cfg(any(windows, target_os = "macos"))]
    own_colors: HashMap<Id, (usize, bool)>,
    #[cfg(any(windows, target_os = "macos"))]
    web: Option<Rc<MailWebView>>,
    /// WebView2 could not start: HTML goes through our renderer.
    #[cfg(any(windows, target_os = "macos"))]
    web_failed: bool,
    #[cfg(any(windows, target_os = "macos"))]
    web_creating: bool,
    /// Zoom of the message body in the web view (1.0 = 100%), the same for every message.
    zoom: f64,
    _subscription: Subscription,
}

/// Zoom levels of the message body.
const ZOOM_LEVELS: [f64; 9] = [0.67, 0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2.];

fn human_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1_048_576 => format!("{:.1} MB", b as f64 / 1_048_576.),
        b if b >= 1024 => format!("{} KB", b / 1024),
        b => format!("{b} B"),
    }
}

/// Icon of an attachment's kind, from its MIME type or else its extension (mail clients often
/// send `application/octet-stream`).
fn attachment_icon(attachment: &Attachment) -> IconName {
    let mime = attachment.mime.to_ascii_lowercase();
    let extension = attachment
        .name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    let is = |mimes: &[&str], extensions: &[&str]| {
        mimes.iter().any(|m| mime.contains(m)) || extensions.contains(&extension.as_str())
    };
    if mime.starts_with("image/") || is(&[], &["png", "jpg", "jpeg", "gif", "webp", "heic"]) {
        IconName::Image
    } else if is(
        &["spreadsheet", "excel", "csv"],
        &["xls", "xlsx", "ods", "csv", "numbers"],
    ) {
        IconName::FileSpreadsheet
    } else if is(
        &["zip", "compressed", "x-7z", "x-rar", "gzip", "x-tar"],
        &["zip", "7z", "rar", "gz", "tar"],
    ) {
        IconName::FileArchive
    } else if mime.starts_with("audio/") || is(&[], &["mp3", "wav", "m4a", "ogg", "flac"]) {
        IconName::FileMusic
    } else if mime.starts_with("video/") || is(&[], &["mp4", "mov", "avi", "mkv", "webm"]) {
        IconName::FilePlay
    } else if is(&["calendar"], &["ics"]) {
        IconName::CalendarDays
    } else if mime.starts_with("text/")
        || is(
            &["pdf", "word", "document", "presentation", "rtf"],
            &[
                "pdf", "doc", "docx", "odt", "rtf", "txt", "ppt", "pptx", "key", "pages",
            ],
        )
    {
        IconName::FileText
    } else {
        IconName::File
    }
}

impl ReadingPaneView {
    pub fn new(
        state: Entity<AppState>,
        source: PaneSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.observe_in(&state, window, |_this, _, _window, cx| {
            // The pane may not be drawn any more (other module, reading pane off…).
            #[cfg(any(windows, target_os = "macos"))]
            if let Some(web) = &_this.web {
                webview::hide_unless_painted(web, _window);
            }
            cx.notify()
        });
        Self {
            state,
            source,
            show_pictures: HashSet::new(),
            #[cfg(any(windows, target_os = "macos"))]
            blocked: HashSet::new(),
            viewing: None,
            viewing_for: None,
            expanded: false,
            thread_cache: None,
            body_width: 1024,
            bodies: HashMap::new(),
            inline_parts: HashMap::new(),
            previews: HashMap::new(),
            #[cfg(any(windows, target_os = "macos"))]
            remote: HashMap::new(),
            #[cfg(any(windows, target_os = "macos"))]
            own_colors: HashMap::new(),
            #[cfg(any(windows, target_os = "macos"))]
            web: None,
            #[cfg(any(windows, target_os = "macos"))]
            web_failed: false,
            #[cfg(any(windows, target_os = "macos"))]
            web_creating: false,
            zoom: 1.,
            _subscription: subscription,
        }
    }

    fn current_id(&self, cx: &App) -> Option<Id> {
        match self.source {
            PaneSource::Selected => self.state.read(cx).selected_message(),
            PaneSource::Fixed(id) => Some(id),
        }
    }

    /// The message `id` with its conversation, from [`ThreadCache`] or the store.
    fn load_thread(&mut self, id: Id, cx: &App) -> Option<LoadedThread> {
        let store = self.state.read(cx).store();
        let revision = store.revision().ok();
        if let (Some(cache), Some(revision)) = (&self.thread_cache, revision)
            && cache.key == (id, self.viewing, revision)
        {
            return cache.loaded.clone();
        }
        let loaded = store
            .get::<Message>(id)
            .ok()
            .flatten()
            .map(|message| read_thread(store, message, self.viewing));
        if let Some((_, thread, _)) = &loaded {
            // Parsed bodies of messages no longer shown are dropped, not kept for the session.
            let shown: HashSet<Id> = thread.iter().map(|m| m.id).collect();
            self.bodies.retain(|id, _| shown.contains(id));
            self.inline_parts.retain(|id, _| shown.contains(id));
        }
        if let Some(revision) = revision {
            self.thread_cache = Some(ThreadCache {
                key: (id, self.viewing, revision),
                loaded: loaded.clone(),
            });
        }
        loaded
    }

    fn blocks(&mut self, message: &Message) -> Rc<Vec<Block>> {
        let source = message.body_html.as_deref().unwrap_or(&message.body_text);
        if let Some((len, blocks)) = self.bodies.get(&message.id)
            && *len == source.len()
        {
            return blocks.clone();
        }
        let mut blocks = match &message.body_html {
            Some(body) if !body.trim().is_empty() => html::parse_at_width(body, self.body_width),
            _ => html::parse_plain(&message.body_text),
        };
        crate::attachments::resolve_inline_images(message, &mut blocks);
        let blocks = Rc::new(blocks);
        self.bodies
            .insert(message.id, (source.len(), blocks.clone()));
        blocks
    }

    fn action_bar(
        &self,
        message: &Message,
        in_role: Option<FolderRole>,
        reload: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = message.id;
        let flagged = message.flags.flagged;
        let read = message.flags.read;
        let compose = |kind: ComposeKind, state: Entity<AppState>| {
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                ops::compose_from(&state, id, kind, window, cx)
            }
        };
        let (s_flag, s_read, s_archive, s_delete, s_more) = (
            self.state.clone(),
            self.state.clone(),
            self.state.clone(),
            self.state.clone(),
            self.state.clone(),
        );
        let text_state = self.state.clone();
        let popout_state = self.state.clone();
        let show_popout = self.source == PaneSource::Selected;

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap(SPACE_1)
            .h(px(44.))
            .px(SPACE_3)
            .border_b_1()
            .border_color(theme(cx).border_subtle)
            .when(in_role == Some(FolderRole::Drafts), |el| {
                let state = self.state.clone();
                el.child(
                    Button::new("edit-draft")
                        .primary()
                        .compact()
                        .icon(IconName::SquarePen)
                        .label(tr(cx, "Edit draft"))
                        .on_click(move |_, window, cx| {
                            crate::compose::edit_draft(&state, id, window, cx)
                        }),
                )
            })
            .child(
                Button::new("reply")
                    .ghost()
                    .compact()
                    .icon(IconName::Reply)
                    .label(tr(cx, "Reply"))
                    .on_click(compose(ComposeKind::Reply, self.state.clone())),
            )
            .child(
                Button::new("reply-all")
                    .ghost()
                    .compact()
                    .icon(IconName::ReplyAll)
                    .label(tr(cx, "Reply all"))
                    .on_click(compose(ComposeKind::ReplyAll, self.state.clone())),
            )
            .child(
                Button::new("forward")
                    .ghost()
                    .compact()
                    .icon(IconName::Forward)
                    .label(tr(cx, "Forward"))
                    .on_click(compose(ComposeKind::Forward, self.state.clone())),
            )
            .child(toolbar_separator(cx))
            .when(in_role != Some(FolderRole::Archive), |el| {
                el.child(
                    IconButton::new("pane-archive", IconName::Archive)
                        .tooltip_above()
                        .tooltip(tr(cx, "Archive"))
                        .on_click(move |_, _, cx| {
                            ops::move_to_role(&s_archive, vec![id], FolderRole::Archive, cx)
                        }),
                )
            })
            .child(
                IconButton::new("pane-delete", IconName::Trash)
                    .tooltip_above()
                    .tooltip(tr(
                        cx,
                        if in_role == Some(FolderRole::Trash) {
                            "Delete permanently"
                        } else {
                            "Delete"
                        },
                    ))
                    .on_click(move |_, window, cx| ops::delete(&s_delete, vec![id], window, cx)),
            )
            .child(
                IconButton::new("pane-flag", IconName::Flag)
                    .active(flagged)
                    .tooltip_above()
                    .tooltip(tr(cx, if flagged { "Clear flag" } else { "Flag" }))
                    .on_click(move |_, _, cx| ops::set_flag(&s_flag, vec![id], !flagged, cx)),
            )
            .child(
                IconButton::new(
                    "pane-read",
                    if read {
                        IconName::Mail
                    } else {
                        IconName::MailOpen
                    },
                )
                .tooltip_above()
                .tooltip(tr(
                    cx,
                    if read {
                        "Mark as unread"
                    } else {
                        "Mark as read"
                    },
                ))
                .on_click(move |_, _, cx| ops::set_read(&s_read, vec![id], !read, cx)),
            )
            .child(
                KitButton::new("pane-more")
                    .ghost()
                    .small()
                    .icon(IconName::Ellipsis)
                    .tooltip(tr(cx, "More actions"))
                    .dropdown_menu(move |menu, window, cx| {
                        let state = text_state.clone();
                        let menu = menu.item(
                            PopupMenuItem::new(tr(cx, "Copy text"))
                                .icon(IconName::Copy)
                                .on_click(move |_, _, cx| {
                                    let text = state
                                        .read(cx)
                                        .store()
                                        .get::<Message>(id)
                                        .ok()
                                        .flatten()
                                        .map(|message| match &message.body_html {
                                            Some(body) => html::to_text(&html::parse(body)),
                                            None => message.body_text,
                                        });
                                    if let Some(text) = text {
                                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                                    }
                                }),
                        );
                        message_menu::build(menu, &s_more, vec![id], Some(id), window, cx)
                    }),
            )
            .child(div().flex_1())
            .when(cfg!(any(windows, target_os = "macos")), |el| {
                el.child(self.zoom_control(cx))
            })
            .when(reload, |el| {
                el.child(
                    IconButton::new("reload-pictures", IconName::RefreshCw)
                        .tooltip(tr(cx, "Reload pictures"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some((_, blocks)) = this.bodies.get(&id) {
                                html::reload_pictures(blocks, cx);
                                cx.notify();
                            }
                        })),
                )
            })
            .when(show_popout, |el| {
                el.child(
                    IconButton::new("pane-popout", IconName::SquareArrowOutUpRight)
                        .tooltip_above()
                        .tooltip(tr(cx, "Open in new window"))
                        .on_click(move |_, _, cx| {
                            message_window::open(popout_state.clone(), id, cx)
                        }),
                )
            })
    }

    /// Zoom out, current zoom (click: 100%), zoom in.
    fn zoom_control(&self, cx: &mut Context<Self>) -> Div {
        let percent = format!("{}%", (self.zoom * 100.).round());
        div()
            .flex()
            .flex_row()
            .items_center()
            .child(
                IconButton::new("zoom-out", IconName::ZoomOut)
                    .tooltip_above()
                    .tooltip(tr(cx, "Zoom out"))
                    .on_click(cx.listener(|this, _, _, cx| this.step_zoom(-1, cx))),
            )
            .child(
                Button::new("zoom-reset")
                    .ghost()
                    .compact()
                    .label(percent)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.zoom = 1.;
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new("zoom-in", IconName::ZoomIn)
                    .tooltip_above()
                    .tooltip(tr(cx, "Zoom in"))
                    .on_click(cx.listener(|this, _, _, cx| this.step_zoom(1, cx))),
            )
    }

    /// Moves to the next (`1`) or previous (`-1`) zoom level.
    fn step_zoom(&mut self, step: i32, cx: &mut Context<Self>) {
        let current = ZOOM_LEVELS
            .iter()
            .position(|level| (level - self.zoom).abs() < 0.001)
            .unwrap_or(3) as i32;
        let next = (current + step).clamp(0, ZOOM_LEVELS.len() as i32 - 1);
        self.zoom = ZOOM_LEVELS[next as usize];
        cx.notify();
    }

    fn subject_header(&self, message: &Message, t: &Theme, cx: &App) -> Div {
        let store = self.state.read(cx).store();
        let colors: HashMap<String, u32> = store
            .list_categories()
            .unwrap_or_default()
            .into_iter()
            .map(|c| (c.name, c.color))
            .collect();
        let due = mail_ops::flag_due(store, message.id).ok().flatten();
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(SPACE_2)
                    .when(message.importance == Importance::High, |el| {
                        el.child(
                            div().pt(px(5.)).child(
                                Icon::new(IconName::CircleAlert)
                                    .size(px(16.))
                                    .text_color(t.danger),
                            ),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(TEXT_XL)
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if message.subject.is_empty() {
                                tr(cx, "(no subject)").to_owned()
                            } else {
                                message.subject.clone()
                            }),
                    ),
            )
            .when(
                !message.categories.is_empty() || message.flags.flagged || message.flags.pinned,
                |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(SPACE_1)
                            .when(message.flags.pinned, |el| {
                                el.child(Badge::new(tr(cx, "Pinned")).color(t.accent))
                            })
                            .when(message.flags.flagged, |el| {
                                let label = match due {
                                    Some(due) => format!(
                                        "{} - {}",
                                        tr(cx, "Follow up"),
                                        due.format_in(prefs(cx).language, "%a %d %b")
                                    ),
                                    None => tr(cx, "Follow up").into(),
                                };
                                el.child(Badge::new(label).color(t.danger))
                            })
                            .children(message.categories.iter().map(|name| {
                                let color = colors
                                    .get(name)
                                    .map_or_else(|| avatar_color(name), |c| hex(*c));
                                Badge::new(name.clone()).color(color)
                            })),
                    )
                },
            )
    }

    fn pictures_bar(&self, id: Id, sender: &str, t: &Theme, cx: &mut Context<Self>) -> Div {
        let (state, key) = (self.state.clone(), pictures_key(sender));
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(SPACE_2)
            .px(SPACE_3)
            .py(SPACE_2)
            .rounded(RADIUS_MD)
            .bg(t.warning.alpha(if t.is_dark { 0.14 } else { 0.1 }))
            .border_1()
            .border_color(t.warning.alpha(0.3))
            .text_size(TEXT_SM)
            .child(
                Icon::new(IconName::ShieldAlert)
                    .size(ICON_SIZE_SM)
                    .text_color(t.warning),
            )
            .child(
                div()
                    .flex_1()
                    .text_color(t.text_muted)
                    .child(tr(cx, "Pictures were blocked to protect your privacy.")),
            )
            .child(
                Button::new(("show-pictures", id as u64))
                    .compact()
                    .icon(IconName::Image)
                    .label(tr(cx, "Show pictures"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_pictures.insert(id);
                        cx.notify();
                    })),
            )
            .child(
                Button::new(("always-pictures", id as u64))
                    .compact()
                    .ghost()
                    .label(tr(cx, "Always from this sender"))
                    .on_click(move |_, _, cx| {
                        let command = Command::SetSetting {
                            key: key.clone(),
                            value: Some("true".into()),
                        };
                        state.update(cx, |state, cx| state.run(command, cx));
                    }),
            )
    }

    /// Starts loading the previews of `attachments` that are downloaded and not loaded yet.
    /// `documents` allows files that need a parser (not for junk mail).
    fn load_previews(
        &mut self,
        message_id: Id,
        attachments: &[Attachment],
        documents: bool,
        cx: &mut Context<Self>,
    ) {
        self.previews.retain(|(id, _), _| *id == message_id);
        for attachment in attachments {
            let Some(kind) = Kind::of(attachment) else {
                continue;
            };
            let key = (message_id, attachment.name.clone());
            if self.previews.contains_key(&key) || (kind.is_document() && !documents) {
                continue;
            }
            let Some(path) = crate::attachments::stored(message_id, &attachment.name) else {
                continue;
            };
            self.previews.insert(key.clone(), Preview::Loading);
            let loading = cx.background_spawn(async move { attachment_preview::load(kind, path) });
            cx.spawn(async move |this, cx| {
                let loaded = loading.await;
                // Fails only when the pane was closed meanwhile.
                let _ = this.update(cx, |this, cx| {
                    if let Some(preview) = this.previews.get_mut(&key) {
                        *preview = loaded;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// The preview of an attachment, when it has one to show.
    fn preview(&self, message_id: Id, attachment: &Attachment) -> Option<&Preview> {
        self.previews
            .get(&(message_id, attachment.name.clone()))
            .filter(|preview| !matches!(preview, Preview::Unavailable))
    }

    /// Previewed attachments as cards in one scrolling row, the others as chips below.
    fn attachments(&self, message_id: Id, attachments: &[Attachment], t: &Theme, cx: &App) -> Div {
        let all_state = self.state.clone();
        let (mut cards, mut chips) = (Vec::new(), Vec::new());
        for (index, attachment) in attachments.iter().enumerate() {
            let key = (message_id as u64) * 1000 + index as u64;
            match self.preview(message_id, attachment) {
                Some(preview) => {
                    cards.push(self.attachment(message_id, key, attachment, Some(preview), t, cx))
                }
                None => chips.push(self.attachment(message_id, key, attachment, None, t, cx)),
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .when(!cards.is_empty(), |el| {
                el.child(
                    div()
                        .id(("att-cards", message_id as u64))
                        .flex()
                        .flex_row()
                        .gap(SPACE_2)
                        .overflow_x_scroll()
                        .children(cards),
                )
            })
            .when(!chips.is_empty() || attachments.len() > 1, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(SPACE_2)
                        .children(chips)
                        .when(attachments.len() > 1, |el| {
                            el.child(
                                Button::new(("att-save-all", message_id as u64))
                                    .compact()
                                    .icon(IconName::Download)
                                    .label(tr(cx, "Save all"))
                                    .on_click(move |_, _, cx| {
                                        crate::attachments::save_all(&all_state, message_id, cx)
                                    }),
                            )
                        }),
                )
            })
    }

    /// One attachment: name, size and actions, under its `preview` if any.
    fn attachment(
        &self,
        message_id: Id,
        key: u64,
        attachment: &Attachment,
        preview: Option<&Preview>,
        t: &Theme,
        cx: &App,
    ) -> Stateful<Div> {
        let (open_state, save_state) = (self.state.clone(), self.state.clone());
        let (open_name, save_name) = (attachment.name.clone(), attachment.name.clone());
        let (preview_state, preview_name) = (self.state.clone(), attachment.name.clone());
        let (card_state, card_name) = (self.state.clone(), attachment.name.clone());
        let tooltip: SharedString = format!(
            "{} ({}) - {}",
            attachment.name,
            human_size(attachment.size),
            tr(cx, "Double-click to open")
        )
        .into();
        let accent = t.accent;
        div()
            .id(("att-chip", key))
            .cursor_pointer()
            .hover(move |style| style.border_color(accent))
            .tooltip(move |window, cx| tooltip_above(tooltip.clone(), window, cx))
            // Double-click opens, like a file in Explorer.
            .on_click(move |event, _, cx| {
                if event.click_count() >= 2 {
                    crate::attachments::open(&preview_state, message_id, &preview_name, cx)
                }
            })
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(RADIUS_LG)
            .border_1()
            .border_color(t.border)
            .bg(t.elevated)
            .when_some(preview, |el, preview| {
                el.w(attachment_preview::WIDTH).flex_shrink_0().child(
                    attachment_preview::render(preview, t, cx)
                        .id(("att-preview", key))
                        .on_click(move |event, _, cx| {
                            cx.stop_propagation();
                            // The second click of a double-click must not open it again.
                            if event.click_count() == 1 {
                                crate::attachments::open(&card_state, message_id, &card_name, cx)
                            }
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(SPACE_2)
                    .h(px(44.))
                    .pl(SPACE_2)
                    .pr(SPACE_1)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded(RADIUS_MD)
                            .bg(t.accent_subtle)
                            .text_color(t.accent)
                            .child(Icon::new(attachment_icon(attachment)).size(ICON_SIZE_SM)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .when(preview.is_some(), |el| el.flex_1().min_w(px(0.)))
                            .max_w(px(180.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(TEXT_SM)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(attachment.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(TEXT_XS)
                                    .text_color(t.text_subtle)
                                    .child(human_size(attachment.size)),
                            ),
                    )
                    .child(
                        IconButton::new(("att-open", key), IconName::ExternalLink)
                            .size(px(24.))
                            .icon_size(px(13.))
                            .tooltip(tr(cx, "Open"))
                            .on_click(move |_, _, cx| {
                                crate::attachments::open(&open_state, message_id, &open_name, cx)
                            }),
                    )
                    .child(
                        IconButton::new(("att-save", key), IconName::Download)
                            .size(px(24.))
                            .icon_size(px(13.))
                            .tooltip(tr(cx, "Save"))
                            .on_click(move |_, _, cx| {
                                crate::attachments::save(&save_state, message_id, &save_name, cx)
                            }),
                    ),
            )
    }

    /// `label` then each address as a name opening its contact card, comma-separated.
    fn recipients(
        &self,
        label: &'static str,
        list: &[Address],
        message: &Message,
        key: &'static str,
        t: &Theme,
    ) -> Div {
        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .gap(SPACE_1)
            .child(label)
            .children(list.iter().enumerate().map(|(index, address)| {
                let separator = if index + 1 < list.len() { "," } else { "" };
                div()
                    .flex()
                    .flex_row()
                    .child(sender_card::name(
                        &self.state,
                        address,
                        message.account_id,
                        false,
                        SharedString::from(format!("{key}-card-{}-{index}", message.id)),
                        t.elevated,
                    ))
                    .child(separator)
            }))
    }

    /// Sender, recipients (or the preview when `compact`) and date of a message.
    fn message_header(
        &self,
        message: &Message,
        compact: bool,
        language: Language,
        t: &Theme,
    ) -> Div {
        let date = message
            .date
            .with_timezone(&Local)
            .format_in(language, "%a %d %b %Y, %H:%M");
        // Expanded: every name opens its contact card. Collapsed rows expand on click instead.
        let details = if compact {
            div().truncate().child(message.preview.clone())
        } else {
            div()
                .flex()
                .flex_row()
                .overflow_hidden()
                .whitespace_nowrap()
                .gap(SPACE_1)
                .child(self.recipients(translate(language, "To:"), &message.to, message, "to", t))
                .when(!message.cc.is_empty(), |el| {
                    el.child(div().w(SPACE_2)).child(self.recipients(
                        translate(language, "Cc:"),
                        &message.cc,
                        message,
                        "cc",
                        t,
                    ))
                })
        };
        let sender = if compact {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(message.from.display().to_owned())
                .into_any_element()
        } else {
            sender_card::name(
                &self.state,
                &message.from,
                message.account_id,
                true,
                ("sender-card", message.id as u64),
                t.elevated,
            )
            .into_any_element()
        };
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(SPACE_3)
            .child(Avatar::new(message.from.display().to_owned()).size(px(36.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(SPACE_2)
                            .text_size(TEXT_MD)
                            .child(sender)
                            .when(!message.from.name.is_empty(), |el| {
                                el.child(
                                    div()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(TEXT_SM)
                                        .text_color(t.text_subtle)
                                        .child(message.from.email.clone()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(TEXT_SM)
                            .text_color(t.text_muted)
                            .child(details),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink_0()
                    .items_center()
                    .gap(SPACE_1)
                    .text_size(TEXT_SM)
                    .text_color(t.text_subtle)
                    .when(!message.attachments.is_empty(), |el| {
                        el.child(Icon::new(IconName::Paperclip).size(px(12.)))
                    })
                    .child(date),
            )
    }

    /// Another message of the conversation, collapsed; clicking shows it in full below.
    fn other_message(&self, message: &Message, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = message.id;
        let hover = t.hover;
        div()
            .id(("card-header", id as u64))
            .cursor_pointer()
            .p(SPACE_3)
            .rounded(RADIUS_LG)
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.background)
            .hover(move |el| el.bg(hover))
            .child(self.message_header(message, true, prefs(cx).language, t))
            .on_click(cx.listener(move |this, _, _, cx| {
                // Main-window shortcuts and the ribbon must target the visible reply.
                match this.source {
                    PaneSource::Selected => this
                        .state
                        .update(cx, |state, cx| state.select_message(Some(id), cx)),
                    PaneSource::Fixed(_) => this.viewing = Some(id),
                }
                this.expanded = false;
                cx.notify();
            }))
            .into_any_element()
    }

    /// Names of the attachments the HTML body shows inline (referenced by `cid:`).
    fn inline_parts(&mut self, message: &Message) -> Rc<HashSet<String>> {
        let html = message.body_html.as_deref().unwrap_or_default();
        if let Some((len, names)) = self.inline_parts.get(&message.id)
            && *len == html.len()
        {
            return names.clone();
        }
        let names: HashSet<String> = html::cid_references(html)
            .iter()
            .enumerate()
            .filter_map(|(nth, cid)| {
                crate::attachments::cid_attachment(&message.attachments, cid, nth)
                    .map(|attachment| attachment.name.clone())
            })
            .collect();
        let names = Rc::new(names);
        self.inline_parts
            .insert(message.id, (html.len(), names.clone()));
        names
    }

    /// Whether the user chose to always load pictures from this sender.
    fn sender_allowed(&self, email: &str, cx: &App) -> bool {
        mailbox_core::settings::get(self.state.read(cx).store(), &pictures_key(email))
            .ok()
            .flatten()
            .is_some()
    }

    /// In place of a body that is not on this computer yet.
    fn missing_body(&self, missing: MissingBody, t: &Theme, cx: &App) -> AnyElement {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(web) = &self.web {
            web.set_visible(false);
        }
        let text = match missing {
            MissingBody::Downloading => "Downloading message…",
            MissingBody::Unavailable => {
                "This message could not be downloaded. Check your connection, then send/receive again."
            }
        };
        div()
            .flex_1()
            .px(SPACE_6)
            .text_size(TEXT_MD)
            .text_color(t.text_muted)
            .child(tr(cx, text))
            .into_any_element()
    }

    /// The message body: HTML in the system web engine, exactly as sent;
    /// otherwise our renderer in the app theme. Also returns "has remote content".
    fn body(
        &mut self,
        message: &Message,
        allowed: bool,
        window: &mut Window,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (AnyElement, bool) {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(html) = html::sent_html(message.body_html.as_deref())
            && !self.web_failed
        {
            let web = self.web(window, cx);
            let zoom = self.zoom;
            let remote = match self.remote.get(&message.id) {
                Some((len, remote)) if *len == html.len() => *remote,
                _ => {
                    let remote = webview::has_remote_content(html);
                    self.remote.insert(message.id, (html.len(), remote));
                    remote
                }
            };
            // No frame: the message sits on the pane. HTML without colors of its own takes the
            // app's; designed HTML (newsletters…) keeps its look, on white in the dark theme.
            // That white is painted by the page: the web view's own background is always the
            // pane color, so no message switch, overlay or resize can show a white flash.
            let own_colors = match self.own_colors.get(&message.id) {
                Some((len, own)) if *len == html.len() => *own,
                _ => {
                    let own = html::has_own_colors(html);
                    self.own_colors.insert(message.id, (html.len(), own));
                    own
                }
            };
            let colors = (!own_colors).then(|| page_colors(t));
            let white = own_colors && t.is_dark;
            let background = crate::theme::rgb_bytes(t.surface);
            // Nothing painted under the webview: until it exists (created in the background), or
            // if the system fails to show it, the app background shows, not a white void.
            let paper = div().size_full().when_some(web, |el, web| {
                // The theme is in the key: a theme change reloads the page.
                let (r, g, b) = background;
                let key = format!(
                    "{}-{}-{}-{r:02x}{g:02x}{b:02x}{}",
                    message.id,
                    u8::from(allowed),
                    html.len(),
                    colors.as_ref().map_or("", |colors| colors.text.as_str()),
                );
                let page = || web_page(message, html, allowed, colors.as_ref(), white);
                web.load(key, background, page);
                web.set_zoom(zoom);
                el.child(webview::paper(web))
            });
            let paper = div().flex_1().min_h(px(0.)).mx(SPACE_4).child(paper);
            let remote = remote || self.blocked.contains(&message.id);
            return (paper.into_any_element(), remote);
        }
        // Plain text in the web view too, in the app's colors: its text can be selected.
        #[cfg(any(windows, target_os = "macos"))]
        if !self.web_failed && !message.body_text.trim().is_empty() {
            let web = self.web(window, cx);
            let zoom = self.zoom;
            let colors = page_colors(t);
            let paper = div().size_full().when_some(web, |el, web| {
                // The colors are in the key: a theme change reloads the page.
                let key = format!(
                    "{}-text-{}-{}{}",
                    message.id,
                    message.body_text.len(),
                    colors.background.trim_start_matches('#'),
                    colors.text.trim_start_matches('#'),
                );
                let page = || plain_web_page(message, &colors);
                web.load(key, crate::theme::rgb_bytes(t.surface), page);
                web.set_zoom(zoom);
                el.child(webview::paper(web))
            });
            let paper = div().flex_1().min_h(px(0.)).mx(SPACE_2).child(paper);
            return (paper.into_any_element(), false);
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(web) = &self.web {
            web.set_visible(false);
        }
        let _ = window;
        let pane = cx.weak_entity();
        let previous = self.body_width;

        let blocks = self.blocks(message);
        let link_state = self.state.clone();
        let ctx = RenderContext {
            theme: t.clone(),
            show_images: allowed,
            on_link: Rc::new(move |href, window, cx| ops::open_link(&link_state, href, window, cx)),
        };
        let width = html::column_width(&blocks);
        let column = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .when_some(width, |el, w| el.max_w(px(f32::from(w))).mx_auto())
            .children(html::render_body(
                &format!("body-{}", message.id),
                &blocks,
                &ctx,
            ));
        let body = div()
            .id(("reading-body", message.id as u64))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(SPACE_6)
            .pb(SPACE_4)
            .text_color(t.text)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let width = f32::from(bounds.size.width).round() as u16;
                        if width > 0 && width != previous {
                            window.on_next_frame(move |_, cx| {
                                let _ = pane.update(cx, |pane, cx| {
                                    if pane.body_width != width {
                                        pane.body_width = width;
                                        pane.bodies.clear();
                                        cx.notify();
                                    }
                                });
                            });
                        }
                    },
                )
                .w_full()
                .h(px(0.)),
            )
            .child(column);
        (body.into_any_element(), html::has_remote_images(&blocks))
    }

    /// The webview once created; the first call starts creating it in the background
    /// (`web_failed` without a system web engine: our renderer is used then).
    #[cfg(any(windows, target_os = "macos"))]
    fn web(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Rc<MailWebView>> {
        if self.web.is_some() || self.web_creating || self.web_failed {
            return self.web.clone();
        }
        let Ok(parent) = ParentWindow::of(window) else {
            self.web_failed = true;
            return None;
        };
        self.web_creating = true;
        let state = self.state.clone();
        // Created on the pane color: never white, even before its first page.
        let background = crate::theme::rgb_bytes(theme(cx).surface);
        cx.spawn_in(window, async move |this, cx| {
            // Outside any `update`: creating the webview runs GPUI tasks in a nested loop.
            let (events, received) = async_channel::unbounded();
            let web = MailWebView::new(&parent, events, background);
            let created = this
                .update(cx, |this, cx| {
                    this.web_creating = false;
                    match web {
                        Ok(web) => this.web = Some(web),
                        Err(err) => {
                            crate::log::error(format_args!(
                                "mail webview unavailable, using the built-in renderer: {err}"
                            ));
                            this.web_failed = true;
                        }
                    }
                    cx.notify();
                    this.web.is_some()
                })
                .unwrap_or(false);
            // Links clicked in the message.
            while created && let Ok(event) = received.recv().await {
                match event {
                    WebEvent::OpenLink(url) => cx
                        .update(|window, cx| ops::open_link(&state, &url, window, cx))
                        .ok(),
                    WebEvent::Editor(_) => None,
                    // Shows the "Pictures were blocked" bar for what the page really asked for.
                    WebEvent::Blocked(id) => this
                        .update(cx, |this, cx| {
                            if this.blocked.insert(id as Id) {
                                cx.notify();
                            }
                        })
                        .ok(),
                };
            }
        })
        .detach();
        None
    }
}

/// Settings key: always load remote pictures from this sender.
fn pictures_key(email: &str) -> String {
    format!("mail.pictures.sender.{}", email.trim().to_lowercase())
}

#[cfg(any(windows, target_os = "macos"))]
fn page_colors(t: &Theme) -> html::PageColors {
    use crate::theme::css_color;
    html::PageColors {
        // The pane's own color: the body has no backdrop of its own.
        background: css_color(t.surface),
        text: css_color(t.text),
        muted: css_color(t.text_muted),
        link: css_color(t.accent),
        border: css_color(t.border),
        dark: t.is_dark,
    }
}

/// A plain-text body as a web page (no remote content, no inline parts).
#[cfg(any(windows, target_os = "macos"))]
fn plain_web_page(message: &Message, colors: &html::PageColors) -> webview::Page {
    webview::Page {
        id: message.id as u64,
        html: html::plain_page(&message.body_text, colors),
        ..Default::default()
    }
}

/// The page served to the webview: `cid:` pictures map to the stored inline parts; with
/// `colors`, the page takes the app's colors (HTML without colors of its own); `white` puts
/// it on white paper (designed HTML in the dark theme).
#[cfg(any(windows, target_os = "macos"))]
fn web_page(
    message: &Message,
    html: &str,
    remote: bool,
    colors: Option<&html::PageColors>,
    white: bool,
) -> webview::Page {
    let prepared = webview::prepare(html);
    let inline = prepared
        .cids
        .iter()
        .enumerate()
        .map(|(nth, cid)| {
            let attachment = crate::attachments::cid_attachment(&message.attachments, cid, nth)?;
            let path = crate::attachments::stored(message.id, &attachment.name)?;
            Some((attachment.mime.clone(), path))
        })
        .collect();
    webview::Page {
        id: message.id as u64,
        html: match colors {
            Some(colors) => html::with_app_colors(&prepared.html, colors),
            None if white => html::on_white(&prepared.html),
            None => html::with_default_font(&prepared.html),
        },
        remote,
        inline,
        remote_refs: prepared.remote,
        reported: false,
    }
}

/// Conversation of `message`, newest first: deleted/junk messages only when viewing those
/// folders. With the role of every folder involved. Shows `viewing` when it is part of it.
fn read_thread(store: &Store, message: Message, viewing: Option<Id>) -> LoadedThread {
    let mut roles: HashMap<Id, FolderRole> = HashMap::new();
    let mut role_of = |folder_id: Id| {
        if let Some(role) = roles.get(&folder_id) {
            return Some(*role);
        }
        let role = store.get::<Folder>(folder_id).ok().flatten()?.role;
        roles.insert(folder_id, role);
        Some(role)
    };
    let in_role = role_of(message.folder_id);
    let mut thread: Vec<Message> = store
        .reading_thread(&message, |m| {
            let role = role_of(m.folder_id);
            m.id == message.id
                || !matches!(role, Some(FolderRole::Trash | FolderRole::Junk))
                || role == in_role
        })
        .unwrap_or_default();
    thread.reverse();
    if !thread.iter().any(|m| m.id == message.id) {
        thread.insert(0, message.clone());
    }
    let viewed = viewing
        .filter(|viewing| thread.iter().any(|m| m.id == *viewing))
        .and_then(|viewing| store.get::<Message>(viewing).ok().flatten());
    (
        Rc::new(viewed.unwrap_or(message)),
        Rc::new(thread),
        Rc::new(roles),
    )
}

impl Render for ReadingPaneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx).clone();
        let id = self.current_id(cx);
        if self.viewing_for != id {
            self.viewing_for = id;
            self.viewing = None;
            self.expanded = false;
        }
        // Shown in full: the selected message, or the conversation message the user clicked.
        let Some((shown, thread, roles)) = id.and_then(|id| self.load_thread(id, cx)) else {
            #[cfg(any(windows, target_os = "macos"))]
            if let Some(web) = &self.web {
                web.set_visible(false);
            }
            // Starting the web engine takes a while: done before the first message is opened.
            #[cfg(any(windows, target_os = "macos"))]
            if self.source == PaneSource::Selected {
                self.web(window, cx);
            }
            let (title, description) = match self.source {
                PaneSource::Selected => (
                    "No message selected",
                    "Pick a message in the list to read it here.",
                ),
                PaneSource::Fixed(_) => ("Message unavailable", "It was deleted or moved away."),
            };
            return div()
                .size_full()
                .bg(t.background)
                .child(
                    EmptyState::new(IconName::MailOpen, tr(cx, title))
                        .description(tr(cx, description)),
                )
                .into_any_element();
        };
        let role_of = |folder_id: Id| roles.get(&folder_id).copied();
        let shown_role = role_of(shown.folder_id);
        let allowed = !prefs(cx).block_remote_images
            || self.show_pictures.contains(&shown.id)
            || self.sender_allowed(&shown.from.email, cx);

        let subject = self.subject_header(&shown, &t, cx);
        // Meeting invitation: Accept / Tentative / Decline (calendar module).
        let invitation = crate::calendar::invitation_bar(&self.state, &shown, cx);
        let missing = shown
            .body_text
            .trim()
            .is_empty()
            .then(|| crate::sync_bridge::missing_body(shown.id, cx))
            .flatten();
        let (body, remote) = match missing {
            Some(missing) => (self.missing_body(missing, &t, cx), false),
            None => self.body(&shown, allowed, window, &t, cx),
        };
        let action_bar = self.action_bar(
            &shown,
            shown_role,
            remote && allowed && self.bodies.contains_key(&shown.id),
            cx,
        );
        // Real attachments only: pictures shown inside the body are not listed again.
        let inline = self.inline_parts(&shown);
        let listed: Vec<_> = shown
            .attachments
            .iter()
            .filter(|attachment| !inline.contains(&attachment.name))
            .cloned()
            .collect();

        let junk = shown_role == Some(FolderRole::Junk);
        self.load_previews(shown.id, &listed, !junk, cx);

        let header = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .px(SPACE_6)
            .pt(SPACE_4)
            .pb(SPACE_3)
            .gap(SPACE_3)
            .child(subject)
            .children(invitation)
            .when(thread.len() > 1, |el| {
                el.child(
                    div().flex().child(
                        Button::new("thread-toggle")
                            .compact()
                            .ghost()
                            .icon(if self.expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .label(
                                tr(cx, "{} messages in this conversation")
                                    .replace("{}", &thread.len().to_string()),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.expanded = !this.expanded;
                                cx.notify();
                            })),
                    ),
                )
                .when(self.expanded, |el| {
                    el.child(
                        div()
                            .id(("conversation", shown.id as u64))
                            .flex()
                            .flex_col()
                            .gap(SPACE_2)
                            .max_h(px(150.))
                            .overflow_y_scroll()
                            .children(
                                thread
                                    .iter()
                                    .filter(|m| m.id != shown.id)
                                    .map(|m| self.other_message(m, &t, cx)),
                            ),
                    )
                })
            })
            .child(self.message_header(&shown, false, prefs(cx).language, &t))
            .when(remote && !allowed, |el| {
                el.child(self.pictures_bar(shown.id, &shown.from.email, &t, cx))
            })
            .when(!listed.is_empty(), |el| {
                el.child(self.attachments(shown.id, &listed, &t, cx))
            });

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(t.surface)
            .child(action_bar)
            .child(header)
            .child(body)
            .into_any_element()
    }
}
