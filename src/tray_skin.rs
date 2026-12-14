//! Paint only our two native popup commands. Windows still owns selection,
//! keyboard navigation, accessibility, focus and dismissal.
use std::mem::size_of;
use tray_icon::TrayIcon;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
        HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};
#[cfg(test)]
pub(super) static PAINTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
const BG: u32 = 0x1f1710;
const HOVER: u32 = 0x403a1b;
const MINT: u32 = 0xc1e456;
const TEXT: u32 = 0xeee9de;
const ID: usize = 0x4354;
pub(super) const SHOW: &str = "Show CodeThread";
pub(super) const EXIT: &str = "Exit CodeThread";
pub(super) struct Skin {
    hwnd: HWND,
    brush: HBRUSH,
}
impl Skin {
    pub(super) fn install(icon: &TrayIcon, menu: HMENU) -> Option<Self> {
        // The tray and its popup live on this thread. The subclass only
        // borrows the HMENU and is detached before the tray is dropped.
        unsafe {
            let hwnd = icon.window_handle();
            let mut hc = HIGHCONTRASTW {
                cbSize: size_of::<HIGHCONTRASTW>() as u32,
                ..Default::default()
            };
            if menu.is_null()
                || SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0)
                    == 0
                || hc.dwFlags & HCF_HIGHCONTRASTON != 0
            {
                return None;
            }
            let brush = CreateSolidBrush(BG);
            if brush.is_null() {
                return None;
            }
            if SetWindowSubclass(hwnd, Some(handler), ID, menu as usize) == 0 {
                DeleteObject(brush);
                return None;
            }
            let skin = Self { hwnd, brush };
            let mut item = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE,
                fType: MFT_OWNERDRAW,
                ..Default::default()
            };
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND,
                hbrBack: brush,
                ..Default::default()
            };
            if SetMenuItemInfoW(menu, 0, 1, &item) == 0
                || SetMenuItemInfoW(menu, 1, 1, &item) == 0
                || SetMenuInfo(menu, &info) == 0
            {
                item.fType = MFT_STRING;
                for pos in 0..2 {
                    SetMenuItemInfoW(menu, pos, 1, &item);
                }
                return None;
            }
            Some(skin)
        }
    }
}
impl Drop for Skin {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(handler), ID);
            DeleteObject(self.brush);
        }
    }
}
fn colours(selected: bool) -> (u32, u32) {
    if selected { (HOVER, MINT) } else { (BG, TEXT) }
}
unsafe extern "system" fn handler(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // For native menu messages wParam is zero. The structures are owned
    // by Windows and valid for the duration of this callback only.
    unsafe {
        let menu = data as HMENU;
        if w == 0 && l != 0 && matches!(msg, WM_MEASUREITEM | WM_DRAWITEM) {
            let dpi = GetDpiForWindow(hwnd).max(96);
            let px = |n: u32| ((n * dpi + 48) / 96) as i32;
            if msg == WM_MEASUREITEM {
                let m = &mut *(l as *mut MEASUREITEMSTRUCT);
                if m.CtlType == ODT_MENU {
                    m.itemWidth = px(184) as u32;
                    m.itemHeight = px(36) as u32;
                    return 1;
                }
            } else {
                let d = &*(l as *const DRAWITEMSTRUCT);
                if d.CtlType == ODT_MENU && std::ptr::eq(d.hwndItem, menu) {
                    let label = if d.itemID == GetMenuItemID(menu, 0) {
                        SHOW
                    } else {
                        EXIT
                    };
                    let text: Vec<u16> = label.encode_utf16().collect();
                    let (bg, fg) = colours(d.itemState & ODS_SELECTED != 0);
                    let dc = d.hDC;
                    let state = SaveDC(dc);
                    if state == 0 {
                        return 0;
                    }
                    SetDCBrushColor(dc, bg);
                    FillRect(dc, &d.rcItem, GetStockObject(DC_BRUSH));
                    let mut metrics = NONCLIENTMETRICSW {
                        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
                        ..Default::default()
                    };
                    let font = if SystemParametersInfoForDpi(
                        SPI_GETNONCLIENTMETRICS,
                        metrics.cbSize,
                        (&raw mut metrics).cast(),
                        0,
                        dpi,
                    ) != 0
                    {
                        CreateFontIndirectW(&metrics.lfMenuFont)
                    } else {
                        std::ptr::null_mut()
                    };
                    if !font.is_null() {
                        SelectObject(dc, font);
                    }
                    SetBkMode(dc, TRANSPARENT as i32);
                    SetTextColor(dc, fg);
                    let mut rect = d.rcItem;
                    rect.left += px(14);
                    DrawTextW(
                        dc,
                        text.as_ptr(),
                        text.len() as i32,
                        &mut rect,
                        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    #[cfg(test)]
                    if GetPixel(dc, d.rcItem.left + 3, d.rcItem.top + 3) == bg {
                        PAINTED.fetch_or(
                            if label == SHOW { 1 } else { 2 },
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    }
                    RestoreDC(dc, state);
                    if !font.is_null() {
                        DeleteObject(font);
                    }
                    return 1;
                }
            }
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_colours_are_distinct() {
        let normal = colours(false);
        let hover = colours(true);
        assert_ne!(normal.0, hover.0);
        for (bg, fg) in [normal, hover] {
            assert!(bg & 255 < 64 && (fg >> 16) > 128);
        }
    }
}
