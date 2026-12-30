//! Paint our native popup commands. Windows still owns selection,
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
const BG: u32 = 0x202020;
const HOVER: u32 = 0x383838;
const ICON: u32 = 0xd6d6d6;
const TEXT: u32 = 0xf5f5f5;
const OPEN: u32 = WM_APP + 0x435;
const ID: usize = 0x4354;
use super::tray::{Action, ITEMS};
pub(super) struct Skin {
    hwnd: HWND,
    #[cfg(test)]
    menu: HMENU,
}
impl Skin {
    #[cfg(test)]
    pub(super) fn test_popup(&self, native: bool, simulate: bool) {
        NATIVE_TEST.set(simulate && native);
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
            let (_, y, _, dpi, taskbar) = placement(p, self.hwnd);
            ROUNDED.store(false, std::sync::atomic::Ordering::Relaxed);
            let data = self.menu as usize;
            let probe = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(450));
                let mut rect = RECT::default();
                let result = GetMenuItemRect(
                    std::ptr::null_mut(),
                    data as HMENU,
                    (ITEMS.len() - 1) as u32,
                    &mut rect,
                );
                (result, rect)
            });
            SendMessageW(self.hwnd, OPEN, p.x as usize, p.y as isize);
            NATIVE_TEST.set(false);
            let (result, r) = probe.join().unwrap();
            assert_ne!(result, 0);
            assert_eq!(ROUNDED.load(std::sync::atomic::Ordering::Relaxed), !native);
            assert_eq!(GetMenuState(self.menu, 0, MF_BYPOSITION) & MFT_OWNERDRAW, 0);
            let work = info.rcWork;
            let gap = (8 * dpi / 96) as i32;
            let edge = taskbar.unwrap_or(y + bottom_offset(dpi));
            eprintln!(
                "Right gap {} px, bottom gap {} px",
                work.right - r.right,
                edge - r.bottom
            );
            assert!(r.right <= work.right && r.bottom <= edge);
            if !native {
                assert!(r.right <= work.right - gap && (1..=10).contains(&(edge - r.bottom)));
            }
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
            if menu.is_null() || SetWindowSubclass(hwnd, Some(handler), ID, menu as usize) == 0 {
                return None;
            }
            Some(Self {
                hwnd,
                #[cfg(test)]
                menu,
            })
        }
    }
}
impl Drop for Skin {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(handler), ID);
        }
    }
}

#[cfg(test)]
thread_local! {
    static NATIVE_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Only the explicitly opted-in interactive test may change the session.
#[cfg(test)]
pub(super) fn with_system_contrast(check: impl FnOnce()) {
    struct Restore(HIGHCONTRASTW);
    impl Drop for Restore {
        fn drop(&mut self) {
            // Restore even if a popup assertion fails. No user profile writes.
            unsafe {
                SystemParametersInfoW(
                    SPI_SETHIGHCONTRAST,
                    self.0.cbSize,
                    (&raw mut self.0).cast(),
                    0,
                );
            }
        }
    }
    let mut original = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    assert_ne!(
        unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                original.cbSize,
                (&raw mut original).cast(),
                0,
            )
        },
        0
    );
    assert_eq!(
        original.dwFlags & HCF_HIGHCONTRASTON,
        0,
        "Start in normal contrast"
    );
    // Keep the existing scheme, never reuse the OS-owned string pointer.
    original.lpszDefaultScheme = std::ptr::null_mut();
    let restore = Restore(original);
    let mut active = original;
    active.dwFlags |= HCF_HIGHCONTRASTON;
    assert_ne!(
        unsafe {
            SystemParametersInfoW(
                SPI_SETHIGHCONTRAST,
                active.cbSize,
                (&raw mut active).cast(),
                0,
            )
        },
        0
    );
    assert!(high_contrast());
    check();
    drop(restore);
    assert!(!high_contrast(), "Windows did not restore normal contrast");
}

pub(super) fn high_contrast() -> bool {
    #[cfg(test)]
    if NATIVE_TEST.get() {
        return true;
    }
    let mut hc = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // Prefer a native menu if the current setting cannot be read.
    unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) == 0
            || hc.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

// Custom painting lasts only for the synchronous popup. Windows can change
// contrast while the editor is hidden, without notifying the tray owner.
struct PopupStyle {
    menu: HMENU,
    original: MENUINFO,
    brush: HBRUSH,
}
impl PopupStyle {
    fn apply(menu: HMENU, native: bool) -> Option<Self> {
        if native {
            return None;
        }
        let mut original = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            ..Default::default()
        };
        // SAFETY: the tray owns this menu for the whole TrackPopupMenu call.
        unsafe {
            if GetMenuInfo(menu, &mut original) == 0 {
                return None;
            }
            let brush = CreateSolidBrush(BG);
            if brush.is_null() {
                return None;
            }
            let style = Self {
                menu,
                original,
                brush,
            };
            let info = MENUINFO {
                hbrBack: brush,
                ..original
            };
            if SetMenuInfo(menu, &info) == 0 || !style.item_type(MFT_OWNERDRAW) {
                return None;
            }
            Some(style)
        }
    }
    fn item_type(&self, kind: u32) -> bool {
        let item = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE,
            fType: kind,
            ..Default::default()
        };
        let mut ok = true;
        for pos in 0..ITEMS.len() as u32 {
            ok &= unsafe { SetMenuItemInfoW(self.menu, pos, 1, &item) != 0 };
        }
        ok
    }
}
impl Drop for PopupStyle {
    fn drop(&mut self) {
        self.item_type(MFT_STRING);
        unsafe {
            SetMenuInfo(self.menu, &self.original);
            DeleteObject(self.brush);
        }
    }
}
// The visible bottom edge includes the clipped native frame. Keep the
// combined gap in physical pixels, independent of Windows display scaling.
const BOTTOM_GAP: i32 = 7;
fn frame_inset(dpi: u32) -> i32 {
    ((2 * dpi + 48) / 96) as i32
}
fn bottom_offset(dpi: u32) -> i32 {
    (BOTTOM_GAP - frame_inset(dpi).max(3)).max(0)
}

fn popup_top(edge: i32, clipped_bottom: i32) -> i32 {
    edge - BOTTOM_GAP - clipped_bottom
}
fn anchor(work: RECT, point: POINT, dpi: u32, bottom_bar: bool) -> (i32, i32, u32) {
    // Align towards the roomier half so the whole menu grows away from the bar.
    let gap = ((12 * dpi + 48) / 96) as i32;
    let axis = |p: i32, lo: i32, hi: i32| {
        let inset = gap.min((hi - lo).max(0) / 2);
        p.clamp(lo + inset, hi - inset)
    };
    let x = axis(point.x, work.left, work.right);
    let y = if bottom_bar || point.y >= work.bottom - gap {
        (work.bottom - bottom_offset(dpi)).max(work.top)
    } else {
        axis(point.y, work.top, work.bottom)
    };
    let mut flags = 0;
    if x - work.left > work.right - x {
        flags |= TPM_RIGHTALIGN;
    }
    if y - work.top > work.bottom - y {
        flags |= TPM_BOTTOMALIGN;
    }
    (x, y, flags)
}

fn placement(point: POINT, hwnd: HWND) -> (i32, i32, u32, u32, Option<i32>) {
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
            return (point.x, point.y, TPM_BOTTOMALIGN, dpi, None);
        }
        let mut work = info.rcWork;
        // A notification icon can also be clicked inside the overflow panel.
        // Locate the bar on this monitor even when the cursor is above it.
        let mut bottom_bar = false;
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
                    && MonitorFromWindow(bar, MONITOR_DEFAULTTONULL) == monitor
                    && r.top < info.rcMonitor.bottom
                    && r.bottom > info.rcMonitor.top
                {
                    bottom_bar = r.right - r.left > r.bottom - r.top
                        && r.top
                            >= info.rcMonitor.top
                                + (info.rcMonitor.bottom - info.rcMonitor.top) / 2;
                    work = exclude_bar(work, r);
                    if bottom_bar {
                        work.bottom = work.bottom.min(r.top);
                    }
                    break;
                }
            }
        }
        let (x, y, flags) = anchor(work, point, dpi, bottom_bar);
        let edge = (flags & TPM_BOTTOMALIGN != 0 && (bottom_bar || point.y >= work.bottom))
            .then_some(work.bottom);
        (x, y, flags, dpi, edge)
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
    if selected {
        (HOVER, 0xffffff)
    } else {
        (BG, TEXT)
    }
}
#[cfg(test)]
static ROUNDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// The system owns this transient window. Only clip our own drawn menu,
// after Windows has finished measuring it. High contrast stays native.
fn round_popup(owner: HWND, popup: HWND, menu: HMENU, taskbar: Option<i32>) {
    unsafe {
        if popup.is_null()
            || GetWindowThreadProcessId(popup, std::ptr::null_mut())
                != GetWindowThreadProcessId(owner, std::ptr::null_mut())
            || SendMessageW(popup, MN_GETHMENU, 0, 0) as HMENU != menu
            || GetMenuState(menu, 0, MF_BYPOSITION) & MFT_OWNERDRAW == 0
        {
            return;
        }
        let mut rect = RECT::default();
        if GetWindowRect(popup, &mut rect) == 0 {
            return;
        }
        // Windows paints a separate square frame outside the command rows.
        // Clip to the painted content, keeping the native border out of the
        // rounded region even when the theme changes its frame thickness.
        let dpi = MENU_DPI.get();
        let inset = frame_inset(dpi);
        let mut left = inset;
        let mut top = inset;
        let mut right = rect.right - rect.left - inset;
        let mut bottom = rect.bottom - rect.top - inset;
        let mut first = RECT::default();
        let mut last = RECT::default();
        if GetMenuItemRect(std::ptr::null_mut(), menu, 0, &mut first) != 0
            && GetMenuItemRect(
                std::ptr::null_mut(),
                menu,
                (ITEMS.len() - 1) as u32,
                &mut last,
            ) != 0
        {
            left = left.max(first.left - rect.left);
            top = top.max(first.top - rect.top);
            right = right.min(first.right - rect.left);
            bottom = bottom.min(last.bottom - rect.top);
        }
        let diameter = ((22 * dpi + 48) / 96) as i32;
        if right - left < diameter || bottom - top < diameter {
            return;
        }
        let region = CreateRoundRectRgn(left, top, right + 1, bottom + 1, diameter, diameter);
        if region.is_null() {
            return;
        }
        let mut bounds = RECT::default();
        let clip = if GetRgnBox(region, &mut bounds) > 0 {
            bounds.bottom
        } else {
            bottom
        };
        // Windows takes ownership on success.
        if SetWindowRgn(popup, region, 1) == 0 {
            DeleteObject(region);
        } else {
            // Windows' border thickness varies by DPI and theme. Use the
            // visible region rather than the final command's text rectangle.
            if let Some(edge) = taskbar {
                let top = popup_top(edge, clip);
                if top != rect.top && rect.bottom.abs_diff(edge) <= 32 {
                    SetWindowPos(
                        popup,
                        std::ptr::null_mut(),
                        rect.left,
                        top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            #[cfg(test)]
            {
                let actual = CreateRectRgn(0, 0, 0, 0);
                if !actual.is_null() {
                    ROUNDED.store(
                        GetWindowRgn(popup, actual) > 0
                            && PtInRegion(actual, 0, 0) == 0
                            && PtInRegion(actual, (left + right) / 2, top - 1) == 0
                            && PtInRegion(actual, (left + right) / 2, (top + bottom) / 2) != 0,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    DeleteObject(actual);
                }
            }
        }
    }
}

thread_local! { static ROUND_AT: std::cell::Cell<Option<Option<i32>>> = const {std::cell::Cell::new(None)}; }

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
            let _style = PopupStyle::apply(menu, high_contrast());
            let (x, y, flags, dpi, taskbar) = placement(
                POINT {
                    x: w as i32,
                    y: l as i32,
                },
                hwnd,
            );
            let previous = MENU_DPI.replace(dpi);
            SetForegroundWindow(hwnd);
            ROUND_AT.set(Some(taskbar));
            TrackPopupMenu(menu, flags, x, y, 0, hwnd, std::ptr::null());
            ROUND_AT.set(None);
            MENU_DPI.set(previous);
            PostMessageW(hwnd, WM_NULL, 0, 0);
            return 0;
        }
        if msg == WM_ENTERIDLE
            && w == MSGF_MENU as usize
            && l != 0
            && let Some(taskbar) = ROUND_AT.take()
        {
            round_popup(hwnd, l as HWND, menu, taskbar);
        }
        if w == 0 && l != 0 && matches!(msg, WM_MEASUREITEM | WM_DRAWITEM) {
            let dpi = MENU_DPI.get();
            let px = |n: u32| ((n * dpi + 48) / 96) as i32;
            if msg == WM_MEASUREITEM {
                let m = &mut *(l as *mut MEASUREITEMSTRUCT);
                if m.CtlType == ODT_MENU {
                    m.itemWidth = px(230) as u32;
                    m.itemHeight = px(40) as u32;
                    return 1;
                }
            } else {
                let d = &*(l as *const DRAWITEMSTRUCT);
                if d.CtlType == ODT_MENU && std::ptr::eq(d.hwndItem, menu) {
                    let Some((_index, &(action, _, label))) = ITEMS
                        .iter()
                        .enumerate()
                        .find(|(i, _)| d.itemID == GetMenuItemID(menu, *i as i32))
                    else {
                        return 0;
                    };
                    let text: Vec<u16> = label.encode_utf16().collect();
                    let (bg, fg) = colours(d.itemState & ODS_SELECTED != 0);
                    let dc = d.hDC;
                    let state = SaveDC(dc);
                    if state == 0 {
                        return 0;
                    }
                    let selected = d.itemState & ODS_SELECTED != 0;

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
                            r.left + px(7),
                            r.top + px(3),
                            r.right - px(7),
                            r.bottom - px(3),
                            px(12),
                            px(12),
                        );
                    }
                    if matches!(action, Action::Library | Action::Shortcuts | Action::Exit) {
                        SetDCBrushColor(dc, 0x3a3a3a);
                        let divider = RECT {
                            left: r.left + px(14),
                            right: r.right - px(14),
                            top: r.top,
                            bottom: r.top + px(1),
                        };
                        FillRect(dc, &divider, brush);
                    }
                    let x = r.left + px(25);
                    let y = (r.top + r.bottom) / 2;
                    let ink = if selected { fg } else { ICON };
                    let pen = CreatePen(PS_SOLID, px(1), ink);
                    if !pen.is_null() {
                        let old = SelectObject(dc, pen);
                        SelectObject(dc, GetStockObject(NULL_BRUSH));
                        let line = |a, b, c, d| {
                            MoveToEx(dc, a, b, std::ptr::null_mut());
                            LineTo(dc, c, d);
                        };
                        match action {
                            Action::Library => {
                                for left in [-7, 2] {
                                    for top in [-7, 2] {
                                        let a = x + left * px(7) / 7;
                                        let b = y + top * px(7) / 7;
                                        RoundRect(
                                            dc,
                                            a,
                                            b,
                                            a + px(6) + 1,
                                            b + px(6) + 1,
                                            px(3),
                                            px(3),
                                        );
                                    }
                                }
                            }
                            Action::Queue => {
                                for row in [-1, 0, 1] {
                                    let top = y + row * px(5);
                                    line(x - px(7), top, x - px(5), top);
                                    line(x - px(2), top, x + px(8), top);
                                }
                            }
                            Action::Shortcuts => {
                                RoundRect(
                                    dc,
                                    x - px(9),
                                    y - px(6),
                                    x + px(9) + 1,
                                    y + px(6) + 1,
                                    px(4),
                                    px(4),
                                );
                                for col in -2..=2 {
                                    let a = x + col * px(3);
                                    line(a, y - px(2), a, y);
                                }
                                line(x - px(4), y + px(2), x + px(4), y + px(2));
                            }
                            Action::Daily => {
                                let radius = px(7);
                                Ellipse(dc, x - radius, y - radius, x + radius + 1, y + radius + 1);
                                line(x, y - px(4), x, y);
                                line(x, y, x + px(3), y + px(2));
                                if d.itemState & windows_sys::Win32::UI::Controls::ODS_CHECKED != 0
                                {
                                    let right = r.right - px(20);
                                    line(right - px(8), y, right - px(4), y + px(4));
                                    line(right - px(4), y + px(4), right + px(4), y - px(4));
                                }
                            }
                            Action::Updates => {
                                line(x, y - px(8), x, y + px(4));
                                line(x - px(5), y - px(1), x, y + px(4));
                                line(x, y + px(4), x + px(5), y - px(1));
                                line(x - px(7), y + px(7), x + px(7), y + px(7));
                            }
                            Action::Show => {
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
                            }
                            Action::Exit => {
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
                    rect.left += px(46);
                    DrawTextW(
                        dc,
                        text.as_ptr(),
                        text.len() as i32,
                        &mut rect,
                        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    #[cfg(test)]
                    if GetPixel(dc, r.right - px(12), y) == bg
                        && (y - px(7)..=y + px(7)).any(|row| {
                            (x - px(9)..=x + px(9)).any(|col| GetPixel(dc, col, row) == ink)
                        })
                    {
                        PAINTED.fetch_or(1 << _index, std::sync::atomic::Ordering::Relaxed);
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
                (-18, 996, TPM_RIGHTALIGN | TPM_BOTTOMALIGN),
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
            assert_eq!(anchor(work, point, 144, false), expected);
            assert_eq!(anchor(exclude_bar(work, bar), point, 144, false), expected);
        }
    }
    #[test]
    fn physical_gap_for_direct_and_overflow_clicks() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        for dpi in [96, 120, 144, 192, 240, 288, 384, 480] {
            for y in [1048, 850] {
                let (_, bottom, flags) = anchor(work, POINT { x: 1780, y }, dpi, true);
                assert_ne!(flags & TPM_BOTTOMALIGN, 0);
                assert_eq!(bottom, work.bottom - bottom_offset(dpi));
                let clip = 280 - frame_inset(dpi);
                assert_eq!(popup_top(work.bottom, clip) + clip, 1025);
            }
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
