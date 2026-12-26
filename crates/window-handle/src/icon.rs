//! Icon of a window's title bar and taskbar button.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{E_HANDLE, E_INVALIDARG, HWND, LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, PostMessageW, SM_CXICON,
    SM_CXSMICON, WM_SETICON,
};
use windows::core::{Error, Result};

/// Version of the icon resource format, the only one Windows accepts.
const ICON_FORMAT: u32 = 0x0003_0000;

/// Icons already created, by .ico address and size. A window keeps using its icon until it
/// closes, so they are never destroyed: at most two per colour and screen scale.
static ICONS: Mutex<Option<HashMap<(usize, i32), isize>>> = Mutex::new(None);

/// Shows `ico` (content of an .ico file) as the icon of `window`.
pub fn set_icon(window: &impl HasWindowHandle, ico: &'static [u8]) -> Result<()> {
    let handle = window.window_handle().map(|handle| handle.as_raw());
    let Ok(RawWindowHandle::Win32(handle)) = handle else {
        return Err(Error::from_hresult(E_HANDLE));
    };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        // SAFETY: plain calls on a live window handle, no pointer is passed.
        #[allow(unsafe_code)]
        let size = unsafe { GetSystemMetricsForDpi(metric, GetDpiForWindow(hwnd)) };
        let icon = icon(ico, size)?;
        // Posted, not sent: GPUI's window procedure must not run inside its own update.
        // SAFETY: `icon` is an icon handle that is never destroyed.
        #[allow(unsafe_code)]
        unsafe {
            PostMessageW(Some(hwnd), WM_SETICON, WPARAM(kind as usize), LPARAM(icon))?;
        }
    }
    Ok(())
}

/// The icon handle of `ico` at `size` pixels.
fn icon(ico: &'static [u8], size: i32) -> Result<isize> {
    let mut icons = ICONS.lock().unwrap_or_else(PoisonError::into_inner);
    let icons = icons.get_or_insert_default();
    let key = (ico.as_ptr() as usize, size);
    if let Some(icon) = icons.get(&key) {
        return Ok(*icon);
    }
    let image = image(ico, size).ok_or_else(|| Error::from_hresult(E_INVALIDARG))?;
    // SAFETY: `image` is a valid slice for the whole call; Windows copies it.
    #[allow(unsafe_code)]
    let icon =
        unsafe { CreateIconFromResourceEx(image, true, ICON_FORMAT, size, size, LR_DEFAULTCOLOR)? };
    icons.insert(key, icon.0 as isize);
    Ok(icon.0 as isize)
}

/// The smallest image of an .ico file at least `size` pixels wide, else its largest.
fn image(ico: &[u8], size: i32) -> Option<&[u8]> {
    let count = u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?);
    let entries = ico.get(6..)?.as_chunks::<16>().0.iter().take(count.into());
    let width = |entry: &&[u8; 16]| match entry[0] {
        0 => 256,
        width => i32::from(width),
    };
    let entry = entries
        .clone()
        .filter(|entry| width(entry) >= size)
        .min_by_key(width)
        .or_else(|| entries.max_by_key(width))?;
    let field = |at: usize| Some(u32::from_le_bytes(entry.get(at..at + 4)?.try_into().ok()?));
    let (length, offset) = (field(8)? as usize, field(12)? as usize);
    ico.get(offset..offset.checked_add(length)?)
}

#[cfg(test)]
mod tests {
    use super::{icon, image};

    static ICO: &[u8] = include_bytes!("../../../assets/icons/blue.ico");

    /// Width written in the header of a PNG.
    fn png_width(png: &[u8]) -> u32 {
        u32::from_be_bytes(png[16..20].try_into().unwrap())
    }

    #[test]
    fn picks_the_nearest_larger_image() {
        for (wanted, expected) in [(16, 16), (20, 24), (32, 32), (40, 48), (300, 256)] {
            assert_eq!(png_width(image(ICO, wanted).unwrap()), expected);
        }
        assert!(image(b"not an icon", 16).is_none());
        assert!(image(&ICO[..200], 16).is_none());
    }

    #[test]
    fn creates_each_icon_once() {
        let first = icon(ICO, 32).unwrap();
        assert_ne!(first, 0);
        assert_eq!(icon(ICO, 32).unwrap(), first);
    }
}
