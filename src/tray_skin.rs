//! Paint only our two native popup commands. Windows still owns selection,
//! keyboard navigation, accessibility, focus and dismissal.
use std::mem::size_of;
use tray_icon::TrayIcon;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
        HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI, SystemParametersInfoForDpi},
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
const OPEN: u32 = WM_APP + 0x435;
const ID: usize = 0x4354;
pub(super) const SHOW: &str = "Show CodeThread";
pub(super) const EXIT: &str = "Exit CodeThread";
pub(super) struct Skin {
    hwnd: HWND,
    brush: HBRUSH,
    #[cfg(test)]
    menu: HMENU,
}
impl Skin {
    #[cfg(test)]
    pub(super) fn test_popup(&self) {
        unsafe {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            assert_ne!(GetMonitorInfoW(monitor, &mut info), 0);
            let p = POINT {
                x: info.rcMonitor.right - 2,
                y: info.rcMonitor.bottom - 2,
            };
            let (_, _, _, dpi) = placement(p, self.hwnd);
            let data = self.menu as usize;
            let probe = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(450));
                let mut rect = RECT::default();
                let result = GetMenuItemRect(std::ptr::null_mut(), data as HMENU, 1, &mut rect);
                (result, rect)
            });
            SendMessageW(self.hwnd, OPEN, p.x as usize, p.y as isize);
            let (result, r) = probe.join().unwrap();
            assert_ne!(result, 0);
            let work = info.rcWork;
            let gap = (8 * dpi / 96) as i32;
            eprintln!(
                "Right gap {} px, bottom gap {} px",
                work.right - r.right,
                work.bottom - r.bottom
            );
            assert!(r.right <= work.right - gap && r.bottom <= work.bottom - gap);
        }
    }
    pub(super) fn request(window: usize, x: i32, y: i32) {
        // Leave the tray event callback before entering the native menu loop.
        unsafe {
            PostMessageW(window as HWND, OPEN, x as usize, y as isize);
        }
    }
    pub(super) fn install(icon: &TrayIcon, menu: HMENU) -> Option<Self> {
        // The tray and its popup live on this thread. The subclass only
        // borrows the HMENU and is detached before the tray is dropped.
        unsafe {
            let hwnd = icon.window_handle();
            let mut hc = HIGHCONTRASTW {
                cbSize: size_of::<HIGHCONTRASTW>() as u32,
                ..Default::default()
            };
            if menu.is_null() || SetWindowSubclass(hwnd, Some(handler), ID, menu as usize) == 0 {
                return None;
            }
            // Native high contrast still needs work-area placement.
            let mut skin = Self {
                hwnd,
                brush: std::ptr::null_mut(),
                #[cfg(test)]
                menu,
            };
            if SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) == 0
                || hc.dwFlags & HCF_HIGHCONTRASTON != 0
            {
                return Some(skin);
            }
            let brush = CreateSolidBrush(BG);
            if brush.is_null() {
                return Some(skin);
            }
            skin.brush = brush;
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
            }
            Some(skin)
        }
    }
}
impl Drop for Skin {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(handler), ID);
            if !self.brush.is_null() {
                DeleteObject(self.brush);
            }
        }
    }
}
fn anchor(work: RECT, point: POINT, dpi: u32) -> (i32, i32, u32) {
    // Align towards the roomier half so the whole menu grows away from the bar.
    let gap = ((12 * dpi + 48) / 96) as i32;
    let axis = |p: i32, lo: i32, hi: i32| {
        let inset = gap.min((hi - lo).max(0) / 2);
        p.clamp(lo + inset, hi - inset)
    };
    let x = axis(point.x, work.left, work.right);
    let y = axis(point.y, work.top, work.bottom);
    let mut flags = 0;
    if x - work.left > work.right - x {
        flags |= TPM_RIGHTALIGN;
    }
    if y - work.top > work.bottom - y {
        flags |= TPM_BOTTOMALIGN;
    }
    (x, y, flags)
}

fn placement(point: POINT, hwnd: HWND) -> (i32, i32, u32, u32) {
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let (mut dpi, mut dy) = (0, 0);
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy) != 0 || dpi == 0 {
            dpi = GetDpiForWindow(hwnd).max(96);
        }
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return (point.x, point.y, TPM_BOTTOMALIGN, dpi);
        }
        let mut work = info.rcWork;
        // Auto-hide bars may overlay the reported work area while visible.
        for class in [
            windows_sys::w!("Shell_TrayWnd"),
            windows_sys::w!("Shell_SecondaryTrayWnd"),
        ] {
            let mut bar = std::ptr::null_mut();
            loop {
                bar = FindWindowExW(std::ptr::null_mut(), bar, class, std::ptr::null());
                if bar.is_null() {
                    break;
                }
                let mut r = RECT::default();
                if IsWindowVisible(bar) != 0
                    && GetWindowRect(bar, &mut r) != 0
                    && point.x >= r.left
                    && point.x < r.right
                    && point.y >= r.top
                    && point.y < r.bottom
                {
                    work = exclude_bar(work, r);
                    break;
                }
            }
        }
        let (x, y, flags) = anchor(work, point, dpi);
        (x, y, flags, dpi)
    }
}
fn exclude_bar(mut w: RECT, r: RECT) -> RECT {
    if r.right - r.left > r.bottom - r.top {
        if r.top <= w.top && r.bottom < w.bottom {
            w.top = w.top.max(r.bottom);
        } else if r.bottom >= w.bottom && r.top > w.top {
            w.bottom = w.bottom.min(r.top);
        }
    } else if r.left <= w.left && r.right < w.right {
        w.left = w.left.max(r.right);
    } else if r.right >= w.right && r.left > w.left {
        w.right = w.right.min(r.left);
    }
    w
}
thread_local! {static MENU_DPI: std::cell::Cell<u32> = const { std::cell::Cell::new(96) };}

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
        if msg == OPEN {
            let (x, y, flags, dpi) = placement(
                POINT {
                    x: w as i32,
                    y: l as i32,
                },
                hwnd,
            );
            let previous = MENU_DPI.replace(dpi);
            SetForegroundWindow(hwnd);
            TrackPopupMenu(menu, flags, x, y, 0, hwnd, std::ptr::null());
            MENU_DPI.set(previous);
            PostMessageW(hwnd, WM_NULL, 0, 0);
            return 0;
        }
        if w == 0 && l != 0 && matches!(msg, WM_MEASUREITEM | WM_DRAWITEM) {
            let dpi = MENU_DPI.get();
            let px = |n: u32| ((n * dpi + 48) / 96) as i32;
            if msg == WM_MEASUREITEM {
                let m = &mut *(l as *mut MEASUREITEMSTRUCT);
                if m.CtlType == ODT_MENU {
                    m.itemWidth = px(204) as u32;
                    m.itemHeight = px(44) as u32;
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
                    let selected = d.itemState & ODS_SELECTED != 0;
                    let show = label == SHOW;
                    let r = d.rcItem;
                    let brush = GetStockObject(DC_BRUSH);
                    SetDCBrushColor(dc, BG);
                    FillRect(dc, &r, brush);
                    SelectObject(dc, brush);
                    SelectObject(dc, GetStockObject(NULL_PEN));
                    if selected {
                        SetDCBrushColor(dc, bg);
                        RoundRect(
                            dc,
                            r.left + px(4),
                            r.top + px(3),
                            r.right - px(4),
                            r.bottom - px(3),
                            px(12),
                            px(12),
                        );
                    }
                    if !show {
                        SetDCBrushColor(dc, 0x3b3026);
                        let divider = RECT {
                            left: r.left + px(14),
                            right: r.right - px(14),
                            top: r.top,
                            bottom: r.top + px(1),
                        };
                        FillRect(dc, &divider, brush);
                    }
                    let x = r.left + px(23);
                    let y = (r.top + r.bottom) / 2;
                    let ink = if show {
                        MINT
                    } else if selected {
                        0x9ba1ff
                    } else {
                        TEXT
                    };
                    let pen = CreatePen(PS_SOLID, px(1), ink);
                    if !pen.is_null() {
                        let old = SelectObject(dc, pen);
                        SelectObject(dc, GetStockObject(NULL_BRUSH));
                        let line = |a, b, c, d| {
                            MoveToEx(dc, a, b, std::ptr::null_mut());
                            LineTo(dc, c, d);
                        };
                        if show {
                            RoundRect(
                                dc,
                                x - px(8),
                                y - px(7),
                                x + px(8) + 1,
                                y + px(7) + 1,
                                px(5),
                                px(5),
                            );
                            line(x - px(8), y - px(3), x + px(8), y - px(3));
                        } else {
                            let radius = px(7);
                            Arc(
                                dc,
                                x - radius,
                                y - radius,
                                x + radius + 1,
                                y + radius + 1,
                                x - px(4),
                                y - radius,
                                x + px(4),
                                y - radius,
                            );
                            line(x, y - px(9), x, y + px(1));
                        }
                        SelectObject(dc, old);
                        DeleteObject(pen);
                    }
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
                    rect.left += px(44);
                    DrawTextW(
                        dc,
                        text.as_ptr(),
                        text.len() as i32,
                        &mut rect,
                        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    #[cfg(test)]
                    if GetPixel(dc, r.right - px(12), y) == bg
                        && (x - px(9)..=x + px(9)).any(|col| GetPixel(dc, col, y) == ink)
                    {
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
    fn taskbar_gap_and_direction() {
        let w = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        for (bar, point, expected) in [
            (
                RECT { top: 1000, ..w },
                POINT { x: -10, y: 1030 },
                (-18, 982, TPM_RIGHTALIGN | TPM_BOTTOMALIGN),
            ),
            (
                RECT { bottom: 80, ..w },
                POINT { x: -1900, y: 20 },
                (-1900, 98, 0),
            ),
            (
                RECT { right: -1840, ..w },
                POINT { x: -1890, y: 960 },
                (-1822, 960, TPM_BOTTOMALIGN),
            ),
            (
                RECT { left: -80, ..w },
                POINT { x: -20, y: 100 },
                (-98, 100, TPM_RIGHTALIGN),
            ),
        ] {
            let work = exclude_bar(w, bar);
            assert_eq!(anchor(work, point, 144), expected);
            assert_eq!(anchor(exclude_bar(work, bar), point, 144), expected);
        }
    }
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
