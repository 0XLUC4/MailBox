//! A copy of a window's native handle, for code that must run while GPUI's `App` is not borrowed.
//!
//! Creating a WebView2 runs a nested Win32 message loop. GPUI only lends its `Window` inside
//! `update` (App borrowed), and any GPUI task that runs during that loop then panics on the
//! borrow. So the mail webview is created from a GPUI task, between `update`s, with this handle
//! copied beforehand (see `mailbox-ui` `mail/webview.rs`). Also changes a window's icon on Windows,
//! which GPUI does not offer. This crate holds the workspace's only `unsafe`.

#[cfg(windows)]
mod icon;
#[cfg(windows)]
pub use icon::set_icon;

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};

/// The native handle of a window, copied out of its borrow.
#[derive(Debug, Clone, Copy)]
pub struct ParentWindow(RawWindowHandle);

impl ParentWindow {
    /// Copies `window`'s handle.
    pub fn of(window: &impl HasWindowHandle) -> Result<Self, HandleError> {
        Ok(Self(window.window_handle()?.as_raw()))
    }
}

impl HasWindowHandle for ParentWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the handle comes from a live GPUI window. Callers use it right away, on the
        // window's thread, to parent a child window; if the window was closed meanwhile, Win32
        // fails the call on the stale handle instead of touching freed memory.
        #[allow(unsafe_code)]
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}
