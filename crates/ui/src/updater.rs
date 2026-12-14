//! One bounded check at launch. Once the inbox is interactive, a late result
//! must never restart the app under a user editing a message.
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::components::{Icon, IconName};
use crate::settings::tr;
use crate::theme::{ICON_SIZE_SM, RADIUS_FULL, SPACE_3, TEXT_MD, theme};
use gpui::*;
use mailbox_updater::Release;

const CHECK_LIMIT: Duration = Duration::from_secs(3);
const PROGRESS_REDRAW: Duration = Duration::from_millis(100);

#[derive(PartialEq, Eq)]
enum Phase {
    Checking,
    Installing(u64),
    Ready,
}

impl Phase {
    fn finish_check(&mut self, size: Option<u64>) -> bool {
        if *self != Self::Checking {
            return false;
        }
        *self = size.map_or(Self::Ready, Self::Installing);
        size.is_some()
    }
}

pub struct Updater {
    phase: Phase,
    downloaded: Arc<AtomicU64>,
}

impl Updater {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut updater = Self {
            phase: Phase::Ready,
            downloaded: Arc::new(AtomicU64::new(0)),
        };
        if mailbox_updater::installed_exe().is_err() {
            return updater;
        }
        updater.phase = Phase::Checking;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHECK_LIMIT).await;
            this.update(cx, |state, cx| {
                if state.phase == Phase::Checking {
                    state.phase.finish_check(None);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        let check = cx
            .background_executor()
            .spawn(async { mailbox_updater::check() });
        cx.spawn(async move |this, cx| {
            let result = check.await;
            this.update(cx, |state, cx| {
                if state.phase != Phase::Checking {
                    return;
                }
                match result {
                    Ok(Some(release)) if state.phase.finish_check(Some(release.size)) => {
                        state.install(release, cx)
                    }
                    Ok(_) => {
                        state.phase.finish_check(None);
                    }
                    Err(error) => {
                        crate::log::error(format_args!("update check failed: {error}"));
                        state.phase.finish_check(None);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        updater
    }

    fn install(&mut self, release: Release, cx: &mut Context<Self>) {
        let downloaded = self.downloaded.clone();
        let task = cx.background_executor().spawn(async move {
            mailbox_updater::install(&release, |bytes| downloaded.store(bytes, Ordering::Relaxed))
        });
        // Redraws the progress bar until the install ends.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_REDRAW).await;
                let installing = this.update(cx, |updater, cx| {
                    cx.notify();
                    matches!(updater.phase, Phase::Installing(_))
                });
                if !matches!(installing, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| match task.await {
            Ok(()) => cx.update(|cx| cx.quit()),
            Err(err) => {
                crate::log::error(format_args!("update failed: {err}"));
                this.update(cx, |updater, cx| {
                    updater.phase = Phase::Ready;
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}

impl Updater {
    pub fn splash(&self, cx: &App) -> Option<AnyElement> {
        let t = theme(cx);
        let label = match self.phase {
            Phase::Ready => return None,
            Phase::Checking => tr(cx, "Checking for updates…"),
            Phase::Installing(_) => tr(cx, "Updating…"),
        };
        let spinner = Icon::new(IconName::RefreshCw)
            .size(ICON_SIZE_SM)
            .with_animation(
                "startup-update",
                Animation::new(Duration::from_millis(900)).repeat(),
                |icon, delta| icon.transform(Transformation::rotate(percentage(delta))),
            );
        let mut card = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(SPACE_3)
            .text_size(TEXT_MD)
            .text_color(t.text)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Mailbox"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(SPACE_3)
                    .text_color(t.text_muted)
                    .child(spinner)
                    .child(label),
            );
        if let Phase::Installing(total) = self.phase {
            card = card.child(div().w(px(224.)).child(progress_bar(
                self.downloaded.load(Ordering::Relaxed),
                total,
                t.border,
                t.accent,
            )));
        }
        Some(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(t.background)
                .child(card)
                .into_any_element(),
        )
    }
}

/// Thin accent bar filled to `done / total`.
fn progress_bar(done: u64, total: u64, track: Hsla, fill: Hsla) -> impl IntoElement {
    let fraction = if total == 0 {
        0.
    } else {
        (done as f32 / total as f32).clamp(0., 1.)
    };
    div()
        .w_full()
        .h(px(4.))
        .rounded(RADIUS_FULL)
        .bg(track)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(fraction))
                .rounded(RADIUS_FULL)
                .bg(fill),
        )
}

#[cfg(test)]
mod tests {
    use super::Phase;

    #[test]
    fn startup_never_restarts_after_timeout_or_starts_twice() {
        let mut late = Phase::Checking;
        assert!(!late.finish_check(None));
        assert!(!late.finish_check(Some(20)));
        assert!(matches!(late, Phase::Ready));
        let mut downloading = Phase::Checking;
        assert!(downloading.finish_check(Some(10)));
        assert!(!downloading.finish_check(None));
        assert!(!downloading.finish_check(Some(20)));
        assert!(matches!(downloading, Phase::Installing(10)));
    }
}
