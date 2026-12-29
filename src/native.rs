use crate::{
    board::Pt,
    render::{Bitmap, Surface},
};
use std::mem::size_of;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, PCWSTR, Result, w},
};

pub const INK_CLASS: PCWSTR = w!("YeogiPen.Ink");
pub const BAR_CLASS: PCWSTR = w!("YeogiPen.Bar");
const APP_ICON: PCWSTR = PCWSTR(101u32 as _); // assets/YeogiPen.rc
const TRAY_CALLBACK: u32 = WM_APP + 1;
pub const START: u32 = WM_APP + 2;
pub const RESET_DISPLAY: u32 = WM_APP + 3;
pub const CAPTURE_LOST: u32 = WM_APP + 4;
pub const READD_TRAY: u32 = WM_APP + 5;
pub const TRAY_ACTION: u32 = WM_APP + 6;
pub const CLOSE_REQUEST: u32 = WM_APP + 7;
pub const PROMPT_CLASS: PCWSTR = w!("YeogiPen.Prompt");
pub const TOGGLE_PAUSE: i32 = 6;
pub const TOGGLE_VISIBILITY: i32 = 5;

pub fn alert(body: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(body),
            w!("여기펜"),
            MB_OK | MB_ICONWARNING | MB_TOPMOST,
        );
    }
}

pub fn mouse() -> Result<POINT> {
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p)?;
    }
    Ok(p)
}
pub fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub origin: POINT,
    pub size: SIZE,
    pub work: RECT,
    pub scale: f32,
}
impl Monitor {
    pub fn at_pointer() -> Result<Self> {
        Self::at_point(mouse()?)
    }
    pub fn at_point(point: POINT) -> Result<Self> {
        unsafe {
            let handle = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(handle, &mut info).ok()?;
            let m = info.rcMonitor;
            let (mut dpi, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
            Ok(Self {
                origin: POINT {
                    x: m.left,
                    y: m.top,
                },
                size: SIZE {
                    cx: m.right - m.left,
                    cy: m.bottom - m.top,
                },
                work: info.rcWork,
                scale: dpi as f32 / 96.,
            })
        }
    }
}

// Keep ownership of mutable application state in the message loop, never in a
// reentrant window procedure (opening a file dialog can run a nested pump).
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            TRAY_CALLBACK => {
                // Shell callbacks can arrive directly here without passing through
                // GetMessageW. Queue a distinct message for the session owner.
                if matches!(l.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU) {
                    let _ = PostMessageW(Some(hwnd), TRAY_ACTION, w, l);
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                let _ = PostMessageW(Some(hwnd), CLOSE_REQUEST, w, l);
                return LRESULT(0);
            }
            WM_DISPLAYCHANGE => {
                let _ = PostMessageW(Some(hwnd), RESET_DISPLAY, w, l);
            }
            WM_CAPTURECHANGED => {
                let _ = PostMessageW(Some(hwnd), CAPTURE_LOST, w, l);
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ if msg >= 0xc000 => {
                static TASKBAR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
                if msg == *TASKBAR.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated"))) {
                    let _ = PostMessageW(Some(hwnd), READD_TRAY, w, l);
                }
            }
            _ => (),
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}
pub fn window(class: PCWSTR, owner: Option<HWND>) -> Result<HWND> {
    unsafe {
        let module = HINSTANCE(GetModuleHandleW(None)?.0);
        let wc = WNDCLASSW {
            lpszClassName: class,
            hInstance: module,
            hIcon: LoadIconW(Some(module), APP_ICON)?,
            lpfnWndProc: Some(window_proc),
            hCursor: LoadCursorW(
                None,
                if owner.is_some() || class == PROMPT_CLASS {
                    IDC_ARROW
                } else {
                    IDC_CROSS
                },
            )?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(Error::from_thread());
        }
        let mut ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        if owner.is_some() {
            ex |= WS_EX_NOACTIVATE;
        }
        CreateWindowExW(
            ex,
            class,
            w!("여기펜"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            owner,
            None,
            Some(module),
            None,
        )
    }
}
pub fn set_passthrough(hwnd: HWND, pass: bool) -> Result<()> {
    unsafe {
        let mask = WS_EX_TRANSPARENT.0 as isize;
        let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new = if pass { old | mask } else { old & !mask };
        if new != old {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
            )?;
        }
        Ok(())
    }
}
pub fn show(hwnd: HWND, visible: bool) {
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}
pub fn activate(hwnd: HWND) {
    unsafe {
        if !hwnd.is_invalid() && IsWindowVisible(hwnd).as_bool() {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn load_app_icon(width: i32, height: i32) -> Result<HICON> {
    unsafe {
        let icon = LoadImageW(
            Some(HINSTANCE(GetModuleHandleW(None)?.0)),
            APP_ICON,
            IMAGE_ICON,
            width,
            height,
            LR_DEFAULTCOLOR,
        )?;
        Ok(HICON(icon.0))
    }
}

pub fn toolbar_icon(side: i32) -> Result<Bitmap> {
    let bitmap = Bitmap::new(SIZE { cx: side, cy: side })?;
    let icon = load_app_icon(side, side)?;
    unsafe {
        let result = DrawIconEx(bitmap.dc, 0, 0, icon, side, side, 0, None, DI_NORMAL);
        let _ = DestroyIcon(icon);
        result?;
        GdiFlush().ok()?;
    }
    Ok(bitmap)
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    pub present: bool,
    pub toggle_key: bool,
    pub quick_key: bool,
    pub visibility_key: bool,
    pub pause_key: bool,
}
impl Tray {
    pub fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: TRAY_CALLBACK,
                hIcon: load_app_icon(GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON))?,
                ..Default::default()
            };
            for (ch, c) in data
                .szTip
                .iter_mut()
                .zip("여기펜 — 클릭으로 필기 시작·중지, 오른쪽 클릭으로 메뉴 열기".encode_utf16())
            {
                *ch = c;
            }
            let toggle_key = RegisterHotKey(
                Some(hwnd),
                1,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                b'W' as u32,
            )
            .is_ok();
            let quick_key = RegisterHotKey(
                Some(hwnd),
                2,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                b'Q' as u32,
            )
            .is_ok();
            let visibility_key = RegisterHotKey(
                Some(hwnd),
                TOGGLE_VISIBILITY,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                b'H' as u32,
            )
            .is_ok();
            Ok(Self {
                present: Shell_NotifyIconW(NIM_ADD, &data).as_bool(),
                data,
                toggle_key,
                quick_key,
                visibility_key,
                pause_key: RegisterHotKey(
                    Some(hwnd),
                    TOGGLE_PAUSE,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    b'V' as u32,
                )
                .is_ok(),
            })
        }
    }
    pub fn readd(&mut self) {
        unsafe {
            self.present = Shell_NotifyIconW(NIM_ADD, &self.data).as_bool();
        }
    }
    pub fn menu(&self, active: bool, hidden: bool) -> Result<i32> {
        unsafe {
            let p = mouse()?;
            let menu = CreatePopupMenu()?;
            let result = (|| {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    1,
                    if active {
                        w!("필기 중지 후 트레이 대기")
                    } else {
                        w!("필기 시작")
                    },
                )?;
                AppendMenuW(menu, MF_STRING, 2, w!("한 번 짚기"))?;
                if active {
                    AppendMenuW(
                        menu,
                        MF_STRING,
                        TOGGLE_VISIBILITY as usize,
                        if hidden {
                            w!("필기 다시 표시")
                        } else {
                            w!("필기 숨기기")
                        },
                    )?;
                }
                AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
                AppendMenuW(menu, MF_STRING, 3, w!("여기펜 종료"))?;
                let _ = SetForegroundWindow(self.data.hWnd);
                let cmd = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                    p.x,
                    p.y,
                    Some(0),
                    self.data.hWnd,
                    None,
                );
                let _ = PostMessageW(Some(self.data.hWnd), WM_NULL, WPARAM(0), LPARAM(0));
                Ok(cmd.0)
            })();
            let _ = DestroyMenu(menu);
            result
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            if self.toggle_key {
                let _ = UnregisterHotKey(Some(self.data.hWnd), 1);
            }
            if self.quick_key {
                let _ = UnregisterHotKey(Some(self.data.hWnd), 2);
            }
            if self.pause_key {
                let _ = UnregisterHotKey(Some(self.data.hWnd), TOGGLE_PAUSE);
            }
            if self.visibility_key {
                let _ = UnregisterHotKey(Some(self.data.hWnd), TOGGLE_VISIBILITY);
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.data.hIcon);
        }
    }
}

pub struct Editor {
    pub hwnd: HWND,
    pub target: Option<usize>,
    font: HFONT,
    pub origin: Pt,
    pub size: f32,
    pub color: u32,
    pub width: f32,
}
impl Editor {
    pub fn has_text(&self) -> bool {
        unsafe { GetWindowTextLengthW(self.hwnd) != 0 || self.composition(false) }
    }
    // The first Enter belongs to an active IME, even when it arrives as VK_RETURN.
    pub fn composition(&self, complete: bool) -> bool {
        unsafe {
            let ime = ImmGetContext(self.hwnd);
            if ime.is_invalid() {
                return false;
            }
            let composing = ImmGetCompositionStringW(ime, GCS_COMPSTR, None, 0) > 0;
            if composing && complete {
                let _ = ImmNotifyIME(ime, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
            }
            let _ = ImmReleaseContext(self.hwnd, ime);
            composing
        }
    }
    pub fn prefill(&mut self, index: usize, value: &str) -> Result<()> {
        unsafe {
            SetWindowTextW(self.hwnd, &HSTRING::from(value.replace('\n', "\r\n")))?;
            SendMessageW(
                self.hwnd,
                windows::Win32::UI::Controls::EM_SETSEL,
                Some(WPARAM(0)),
                Some(LPARAM(-1)),
            );
        }
        self.target = Some(index);
        Ok(())
    }
    pub fn new(parent: HWND, point: Pt, display: &Monitor, size: f32, color: u32) -> Result<Self> {
        let s = display.scale;
        let width = ((410. * s) as i32).min(display.size.cx - 12);
        let height = ((121. * s) as i32).min(display.size.cy - 12);
        let x = (point.X as i32).clamp(6, display.size.cx - width - 6);
        let y = (point.Y as i32).clamp(6, display.size.cy - height - 6);
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_CLIENTEDGE,
                w!("EDIT"),
                w!(""),
                WS_POPUP
                    | WS_VISIBLE
                    | WS_VSCROLL
                    | WINDOW_STYLE((ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32),
                display.origin.x + x,
                display.origin.y + y,
                width,
                height,
                Some(parent),
                None,
                None,
                None,
            )?;
            let font = CreateFontW(
                -(size as i32),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Malgun Gothic"),
            );
            SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                hwnd,
                windows::Win32::UI::Controls::EM_SETLIMITTEXT,
                Some(WPARAM(4096)),
                None,
            );
            activate(hwnd);
            let _ = SetFocus(Some(hwnd));
            Ok(Self {
                hwnd,
                target: None,
                font,
                origin: Pt::new(x as f32, y as f32),
                size,
                color,
                width: width as f32 - 30. * s,
            })
        }
    }
    pub fn content(&self, surface: &Surface) -> Result<(String, Pt)> {
        self.composition(true);
        unsafe {
            let mut buf = vec![0u16; GetWindowTextLengthW(self.hwnd) as usize + 1];
            let len = GetWindowTextW(self.hwnd, &mut buf) as usize;
            let text = String::from_utf16_lossy(&buf[..len]).replace("\r\n", "\n");
            let extent = surface.measure(&text, self.size, self.width)?;
            Ok((text, extent))
        }
    }
}
impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(self.font.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_window_forwards_sent_and_posted_tray_clicks_once() -> Result<()> {
        let hwnd = window(w!("YeogiPen.TestTray"), None)?;
        unsafe {
            let mut msg = MSG::default();
            let take = |msg: &mut MSG, kind| {
                PeekMessageW(msg, Some(hwnd), kind, kind, PM_REMOVE).as_bool()
            };
            assert!(!IsWindowVisible(hwnd).as_bool());
            SendMessageW(
                hwnd,
                TRAY_CALLBACK,
                Some(WPARAM(1)),
                Some(LPARAM(WM_MOUSEMOVE as isize)),
            );
            assert!(!take(&mut msg, TRAY_ACTION));
            for event in [WM_LBUTTONUP, WM_RBUTTONUP, WM_CONTEXTMENU] {
                for posted in [false, true] {
                    let event = LPARAM(event as isize);
                    if posted {
                        PostMessageW(Some(hwnd), TRAY_CALLBACK, WPARAM(1), event)?;
                        assert!(take(&mut msg, TRAY_CALLBACK));
                        DispatchMessageW(&msg);
                    } else {
                        SendMessageW(hwnd, TRAY_CALLBACK, Some(WPARAM(1)), Some(event));
                    }
                    assert!(take(&mut msg, TRAY_ACTION));
                    assert_eq!(msg.lParam, event);
                    assert!(!take(&mut msg, TRAY_ACTION));
                }
            }
            DestroyWindow(hwnd)?;
        }
        Ok(())
    }
}
