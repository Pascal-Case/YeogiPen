#![windows_subsystem = "windows"]

mod board;
mod capture;
mod cursor;
mod help;
mod native;
mod render;
mod session;
mod toolbar;

use board::Tool;
use native::*;
use session::Session;
use windows::{
    Win32::{
        Foundation::*,
        System::Com::*,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{Error, Result},
};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        if let Err(err) = run() {
            alert(&format!("여기펜을 실행할 수 없습니다.\n{err}"));
        }
        if com {
            CoUninitialize();
        }
    }
}

fn run() -> Result<()> {
    unsafe {
        if let Ok(existing) = FindWindowW(INK_CLASS, None) {
            return PostMessageW(Some(existing), START, WPARAM(0), LPARAM(0));
        }
        let ink = window(INK_CLASS, None)?;
        let bar = window(BAR_CLASS, Some(ink))?;
        let mut tray = Tray::new(ink)?;
        if !tray.toggle_key || !tray.quick_key || !tray.visibility_key || !tray.pause_key {
            alert(
                "다른 앱에서 단축키를 사용 중입니다. 알림 영역의 여기펜 아이콘으로도 시작할 수 있습니다.",
            );
        }
        let mut active = Some(Session::start(ink, bar, Tool::Pen, Monitor::at_pointer()?)?);
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 => break,
                _ => (),
            }
            if let Some(session) = &active
                && session.confirming()
                && matches!(msg.message, WM_HOTKEY | START | TRAY_ACTION)
            {
                session.focus_confirmation();
                continue;
            }
            let command = match msg.message {
                CLOSE_REQUEST if msg.hwnd == ink => 3,
                WM_HOTKEY => msg.wParam.0 as i32,
                START => 4,
                TRAY_ACTION if msg.hwnd == ink => match msg.lParam.0 as u32 {
                    WM_LBUTTONUP => 1,
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        tray.menu(active.is_some(), active.as_ref().is_some_and(|s| s.hidden))?
                    }
                    _ => 0,
                },
                READD_TRAY if msg.hwnd == ink => {
                    tray.readd();
                    continue;
                }
                RESET_DISPLAY if msg.hwnd == ink => {
                    active = None;
                    continue;
                }
                _ => 0,
            };
            match command {
                TOGGLE_PAUSE => {
                    if let Some(s) = &mut active {
                        s.toggle_pause()?;
                    } else {
                        active = Some(Session::start(ink, bar, Tool::Pen, Monitor::at_pointer()?)?);
                    }
                }
                TOGGLE_VISIBILITY => {
                    if let Some(s) = &mut active {
                        s.toggle_visibility()?;
                    }
                }
                1 | 2 | 4 => {
                    let monitor = Monitor::at_pointer()?;
                    let tool = if command == 2 { Tool::Quick } else { Tool::Pen };
                    match &mut active {
                        Some(s)
                            if command == 1
                                && (msg.message == TRAY_ACTION
                                    || (!s.hidden && s.normal && s.on_monitor(monitor))) =>
                        {
                            s.request_stop(false)?;
                        }
                        Some(s) => {
                            s.normal |= tool == Tool::Pen;
                            s.select_on(tool, monitor)?;
                        }
                        None => active = Some(Session::start(ink, bar, tool, monitor)?),
                    }
                }
                3 => match &mut active {
                    Some(s) => s.request_stop(true)?,
                    None => break,
                },
                _ => {
                    let handled = if let Some(s) = &mut active {
                        s.process(&msg)?
                    } else {
                        false
                    };
                    if !handled {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            if active.as_ref().is_some_and(|s| s.finished) {
                active = None;
            }
            if active.is_none() && !tray.present {
                break;
            }
        }
        drop(active);
        drop(tray);
        let _ = DestroyWindow(ink);
    }
    Ok(())
}
