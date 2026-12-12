use crate::{
    board::{Board, COLORS, Element, Pt, Tool},
    capture::{self, Picture},
    native::*,
    render::Surface,
    toolbar::{Button, Toolbar},
};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::*,
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Error, Result},
};

pub struct Session {
    ink: HWND,
    bar: HWND,
    monitor: Monitor,
    layer: Surface,
    toolbar: Toolbar,
    board: Board,
    editor: Option<Editor>,
    flashes: Vec<(Instant, Element)>,
    tool: Tool,
    color: usize,
    heavy: bool,
    previous: HWND,
    pub normal: bool,
    pub finished: bool,
}

const EXPIRE: usize = 1;
const RESTACK: usize = 2;

fn position(l: LPARAM) -> Pt {
    Pt::new(l.0 as i16 as f32, (l.0 >> 16) as i16 as f32)
}

impl Session {
    pub fn new(ink: HWND, bar: HWND, tool: Tool) -> Result<Self> {
        let monitor = Monitor::at_pointer()?;
        let mut s = Self {
            ink,
            bar,
            layer: Surface::new(monitor.size)?,
            toolbar: Toolbar::new(monitor.work, monitor.scale)?,
            monitor,
            board: Board::default(),
            editor: None,
            flashes: vec![],
            tool,
            color: 0,
            heavy: false,
            previous: unsafe { GetForegroundWindow() },
            normal: tool != Tool::Quick,
            finished: false,
        };
        s.select(tool)?;
        Ok(s)
    }
    fn paint_layer(&self) -> Result<()> {
        self.layer.paint(
            self.ink,
            self.monitor.origin,
            self.tool != Tool::Cursor,
            |g| {
                for item in self.board.items.iter().chain(&self.board.preview) {
                    g.element(item)?;
                }
                for (_, item) in &self.flashes {
                    g.element(item)?;
                }
                Ok(())
            },
        )
    }
    fn paint_bar(&self) -> Result<()> {
        if self.normal {
            self.toolbar
                .paint(self.bar, self.tool, self.color, self.heavy, &self.board)?;
        }
        Ok(())
    }
    fn return_to_desktop(&self) -> Result<()> {
        activate(self.previous);
        // The foreground application processes activation on its own queue.
        // Restack once after it has raised any topmost presentation window.
        unsafe {
            SetTimer(Some(self.ink), RESTACK, 65, None);
        }
        Ok(())
    }
    fn restack(&self) -> Result<()> {
        unsafe {
            let _ = KillTimer(Some(self.ink), RESTACK);
            if self.tool != Tool::Cursor {
                return Ok(());
            }
            for window in [self.ink, self.bar] {
                if IsWindowVisible(window).as_bool() {
                    SetWindowPos(
                        window,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    )?;
                }
            }
        }
        Ok(())
    }
    fn cancel_drag(&mut self) {
        self.board.cancel();
        self.toolbar.drag = None;
        unsafe {
            if [self.ink, self.bar].contains(&GetCapture()) {
                let _ = ReleaseCapture();
            }
        }
    }
    fn commit_text(&mut self) -> Result<()> {
        if let Some(editor) = self.editor.take() {
            let (text, extent) = editor.content(&self.layer)?;
            let gap = editor.size * 0.3;
            let origin = Pt::new(
                editor
                    .origin
                    .X
                    .min(self.monitor.size.cx as f32 - extent.X - gap)
                    .max(gap),
                editor
                    .origin
                    .Y
                    .min(self.monitor.size.cy as f32 - extent.Y - gap)
                    .max(gap),
            );
            self.board
                .add_text(origin, &text, editor.size, editor.color, extent);
            drop(editor);
            activate(self.ink);
            self.paint_layer()?;
            self.paint_bar()?;
        }
        Ok(())
    }
    pub fn select(&mut self, tool: Tool) -> Result<()> {
        self.commit_text()?;
        self.cancel_drag();
        let pass = tool == Tool::Cursor;
        let foreground = unsafe { GetForegroundWindow() };
        if !pass && !foreground.is_invalid() && foreground != self.ink && foreground != self.bar {
            self.previous = foreground;
        }
        self.tool = tool;
        let cursor = match tool {
            Tool::Move => IDC_SIZEALL,
            Tool::Text => IDC_IBEAM,
            Tool::Cursor => IDC_ARROW,
            _ => IDC_CROSS,
        };
        set_input(self.ink, pass, cursor)?;
        self.paint_layer()?;
        show(self.ink, true);
        if pass {
            if foreground == self.ink || foreground == self.bar {
                self.return_to_desktop()?;
            }
        } else {
            activate(self.ink);
            unsafe {
                let _ = SetFocus(Some(self.ink));
            }
        }
        self.paint_bar()?;
        show(self.bar, self.normal);
        Ok(())
    }
    fn width(&self) -> f32 {
        let pair = match self.tool {
            Tool::Marker => [19., 32.],
            Tool::Text => [24., 36.],
            _ => [4., 8.],
        };
        pair[self.heavy as usize] * self.monitor.scale
    }
    fn begin(&mut self, point: Pt) -> Result<()> {
        if self.tool == Tool::Cursor {
            return Ok(());
        }
        if self.editor.is_some() {
            return self.commit_text();
        }
        let color = COLORS[self.color];
        if self.tool == Tool::Text {
            self.editor = Some(Editor::new(
                self.ink,
                point,
                &self.monitor,
                self.width(),
                color,
            )?);
        } else {
            self.board
                .begin(self.tool, point, color, self.width(), self.monitor.scale);
            if self.board.dragging() {
                unsafe {
                    SetCapture(self.ink);
                }
                self.paint_layer()?;
            }
        }
        Ok(())
    }
    fn release(&mut self, point: Pt) -> Result<()> {
        if !self.board.dragging() {
            return Ok(());
        }
        let flash = self.board.finish(point);
        unsafe {
            let _ = ReleaseCapture();
        }
        if let Some(el) = flash {
            self.flashes
                .push((Instant::now() + Duration::from_secs(3), el));
            self.expire()?;
            return self.select(Tool::Cursor);
        }
        self.paint_layer()?;
        self.paint_bar()
    }
    fn expire(&mut self) -> Result<()> {
        let now = Instant::now();
        self.flashes.retain(|(time, _)| *time > now);
        unsafe {
            let _ = KillTimer(Some(self.ink), EXPIRE);
            if let Some((time, _)) = self.flashes.first() {
                let ms = (*time - now).as_millis() as u32 + 1;
                if SetTimer(Some(self.ink), EXPIRE, ms, None) == 0 {
                    return Err(Error::from_thread());
                }
            } else if !self.normal && self.tool == Tool::Cursor {
                self.finished = true;
            }
        }
        self.paint_layer()
    }
    fn capture(&mut self) -> Result<()> {
        self.toolbar.hover = None;
        show(self.bar, false);
        show(self.ink, false);
        let picture = Picture::grab(self.monitor.origin, &self.layer.bitmap);
        show(self.ink, true);
        let outcome = (|| {
            let picture = picture?;
            if let Some(path) = capture::choose_path(self.ink)? {
                picture
                    .save(&path)
                    .map_err(|e| Error::new(E_FAIL, format!("PNG를 저장할 수 없습니다.\n{e}")))?;
            }
            Ok::<(), Error>(())
        })();
        if let Err(e) = outcome {
            alert(&format!("화면 캡처를 완료하지 못했습니다.\n{e}"));
        }
        show(self.bar, true);
        if self.tool == Tool::Cursor {
            self.return_to_desktop()?;
        } else {
            activate(self.ink)
        }
        self.paint_bar()
    }
    fn action(&mut self, btn: Button) -> Result<()> {
        use Button::*;
        self.commit_text()?;
        self.cancel_drag();
        match btn {
            ToolBtn(tool) => return self.select(tool),
            Grip => {
                let p = mouse()?;
                let o = self.toolbar.origin;
                self.toolbar.drag = Some(POINT {
                    x: p.x - o.x,
                    y: p.y - o.y,
                });
                self.toolbar.hover = None;
                unsafe {
                    SetCapture(self.bar);
                }
            }
            Color(i) => {
                self.color = i;
                if matches!(self.tool, Tool::Cursor | Tool::Eraser | Tool::Move) {
                    return self.select(Tool::Pen);
                }
            }
            Size => self.heavy = !self.heavy,
            Undo => self.board.undo(),
            Redo => self.board.redo(),
            Clear => {
                self.board.clear();
                self.flashes.clear();
            }
            Capture => {
                self.paint_layer()?;
                return self.capture();
            }
            Finish => {
                self.finished = true;
                return Ok(());
            }
        }
        self.paint_layer()?;
        self.paint_bar()
    }
    fn key(&mut self, key: u16) -> Result<()> {
        use Button::*;
        if key == VK_ESCAPE.0 {
            if self.board.dragging() || self.toolbar.drag.is_some() {
                self.cancel_drag();
                self.paint_layer()?;
            } else if self.tool == Tool::Quick && self.normal {
                self.select(Tool::Cursor)?;
            } else {
                self.finished = true;
            }
            return Ok(());
        }
        if self.board.dragging() || self.toolbar.drag.is_some() {
            return Ok(());
        }
        if key == VK_DELETE.0 {
            return self.action(Clear);
        }
        if key > 127 {
            return Ok(());
        }
        let btn = if key_down(VK_CONTROL) {
            match key as u8 {
                b'Z' if key_down(VK_SHIFT) => Redo,
                b'Z' => Undo,
                b'Y' => Redo,
                b'S' => Capture,
                _ => return Ok(()),
            }
        } else {
            match key as u8 {
                b'V' => ToolBtn(Tool::Cursor),
                b'P' => ToolBtn(Tool::Pen),
                b'H' => ToolBtn(Tool::Marker),
                b'A' => ToolBtn(Tool::Arrow),
                b'R' => ToolBtn(Tool::Rect),
                b'E' => ToolBtn(Tool::Eraser),
                b'M' => ToolBtn(Tool::Move),
                b'T' => ToolBtn(Tool::Text),
                b'1'..=b'3' => Color(key as usize - b'1' as usize),
                b'B' => Size,
                _ => return Ok(()),
            }
        };
        self.action(btn)
    }
    fn bar_motion(&mut self, point: Pt) -> Result<()> {
        if let Some(d) = self.toolbar.drag {
            let p = mouse()?;
            let work = self.monitor.work;
            let size = self.toolbar.surface.bitmap.size;
            let x = (p.x - d.x).clamp(work.left, (work.right - size.cx).max(work.left));
            let y = (p.y - d.y).clamp(work.top, (work.bottom - size.cy).max(work.top));
            self.toolbar.origin = POINT { x, y };
            unsafe {
                SetWindowPos(
                    self.bar,
                    None,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
            }
        } else {
            let hit = self.toolbar.hit(point);
            if self.toolbar.hover != hit {
                self.toolbar.hover = hit;
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.bar,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
                self.paint_bar()?;
            }
        }
        Ok(())
    }
    pub fn process(&mut self, msg: &MSG) -> Result<bool> {
        let (hwnd, kind, key) = (msg.hwnd, msg.message, msg.wParam.0 as u16);
        if self.editor.as_ref().is_some_and(|edit| edit.hwnd == hwnd) {
            if kind == WM_KEYDOWN && key == VK_ESCAPE.0 {
                self.editor = None;
                activate(self.ink);
                return Ok(true);
            }
            if kind == WM_KEYDOWN && key == VK_RETURN.0 && !key_down(VK_SHIFT) {
                self.commit_text()?;
                return Ok(true);
            }
            if kind == WM_SYSKEYDOWN && key == VK_F4.0 {
                self.editor = None;
                activate(self.ink);
                return Ok(true);
            }
            return Ok(false);
        }
        let p = position(msg.lParam);
        if hwnd == self.bar {
            match kind {
                WM_LBUTTONDOWN => {
                    if let Some(b) = self.toolbar.hit(p) {
                        self.action(b)?;
                    }
                }
                WM_MOUSEMOVE => self.bar_motion(p)?,
                WM_LBUTTONUP if self.toolbar.drag.take().is_some() => unsafe {
                    let _ = ReleaseCapture();
                },
                WM_MOUSELEAVE => {
                    self.toolbar.hover = None;
                    self.paint_bar()?;
                }
                CAPTURE_LOST => {
                    if unsafe { GetCapture() } != self.bar {
                        self.toolbar.drag = None;
                    }
                }
                _ => return Ok(false),
            }
        } else if hwnd == self.ink {
            match kind {
                WM_LBUTTONDOWN => self.begin(p)?,
                WM_MOUSEMOVE if self.board.dragging() => {
                    self.board.update(p);
                    self.paint_layer()?;
                }
                WM_LBUTTONUP => self.release(p)?,
                WM_KEYDOWN if self.tool != Tool::Cursor => {
                    if msg.lParam.0 & (1 << 30) == 0 {
                        self.key(key)?;
                    }
                }
                WM_TIMER if msg.wParam.0 == EXPIRE => self.expire()?,
                WM_TIMER if msg.wParam.0 == RESTACK => self.restack()?,
                CAPTURE_LOST if self.board.dragging() && unsafe { GetCapture() } != hwnd => {
                    self.board.cancel();
                    self.paint_layer()?;
                }
                _ => return Ok(false),
            }
        } else {
            return Ok(false);
        }
        Ok(true)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.editor = None;
        self.cancel_drag();
        unsafe {
            let _ = KillTimer(Some(self.ink), EXPIRE);
            let _ = KillTimer(Some(self.ink), RESTACK);
            let restore = GetForegroundWindow() == self.ink;
            show(self.bar, false);
            show(self.ink, false);
            if restore {
                activate(self.previous);
            }
        }
    }
}
