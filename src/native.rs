use crate::{board::Pt, render::Surface};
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
pub const TRAY: u32 = WM_APP + 1;
pub const START: u32 = WM_APP + 2;
pub const RESET_DISPLAY: u32 = WM_APP + 3;
pub const CAPTURE_LOST: u32 = WM_APP + 4;
pub const READD_TRAY: u32 = WM_APP + 5;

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
            WM_CLOSE => {
                PostQuitMessage(0);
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
            lpfnWndProc: Some(window_proc),
            hCursor: LoadCursorW(
                None,
                if owner.is_some() {
                    IDC_ARROW
                } else {
                    IDC_CROSS
                },
            )?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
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
pub fn set_input(hwnd: HWND, pass: bool, cursor: PCWSTR) -> Result<()> {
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
        let handle = LoadCursorW(None, cursor)?;
        SetClassLongPtrW(hwnd, GCLP_HCURSOR, handle.0 as isize);
        if !pass {
            SetCursor(Some(handle));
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

pub struct Tray {
    data: NOTIFYICONDATAW,
    pub present: bool,
    pub toggle_key: bool,
    pub quick_key: bool,
}
impl Tray {
    pub fn new(hwnd: HWND) -> Result<Self> {
        // Draw the mint pen at 32px using the Win32 AND mask and BGRA bits.
        let mut pixels = [0u8; 32 * 32 * 4];
        let mut mask = [255u8; 128];
        for y in 0..32usize {
            for x in 0..32usize {
                let (u, v) = (x as i32, 31 - y as i32);
                if (u - 15).pow(2) + (v - 15).pow(2) > 232 {
                    continue;
                }
                let i = 32 * y + x;
                mask[i / 8] &= !(128 >> (i % 8));
                let nib =
                    (u + v - 29).abs() <= 3 && (5..=24).contains(&u) && (u - v - 10).abs() > 1;
                let tail = (24..=25).contains(&v) && (6..=22).contains(&u);
                let c = if nib || tail {
                    [208, 242, 130, 255]
                } else {
                    [41, 26, 16, 255]
                };
                pixels[i * 4..i * 4 + 4].copy_from_slice(&c);
            }
        }
        unsafe {
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: TRAY,
                hIcon: CreateIcon(None, 32, 32, 1, 32, mask.as_ptr(), pixels.as_ptr())?,
                ..Default::default()
            };
            for (ch, c) in data
                .szTip
                .iter_mut()
                .zip("여기펜 — 클릭하여 필기 시작 또는 끝내기".encode_utf16())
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
            Ok(Self {
                present: Shell_NotifyIconW(NIM_ADD, &data).as_bool(),
                data,
                toggle_key,
                quick_key,
            })
        }
    }
    pub fn readd(&mut self) {
        unsafe {
            self.present = Shell_NotifyIconW(NIM_ADD, &self.data).as_bool();
        }
    }
    pub fn menu(&self, active: bool) -> Result<i32> {
        unsafe {
            let p = mouse()?;
            let menu = CreatePopupMenu()?;
            let result = (|| {
                AppendMenuW(
                    menu,
                    MF_STRING,
                    1,
                    if active {
                        w!("필기 끝내기")
                    } else {
                        w!("연속 필기")
                    },
                )?;
                AppendMenuW(menu, MF_STRING, 2, w!("한 번 짚기"))?;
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
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
            let _ = DestroyIcon(self.data.hIcon);
        }
    }
}

pub struct Editor {
    pub hwnd: HWND,
    font: HFONT,
    pub origin: Pt,
    pub size: f32,
    pub color: u32,
    pub width: f32,
}
impl Editor {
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
                font,
                origin: Pt::new(x as f32, y as f32),
                size,
                color,
                width: width as f32 - 30. * s,
            })
        }
    }
    pub fn content(&self, surface: &Surface) -> Result<(String, Pt)> {
        unsafe {
            let ime = ImmGetContext(self.hwnd);
            if !ime.is_invalid() {
                let _ = ImmNotifyIME(ime, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
                let _ = ImmReleaseContext(self.hwnd, ime);
            }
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
