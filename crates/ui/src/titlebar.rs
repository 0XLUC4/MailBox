//! Use native window frames on Windows and Linux. Wayland desktops that
//! require client decorations provide their button layout through GPUI.
//! macOS keeps native traffic lights in the app bar.

use std::sync::{Arc, LazyLock};

use gpui::prelude::FluentBuilder as _;
use gpui::*;

use crate::components::{Icon, IconName};
use crate::theme::{ICON_SIZE_SM, theme};

/// Height of the slim bar drawn above secondary windows.
pub const TITLE_BAR_HEIGHT: Pixels = px(36.);
/// Room left for the macOS traffic lights (12px inset, three 14px buttons 6px apart, 10px gap).
pub const MACOS_TRAFFIC_LIGHTS_WIDTH: Pixels = px(76.);
/// Left inset of the macOS close button.
const TRAFFIC_LIGHTS_INSET: Pixels = px(12.);
/// Height of a macOS traffic light button.
const TRAFFIC_LIGHT_SIZE: Pixels = px(14.);

const IS_MACOS: bool = cfg!(target_os = "macos");
fn client_controls(window: &Window) -> bool {
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. })
}

/// The app icon (`assets/icon.svg`, rendered by `cargo run -p mailbox --example make_icon`).
pub const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/png/icon-128.png");

static APP_ICON: LazyLock<Arc<Image>> =
    LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON_PNG.to_vec())));

/// The app icon as an element, `size` square.
pub fn app_icon(size: Pixels) -> Img {
    img(APP_ICON.clone()).size(size).flex_shrink_0()
}

/// Shared platform decorations for all windows.
pub fn window_options(title: impl Into<SharedString>) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: IS_MACOS,
            traffic_light_position: IS_MACOS.then(|| traffic_lights_in(TITLE_BAR_HEIGHT)),
        }),
        window_decorations: Some(WindowDecorations::Server),
        app_owns_titlebar_drag: IS_MACOS,
        ..Default::default()
    }
}

/// [`window_options`] for a window whose own title bar is `bar_height` tall (the main window).
pub fn window_options_with_bar(
    title: impl Into<SharedString>,
    bar_height: Pixels,
) -> WindowOptions {
    let mut options = window_options(title);
    if IS_MACOS && let Some(titlebar) = options.titlebar.as_mut() {
        titlebar.traffic_light_position = Some(traffic_lights_in(bar_height));
    }
    options
}

/// macOS traffic lights position: vertically centered in a bar `bar_height` tall.
fn traffic_lights_in(bar_height: Pixels) -> Point<Pixels> {
    point(TRAFFIC_LIGHTS_INSET, (bar_height - TRAFFIC_LIGHT_SIZE) / 2.)
}

/// Add a secondary title bar only when the desktop needs the app to draw it.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<AnyWindowHandle> {
    gpui::open_window(options, cx, |window, cx| {
        let content: AnyView = build(window, cx).into();
        cx.new(|_| WindowFrame { content })
    })
    .map(|(handle, _)| handle)
}

/// Makes `element` move the window when dragged and maximize on double click.
pub fn drag_area<E: InteractiveElement>(element: E) -> E {
    if cfg!(target_os = "linux") {
        element.on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count >= 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
    } else if IS_MACOS {
        element.on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count >= 2 {
                window.titlebar_double_click();
            } else {
                window.start_window_move();
            }
        })
    } else {
        element
    }
}

/// `content` as a window root. Linux: client decorations get no frame from the system, so this
/// adds the resize edges and a 1px border (no shadow: the window is opaque).
pub fn resizable_frame(content: impl IntoElement) -> AnyElement {
    if cfg!(target_os = "linux") {
        gpui::component::window_border()
            .shadow_size(px(0.))
            .child(content)
            .into_any_element()
    } else {
        content.into_any_element()
    }
}

/// Root of a secondary window: slim bar on top, content below.
struct WindowFrame {
    content: AnyView,
}

impl Render for WindowFrame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !IS_MACOS && !client_controls(window) {
            return self.content.clone().into_any_element();
        }
        let t = theme(cx).clone();
        resizable_frame(
            div()
                .flex()
                .flex_col()
                .size_full()
                .bg(t.background)
                .text_color(t.text)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_shrink_0()
                        .h(TITLE_BAR_HEIGHT)
                        .bg(t.surface)
                        .border_b_1()
                        .border_color(t.border_subtle)
                        .items_center()
                        .when(IS_MACOS, |el| el.pl(MACOS_TRAFFIC_LIGHTS_WIDTH))
                        .child(WindowControls::Left)
                        .child(drag_area(div().id("title-bar-drag").flex_1().h_full()))
                        .child(WindowControls::Right),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h(px(0.))
                        .child(self.content.clone()),
                ),
        )
    }
}

#[derive(IntoElement)]
pub enum WindowControls {
    Left,
    Right,
}

impl RenderOnce for WindowControls {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let row = div().flex().flex_shrink_0().items_center();
        if !client_controls(window) {
            return row;
        }
        let layout = cx.button_layout().unwrap_or(WindowButtonLayout {
            left: [None; 3],
            right: [
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
                Some(WindowButton::Close),
            ],
        });
        let buttons = match self {
            Self::Left => layout.left,
            Self::Right => layout.right,
        };
        let t = theme(cx);
        row.children(buttons.into_iter().flatten().map(|button| {
            let icon = match button {
                WindowButton::Minimize => IconName::Minus,
                WindowButton::Maximize if window.is_maximized() => IconName::Copy,
                WindowButton::Maximize => IconName::Square,
                WindowButton::Close => IconName::X,
            };
            let hover = t.active;
            div()
                .id(button.id())
                .size(px(24.))
                .mx(px(5.))
                .rounded_full()
                .bg(t.hover)
                .text_color(t.text)
                .flex()
                .items_center()
                .justify_center()
                .hover(move |style| style.bg(hover))
                .child(Icon::new(icon).size(ICON_SIZE_SM))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    match button {
                        WindowButton::Minimize => window.minimize_window(),
                        WindowButton::Maximize => window.zoom_window(),
                        WindowButton::Close => window.remove_window(),
                    }
                })
        }))
    }
}
