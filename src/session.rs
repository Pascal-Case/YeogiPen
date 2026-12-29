use crate::{
    board::{Board, COLORS, Element, PageTurn, Pages, Pt, Shape, Tool},
    capture::{self, Destination, Picture},
    cursor::Pointer,
    native::*,
    render::{Surface, Zoom},
    toolbar::{Button, Mode, Page, Popup, Question, Side, Toolbar, View},
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Error, Result},
};

pub struct Session {
    ink: HWND,
    pointer: Pointer,
    bar: HWND,
    monitor: Monitor,
    layer: Surface,
    toolbar: Toolbar,
    popup: Option<Popup>,
    pending: Option<Pending>,
    placements: HashMap<(i32, i32), (Side, POINT)>,
    storage: capture::Storage,
    resume: Tool,
    fixed: bool,
    snap: bool,
    bar_drag: Option<BarDrag>,
    selection: Option<capture::Selection>,
    zoom: Option<ZoomSession>,
    notice: Option<String>,
    help_open: bool,
    pages: Pages,
    other_pages: HashMap<(i32, i32), Pages>,
    editor: Option<Editor>,
    flashes: Vec<Flash>,
    laser: LaserTrail,
    spotlight: Option<Spotlight>,
    tool: Tool,
    color: usize,
    heavy: bool,
    previous: HWND,
    holding_space: bool,
    pub hidden: bool,
    pub normal: bool,
    pub finished: bool,
}

const FADE_TIMER: usize = 1;
const LASER_TIMER: usize = 3;
const TRAIL_TIME: Duration = Duration::from_millis(220);
const RESTACK: usize = 2;
const SPACE_TIMER: usize = 5;
const NOTICE_TIMER: usize = 4;
const FLASH_LIFETIME: Duration = Duration::from_secs(3);
const FADE_TIME: Duration = Duration::from_millis(600);
const FRAME_TIME: Duration = Duration::from_millis(16);

struct ZoomSession {
    view: Zoom,
    original: Board,
    fixed: bool,
    snap: bool,
    tool: Tool,
    color: usize,
    heavy: bool,
}

struct BarDrag {
    offset: Pt,
    moving: bool,
}

#[derive(Clone, Copy)]
enum Transition {
    Stop,
    Quit,
    FinishZoom,
    Select(Tool, Monitor),
    DropBar(Monitor, POINT, Pt),
}
struct Pending {
    next: Transition,
    panel: Popup,
    focus: HWND,
}

struct Spotlight {
    center: Pt,
    radius: f32,
    rectangular: bool,
}

struct Flash {
    stroke: Element,
    expires: Instant,
}

#[derive(Default)]
struct LaserTrail {
    head: Option<Pt>,
    tail: std::collections::VecDeque<(Pt, Instant)>,
}

impl LaserTrail {
    fn move_to(&mut self, p: Pt, now: Instant) {
        if let Some(old) = self.head.replace(p) {
            if old == p {
                return;
            }
            self.tail.push_back((old, now));
        }
    }
    fn expire(&mut self, now: Instant) {
        while self
            .tail
            .front()
            .is_some_and(|(_, t)| now.duration_since(*t) >= TRAIL_TIME)
        {
            self.tail.pop_front();
        }
    }
    fn paint(&self, g: &Surface, now: Instant, scale: f32, color: u32) {
        let Some(p) = self.head else { return };
        let mut next = p;
        for &(point, time) in self.tail.iter().rev() {
            let f =
                (1. - now.duration_since(time).as_secs_f32() / TRAIL_TIME.as_secs_f32()).max(0.);
            if f > 0. {
                g.color(color, 0.72 * f);
                g.line(point, next, scale * (1. + 5. * f));
            }
            next = point;
        }
        for (r, alpha) in [(16., 0.13), (11., 0.32), (6., 1.)] {
            g.color(color, alpha);
            g.disk(p, r * scale);
        }
        g.color(0xffffff, 1.);
        g.disk(p, 2.7 * scale);
    }
}

impl Flash {
    fn opacity(&self, now: Instant) -> f32 {
        let left = self.expires.saturating_duration_since(now);
        let t = (left.as_secs_f32() / FADE_TIME.as_secs_f32()).min(1.);
        t * t * (3. - 2. * t)
    }

    fn next_frame(&self, now: Instant) -> Duration {
        let left = self.expires.saturating_duration_since(now);
        // Sleep through the fully opaque part of the stroke's lifetime.
        left.saturating_sub(FADE_TIME).max(FRAME_TIME).min(left)
    }
}

fn position(l: LPARAM) -> Pt {
    Pt::new(l.0 as i16 as f32, (l.0 >> 16) as i16 as f32)
}

fn capture_shortcut(key: u16, shift: bool) -> Option<Button> {
    match (VIRTUAL_KEY(key), shift) {
        (VK_S, false) => Some(Button::Capture),
        (VK_C, false) => Some(Button::Copy),
        (VK_S, true) => Some(Button::SaveArea),
        (VK_C, true) => Some(Button::CopyArea),
        _ => None,
    }
}

impl Session {
    fn new(ink: HWND, bar: HWND, tool: Tool, monitor: Monitor) -> Result<Self> {
        Ok(Self {
            ink,
            pointer: Pointer::new(ink),
            bar,
            layer: Surface::new(monitor.size)?,
            toolbar: Toolbar::new(monitor.work, monitor.scale)?,
            popup: None,
            pending: None,
            placements: HashMap::new(),
            storage: capture::Storage::load(),
            resume: if tool == Tool::Cursor {
                Tool::Pen
            } else {
                tool
            },
            fixed: false,
            snap: false,
            bar_drag: None,
            selection: None,
            zoom: None,
            notice: None,
            help_open: false,
            monitor,
            pages: Pages::default(),
            other_pages: HashMap::new(),
            editor: None,
            flashes: vec![],
            laser: LaserTrail::default(),
            spotlight: None,
            tool,
            color: 0,
            heavy: false,
            previous: unsafe { GetForegroundWindow() },
            holding_space: false,
            hidden: false,
            normal: tool != Tool::Quick,
            finished: false,
        })
    }
    pub fn start(ink: HWND, bar: HWND, tool: Tool, monitor: Monitor) -> Result<Self> {
        let mut s = Self::new(ink, bar, tool, monitor)?;
        s.select(tool)?;
        Ok(s)
    }
    pub fn on_monitor(&self, monitor: Monitor) -> bool {
        self.monitor.origin == monitor.origin
    }
    fn has_work(&self) -> bool {
        self.pages.has_work()
            || self.editor.as_ref().is_some_and(Editor::has_text)
            || self.other_pages.values().any(Pages::has_work)
            || self.zoom.as_ref().is_some_and(|z| z.original.has_work())
    }
    fn warning(&self, next: Transition) -> Option<Question> {
        let zoom_work = self.zoom.is_some()
            && (self.pages.current.has_work()
                || self.editor.as_ref().is_some_and(Editor::has_text));
        match next {
            Transition::Stop => self.has_work().then_some(Question::Stop),
            Transition::Quit => self.has_work().then_some(Question::Quit),
            Transition::FinishZoom => zoom_work.then_some(Question::FinishZoom),
            Transition::Select(Tool::Cursor, _) => zoom_work.then_some(Question::Pause),
            Transition::Select(_, m) | Transition::DropBar(m, _, _) => {
                (zoom_work && self.monitor != m).then_some(Question::MoveScreen)
            }
        }
    }
    pub fn request_stop(&mut self, quit: bool) -> Result<()> {
        self.request(if quit {
            Transition::Quit
        } else {
            Transition::Stop
        })
    }
    pub fn confirming(&self) -> bool {
        self.pending.is_some()
    }
    pub fn focus_confirmation(&self) {
        if let Some(pending) = &self.pending {
            activate(pending.panel.hwnd);
        }
    }
    fn request(&mut self, next: Transition) -> Result<()> {
        if self.confirming() {
            self.focus_confirmation();
            return Ok(());
        }
        let Some(question) = self.warning(next) else {
            return self.apply_transition(next);
        };
        if self.holding_space {
            self.release_space()?;
        }
        if self.selection.is_some() {
            // Restore click-through when an area selection was started from pause.
            self.end_selection(None)?;
        } else if self.pages.current.dragging() || self.bar_drag.is_some() {
            self.cancel_drag()?;
            self.paint_layer()?;
        }
        self.close_popup()?;
        let focus = unsafe { GetForegroundWindow() };
        let panel = match Popup::new(
            self.bar,
            Page::Ask(question),
            &self.toolbar,
            self.monitor,
            &self.view(),
        ) {
            Ok(panel) => panel,
            Err(err) => {
                alert(&format!("확인창을 열지 못해 작업을 취소했습니다.\n{err}"));
                return Ok(());
            }
        };
        self.pending = Some(Pending { next, panel, focus });
        self.focus_confirmation();
        Ok(())
    }
    fn apply_transition(&mut self, next: Transition) -> Result<()> {
        match next {
            Transition::Stop => self.finished = true,
            Transition::Quit => unsafe { PostQuitMessage(0) },
            Transition::FinishZoom => {
                self.leave_zoom();
                self.select(self.tool)?;
            }
            Transition::Select(tool, target) => self.apply_selection(tool, target)?,
            Transition::DropBar(target, point, offset) => {
                self.switch_monitor(target)?;
                self.toolbar.place(point, offset, target.work);
                self.paint_layer()?;
                self.paint_bar()?;
            }
        }
        Ok(())
    }
    fn answer(&mut self, button: Button) -> Result<()> {
        let Some(Pending { next, panel, focus }) = self.pending.take() else {
            return Ok(());
        };
        drop(panel);
        activate(focus);
        if button == Button::SaveAndLeave {
            self.commit_text()?;
            let saved = self.save_zoom();
            self.paint_layer()?;
            match saved {
                Ok(true) => (),
                Ok(false) => return Ok(()),
                Err(err) => {
                    alert(&format!("확대 화면을 저장하지 못했습니다.\n{err}"));
                    return Ok(());
                }
            }
        } else if button != Button::Discard {
            return Ok(());
        }
        self.apply_transition(next)
    }
    fn prompt_input(&mut self, msg: &MSG) -> Result<bool> {
        let panel = &self.pending.as_ref().unwrap().panel;
        match msg.message {
            WM_KEYDOWN if matches!(VIRTUAL_KEY(msg.wParam.0 as u16), VK_ESCAPE | VK_RETURN) => {
                self.answer(Button::Cancel)?;
            }
            CLOSE_REQUEST if msg.hwnd == panel.hwnd => self.answer(Button::Cancel)?,
            WM_LBUTTONDOWN | WM_MOUSEMOVE if msg.hwnd == panel.hwnd => {
                let hit = panel.hit(position(msg.lParam));
                if msg.message == WM_LBUTTONDOWN {
                    if let Some(button) = hit {
                        self.answer(button)?;
                    }
                } else if panel.hover != hit {
                    self.pending.as_mut().unwrap().panel.hover = hit;
                    self.pending.as_ref().unwrap().panel.paint(&self.view())?;
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => self.answer(Button::Cancel)?,
            WM_KEYFIRST..=WM_KEYLAST | WM_MOUSEFIRST..=WM_MOUSELAST => (),
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub fn toggle_visibility(&mut self) -> Result<()> {
        if self.hidden {
            return self.select(self.tool);
        }
        self.close_popup()?;
        self.stop_space();
        self.commit_text()?;
        self.cancel_drag()?;
        self.toolbar.hover = None;
        self.help_open = false;
        self.hidden = true;
        let foreground = unsafe { GetForegroundWindow() };
        show(self.bar, false);
        show(self.ink, false);
        if foreground == self.ink || foreground == self.bar {
            activate(self.previous);
        }
        Ok(())
    }
    fn switch_monitor(&mut self, target: Monitor) -> Result<()> {
        if self.monitor == target {
            return Ok(());
        }
        self.leave_zoom();
        let mut toolbar = Toolbar::new(target.work, target.scale)?;
        let old = self.monitor.origin;
        let to = target.origin;
        self.placements
            .insert((old.x, old.y), (self.toolbar.side, self.toolbar.position()));
        let placement = self.placements.get(&(to.x, to.y)).copied();
        let side = placement.map_or(self.toolbar.side, |p| p.0);
        toolbar.set_layout(target.work, target.scale, side, self.tool == Tool::Cursor)?;
        if self.toolbar.collapsed() {
            toolbar.toggle(target.work)?;
        }
        if let Some((_, p)) = placement {
            toolbar.restore(p, target.work);
        }
        if self.monitor.size != target.size {
            self.layer = Surface::new(target.size)?;
        }
        // Only the active screen needs a bitmap. Desktop origins are stable until
        // WM_DISPLAYCHANGE ends this session, including screens left of the primary.
        if !self.on_monitor(target) {
            let from = self.monitor.origin;
            let to = target.origin;
            let next = self.other_pages.remove(&(to.x, to.y)).unwrap_or_default();
            self.other_pages
                .insert((from.x, from.y), std::mem::replace(&mut self.pages, next));
            self.notice = None;
            self.clear_flashes();
        }
        self.monitor = target;
        self.toolbar = toolbar;
        Ok(())
    }
    fn enter_zoom(&mut self, view: Zoom) {
        self.clear_flashes();
        self.zoom = Some(ZoomSession {
            view,
            original: std::mem::take(&mut self.pages.current),
            fixed: self.fixed,
            snap: self.snap,
            tool: self.tool,
            color: self.color,
            heavy: self.heavy,
        });
    }
    fn leave_zoom(&mut self) {
        if let Some(zoom) = self.zoom.take() {
            self.clear_flashes();
            self.pages.current = zoom.original;
            self.tool = zoom.tool;
            self.resume = zoom.tool;
            self.fixed = zoom.fixed;
            self.snap = zoom.snap;
            self.color = zoom.color;
            self.heavy = zoom.heavy;
        }
    }
    fn ink_point(&self, point: Pt) -> Pt {
        self.zoom.as_ref().map_or(point, |z| z.view.to_local(point))
    }
    fn ink_scale(&self) -> f32 {
        self.zoom.as_ref().map_or(1., |z| z.view.factor.recip())
    }
    fn draw_content(&self, g: &Surface, now: Instant, editing: bool) -> Result<()> {
        if let Some(zoom) = &self.zoom {
            zoom.view.paint(g);
            g.ink_transform(Some(&zoom.view));
        }
        let draw_ink = || -> Result<()> {
            let editing_text = self.editor.as_ref().and_then(|editor| editor.target);
            for (index, item) in self
                .pages
                .current
                .items
                .iter()
                .chain(&self.pages.current.preview)
                .enumerate()
            {
                if editing && editing_text == Some(index) {
                    continue;
                }
                g.element(item, 1.)?;
                if editing
                    && self.tool == Tool::Move
                    && self.selection.is_none()
                    && !self.holding_space
                    && self.spotlight.is_none()
                    && let Some(points) = item.handles()
                {
                    g.handles(points, self.monitor.scale * self.ink_scale());
                }
            }
            for flash in &self.flashes {
                g.element(&flash.stroke, flash.opacity(now))?;
            }
            Ok(())
        };
        let result = draw_ink();
        if self.zoom.is_some() {
            g.ink_transform(None);
        }
        result
    }
    fn paint_layer(&self) -> Result<()> {
        self.layer.paint(
            self.ink,
            self.monitor.origin,
            self.tool != Tool::Cursor
                || self.selection.is_some()
                || self.help_open
                || self.popup.is_some(),
            |g| {
                let now = Instant::now();
                self.draw_content(g, now, true)?;
                if let Some(selection) = &self.selection {
                    selection.paint(g, self.monitor.scale)?;
                }
                if self.help_open {
                    return crate::help::paint(g, self.monitor.scale);
                }
                if let Some(message) = &self.notice {
                    let s = self.monitor.scale;
                    let x = self.monitor.size.cx as f32 / 2.;
                    let width = g.measure(message, 14. * s, 1000.)?.X + 48. * s;
                    g.color(0x101a29, 0.97);
                    g.box_area(
                        crate::render::rect(x - width / 2., 30. * s, width, 38. * s),
                        8. * s,
                        0.,
                    );
                    g.color(0x82f2d0, 1.);
                    g.label(message, 14. * s, Pt::new(x, 49. * s))?;
                }
                self.laser
                    .paint(g, now, self.monitor.scale, COLORS[self.color]);
                if let Some(spot) = &self.spotlight {
                    g.spotlight(
                        spot.center,
                        spot.radius * self.monitor.scale,
                        spot.rectangular,
                    )?;
                }
                Ok(())
            },
        )
    }
    fn mode(&self) -> Mode {
        Mode {
            fixed: self.fixed,
            snap: self.snap,
            spot: self.spotlight.is_some(),
            zoom: self.zoom.is_some(),
            rectangular: self.spotlight.as_ref().is_some_and(|s| s.rectangular),
        }
    }
    fn view(&self) -> View<'_> {
        View {
            hidden: self.hidden,
            has_work: self.has_work(),
            mode: self.mode(),
            tool: self.tool,
            side: self.toolbar.side,
            color: self.color,
            heavy: self.heavy,
            storage: &self.storage,
            pages: &self.pages,
        }
    }
    fn open_popup(&mut self, page: Page) -> Result<()> {
        self.toolbar.hover = None;
        self.paint_bar()?;
        self.popup = Some(Popup::new(
            self.bar,
            page,
            &self.toolbar,
            self.monitor,
            &self.view(),
        )?);
        self.refresh_cursor()?;
        if self.tool == Tool::Cursor {
            set_passthrough(self.ink, false)?;
            self.paint_layer()?;
        }
        // The toolbar and its owned menus use WS_EX_NOACTIVATE.
        self.focus_ink();
        Ok(())
    }
    fn close_popup(&mut self) -> Result<()> {
        if self.popup.take().is_none() {
            return Ok(());
        }
        self.refresh_cursor()?;
        if self.tool == Tool::Cursor {
            set_passthrough(self.ink, true)?;
            self.paint_layer()?;
            self.return_to_desktop()?;
        }
        Ok(())
    }
    pub fn toggle_pause(&mut self) -> Result<()> {
        self.normal = true;
        let next = if self.tool == Tool::Cursor || self.hidden {
            self.resume
        } else {
            Tool::Cursor
        };
        self.select(next)
    }
    fn pointer_tool(&self) -> Button {
        if self.holding_space || self.help_open || self.popup.is_some() {
            Button::ToolBtn(Tool::Cursor)
        } else if let Some(selection) = &self.selection {
            match selection.destination {
                Destination::Png => Button::Capture,
                Destination::Clipboard => Button::CopyArea,
                Destination::Zoom => Button::Magnify,
            }
        } else if self.spotlight.is_some() {
            Button::Spotlight
        } else if self.fixed && matches!(self.tool, Tool::Rect | Tool::Ellipse) {
            Button::Fixed(self.tool)
        } else {
            Button::ToolBtn(self.tool)
        }
    }
    fn refresh_cursor(&mut self) -> Result<()> {
        self.pointer.update(
            self.pointer_tool(),
            COLORS[self.color],
            self.heavy,
            self.monitor.scale,
        )
    }
    fn paint_bar(&mut self) -> Result<()> {
        self.refresh_cursor()?;
        if self.normal {
            self.toolbar.paint(
                self.bar,
                self.tool,
                self.color,
                self.heavy,
                &self.pages.current,
                self.mode(),
            )?;
        }
        Ok(())
    }
    fn focus_ink(&mut self) {
        unsafe {
            let foreground = GetForegroundWindow();
            if !foreground.is_invalid() && foreground != self.ink && foreground != self.bar {
                self.previous = foreground;
            }
            activate(self.ink);
            let _ = SetFocus(Some(self.ink));
        }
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
            if self.tool != Tool::Cursor && !self.holding_space {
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
    fn cancel_drag(&mut self) -> Result<()> {
        if self.spotlight.take().is_some() {
            self.paint_layer()?;
        }
        if self.laser.head.is_some() {
            self.stop_laser();
            self.paint_layer()?;
        }
        self.pages.current.cancel();
        if self.selection.take().is_some() {
            show(self.bar, self.normal);
        }
        self.end_bar_drag(None)?;
        unsafe {
            if GetCapture() == self.ink {
                let _ = ReleaseCapture();
            }
        }
        Ok(())
    }
    fn commit_text(&mut self) -> Result<()> {
        if let Some(editor) = self.editor.take() {
            let (text, extent) = editor.content(&self.layer)?;
            let scale = self.ink_scale();
            if let Some(index) = editor.target {
                self.pages.current.edit_text(index, &text, extent * scale);
            } else {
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
                self.pages.current.add_text(
                    self.ink_point(origin),
                    &text,
                    editor.size * scale,
                    editor.color,
                    extent * scale,
                );
            }
            drop(editor);
            activate(self.ink);
            self.paint_layer()?;
            self.paint_bar()?;
        }
        Ok(())
    }
    fn select(&mut self, tool: Tool) -> Result<()> {
        self.select_on(tool, self.monitor)
    }
    pub fn select_on(&mut self, tool: Tool, monitor: Monitor) -> Result<()> {
        if tool == Tool::Cursor && !self.normal && self.has_work() {
            return self.request_stop(false);
        }
        self.request(Transition::Select(tool, monitor))
    }
    fn apply_selection(&mut self, tool: Tool, monitor: Monitor) -> Result<()> {
        self.stop_space();
        self.popup = None;
        self.toolbar.hover = None;
        self.hidden = false;
        self.commit_text()?;
        self.cancel_drag()?;
        if tool == Tool::Cursor {
            self.leave_zoom();
        }
        self.switch_monitor(monitor)?;
        self.help_open = false;
        let pass = tool == Tool::Cursor;
        if !pass {
            if self.resume != tool {
                self.fixed = false;
            }
            self.resume = tool;
        }
        self.toolbar
            .set_layout(monitor.work, monitor.scale, self.toolbar.side, pass)?;
        self.tool = tool;
        if pass && !self.normal && self.flashes.is_empty() {
            self.finished = true;
            return Ok(());
        }
        set_passthrough(self.ink, pass)?;
        self.paint_layer()?;
        show(self.ink, true);
        if pass {
            let foreground = unsafe { GetForegroundWindow() };
            if foreground == self.ink || foreground == self.bar {
                self.return_to_desktop()?;
            }
        } else {
            self.focus_ink();
        }
        self.paint_bar()?;
        show(self.bar, self.normal);
        Ok(())
    }
    fn width(&self) -> f32 {
        let pair = match self.tool {
            Tool::Marker => [19., 32.],
            Tool::Text => [24., 36.],
            Tool::Number => [34., 46.],
            _ => [4., 8.],
        };
        pair[self.heavy as usize] * self.monitor.scale
    }
    fn constrained(&self, shift: bool) -> bool {
        shift
            || (self.fixed && matches!(self.tool, Tool::Rect | Tool::Ellipse))
            || (self.snap && matches!(self.tool, Tool::Arrow | Tool::Line | Tool::Marker))
    }
    fn begin(&mut self, point: Pt) -> Result<()> {
        if self.tool == Tool::Laser {
            return Ok(());
        }
        if self.tool == Tool::Cursor {
            return Ok(());
        }
        if self.editor.is_some() {
            return self.commit_text();
        }
        let color = COLORS[self.color];
        if self.tool == Tool::Text {
            let scale = self.ink_scale();
            let board = &self.pages.current;
            self.editor = Some(
                if let Some(index) =
                    board.text_at(self.ink_point(point), self.monitor.scale * scale)
                {
                    let item = &board.items[index];
                    let Shape::Text { value, .. } = &item.shape else {
                        unreachable!()
                    };
                    let origin = self
                        .zoom
                        .as_ref()
                        .map_or(item.offset, |z| z.view.origin + item.offset * z.view.factor);
                    let mut editor = Editor::new(
                        self.ink,
                        origin,
                        &self.monitor,
                        item.size / scale,
                        item.color,
                    )?;
                    editor.prefill(index, value)?;
                    editor
                } else {
                    Editor::new(self.ink, point, &self.monitor, self.width(), color)?
                },
            );
            self.paint_layer()?;
        } else {
            let scale = self.ink_scale();
            self.pages.current.begin(
                self.tool,
                self.ink_point(point),
                color,
                self.width() * scale,
                self.monitor.scale * scale,
            );
            if self.tool == Tool::Number {
                self.paint_layer()?;
                return self.paint_bar();
            }
            if self.pages.current.dragging() {
                self.pages
                    .current
                    .constrain(self.constrained(key_down(VK_SHIFT)));
                unsafe {
                    SetCapture(self.ink);
                }
                self.paint_layer()?;
            }
        }
        Ok(())
    }
    fn release(&mut self, point: Pt) -> Result<()> {
        if !self.pages.current.dragging() {
            return Ok(());
        }
        let flash = self.pages.current.finish(self.ink_point(point));
        unsafe {
            let _ = ReleaseCapture();
        }
        if let Some(stroke) = flash {
            self.flashes.push(Flash {
                stroke,
                expires: Instant::now() + FLASH_LIFETIME,
            });
            return self.update_flashes();
        }
        self.paint_layer()?;
        self.paint_bar()
    }
    fn stop_laser(&mut self) {
        self.laser = LaserTrail::default();
        unsafe {
            let _ = KillTimer(Some(self.ink), LASER_TIMER);
        }
    }
    fn toggle_spotlight(&mut self) -> Result<()> {
        if self.spotlight.take().is_none() {
            self.cancel_drag()?;
            let cursor = mouse()?;
            let origin = self.monitor.origin;
            let size = self.monitor.size;
            let center = Pt::new(
                (cursor.x - origin.x).clamp(0, size.cx - 1) as f32,
                (cursor.y - origin.y).clamp(0, size.cy - 1) as f32,
            );
            self.spotlight = Some(Spotlight {
                center,
                radius: 112.,
                rectangular: false,
            });
        }
        self.paint_layer()?;
        self.paint_bar()
    }
    fn spotlight_input(&mut self, msg: &MSG, p: Pt) -> Result<bool> {
        let Some(spot) = self.spotlight.as_mut() else {
            return Ok(false);
        };
        match msg.message {
            WM_MOUSEMOVE if p == spot.center => return Ok(true),
            WM_MOUSEMOVE => spot.center = p,
            WM_RBUTTONDOWN => spot.rectangular = !spot.rectangular,
            WM_MOUSEWHEEL => {
                let steps = (msg.wParam.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32;
                spot.radius = (spot.radius + steps * 16.).clamp(32., 480.);
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP => return Ok(true),
            WM_KEYDOWN if msg.wParam.0 == VK_ESCAPE.0 as usize => {
                self.toggle_spotlight()?;
                return Ok(true);
            }
            _ => return Ok(false),
        }
        self.paint_layer()?;
        Ok(true)
    }
    fn point_laser(&mut self, p: Pt) -> Result<()> {
        if self.laser.head.is_none() {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.ink,
                ..Default::default()
            };
            unsafe {
                TrackMouseEvent(&mut track)?;
            }
        }
        let idle = self.laser.tail.is_empty();
        self.laser.move_to(p, Instant::now());
        if idle {
            if !self.laser.tail.is_empty()
                && unsafe {
                    SetTimer(
                        Some(self.ink),
                        LASER_TIMER,
                        FRAME_TIME.as_millis() as u32,
                        None,
                    )
                } == 0
            {
                return Err(Error::from_thread());
            }
            self.paint_layer()?;
        }
        Ok(())
    }
    fn clear_flashes(&mut self) {
        self.flashes.clear();
        unsafe {
            let _ = KillTimer(Some(self.ink), FADE_TIMER);
        }
    }
    fn update_flashes(&mut self) -> Result<()> {
        let now = Instant::now();
        self.flashes.retain(|flash| flash.expires > now);
        if let Some(oldest) = self.flashes.first() {
            let ms = oldest.next_frame(now).as_millis().max(1) as u32;
            if unsafe { SetTimer(Some(self.ink), FADE_TIMER, ms, None) } == 0 {
                return Err(Error::from_thread());
            }
        } else {
            self.clear_flashes();
            if !self.normal && self.tool == Tool::Cursor {
                self.finished = true;
            }
        }
        self.paint_layer()
    }
    fn start_selection(&mut self, destination: Destination) -> Result<()> {
        if !self.normal {
            return Ok(());
        }
        self.cancel_drag()?;
        self.toolbar.hover = None;
        self.notice = None;
        self.selection = Some(capture::Selection {
            destination,
            drag: None,
        });
        show(self.bar, false);
        self.focus_ink();
        set_passthrough(self.ink, false)?;
        self.refresh_cursor()?;
        self.paint_layer()
    }
    fn end_selection(&mut self, region: Option<RECT>) -> Result<()> {
        let Some(selection) = self.selection.take() else {
            return Ok(());
        };
        self.cancel_drag()?;
        // Restore the original tool and repaint without the selection before compositing.
        self.select(self.tool)?;
        if let Some(area) = region {
            self.capture(Some(area), selection.destination)?;
        }
        Ok(())
    }
    fn selection_input(&mut self, msg: &MSG, p: Pt) -> Result<bool> {
        let Some(selection) = self.selection.as_mut() else {
            return Ok(false);
        };
        match msg.message {
            WM_LBUTTONDOWN => {
                selection.drag = Some((p, p));
                unsafe {
                    SetCapture(self.ink);
                }
            }
            WM_MOUSEMOVE => {
                if let Some((_, end)) = &mut selection.drag {
                    *end = p;
                    self.paint_layer()?;
                }
            }
            WM_LBUTTONUP => {
                if let Some((_, end)) = &mut selection.drag {
                    *end = p;
                    let area = selection.bounds(self.monitor.size);
                    self.end_selection(area)?;
                }
            }
            WM_KEYDOWN => {
                if msg.wParam.0 as u16 == VK_ESCAPE.0 {
                    self.end_selection(None)?;
                }
            }
            WM_RBUTTONDOWN => self.end_selection(None)?,
            CAPTURE_LOST if selection.drag.is_some() && unsafe { GetCapture() } != self.ink => {
                self.end_selection(None)?
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    fn notify(&mut self, message: String) -> Result<()> {
        if unsafe { SetTimer(Some(self.ink), NOTICE_TIMER, 1600, None) } != 0 {
            self.notice = Some(message);
        }
        self.paint_layer()
    }
    fn turn_page(&mut self, turn: PageTurn) -> Result<()> {
        if !self.normal
            || self.hidden
            || self.holding_space
            || self.help_open
            || self.zoom.is_some()
            || self.editor.is_some()
            || self.selection.is_some()
            || self.bar_drag.is_some()
            || self.pages.current.dragging()
            || self.confirming()
            || !self.pages.can_turn(turn)
        {
            return Ok(());
        }
        self.close_popup()?;
        self.cancel_drag()?;
        self.clear_flashes();
        self.pages.turn(turn);
        let (index, total) = self.pages.position();
        self.paint_bar()?;
        self.notify(format!("필기 페이지  {index}/{total}"))
    }
    fn save_picture(&mut self, picture: &Picture) -> Result<Option<std::path::PathBuf>> {
        let Some(path) = self.storage.save_png(self.ink, picture)? else {
            return Ok(None);
        };
        if let Err(e) = self.storage.remember(path.clone(), true) {
            alert(&format!(
                "PNG는 저장했지만 위치를 기억하지 못했습니다.\n{e}"
            ));
        }
        Ok(Some(path))
    }
    fn draw_capture(&self) -> Result<()> {
        self.layer
            .draw(false, |g| self.draw_content(g, Instant::now(), false))
    }
    fn save_zoom(&mut self) -> Result<bool> {
        self.draw_capture()?;
        let picture = Picture::from_opaque_layer(&self.layer.bitmap);
        Ok(self.save_picture(&picture)?.is_some())
    }
    fn capture(&mut self, region: Option<RECT>, destination: Destination) -> Result<()> {
        self.toolbar.hover = None;
        self.draw_capture()?;
        show(self.bar, false);
        let picture = if self.zoom.is_some() {
            Ok(Picture::from_opaque_layer(&self.layer.bitmap))
        } else {
            show(self.ink, false);
            let result = Picture::grab(self.monitor.origin, &self.layer.bitmap);
            show(self.ink, true);
            result
        };
        let mut show_saved_menu = false;
        let outcome = (|| {
            let picture = picture?;
            let picture = if let Some(area) = region {
                picture.crop(area)
            } else {
                picture
            };
            if destination == Destination::Zoom {
                self.enter_zoom(picture.zoom(&self.layer)?);
                self.paint_layer()?;
            } else if destination == Destination::Clipboard {
                picture.copy_to_clipboard(self.ink)?;
                self.notify("클립보드에 복사했습니다".into())?;
            } else if let Some(path) = self.save_picture(&picture)? {
                if self.storage.quick_save {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    self.notify(format!("저장 완료  ·  {name}"))?;
                } else {
                    show_saved_menu = true;
                }
            }
            Ok::<(), Error>(())
        })();
        if let Err(e) = outcome {
            let message = if destination == Destination::Clipboard {
                "클립보드에 복사할 수 없습니다. 잠시 후 다시 시도하세요."
            } else if destination == Destination::Zoom {
                self.leave_zoom();
                "선택 영역을 확대하지 못했습니다."
            } else {
                "화면 캡처를 완료하지 못했습니다."
            };
            alert(&format!("{message}\n{e}"));
        }
        self.paint_layer()?;
        show(self.bar, self.normal);
        if self.tool == Tool::Cursor {
            self.return_to_desktop()?;
        } else {
            activate(self.ink)
        }
        self.paint_bar()?;
        if show_saved_menu && self.normal {
            self.open_popup(Page::Saved)?;
        }
        Ok(())
    }
    fn action(&mut self, btn: Button, point: Pt) -> Result<()> {
        use Button::*;
        if let Turn(turn) = btn {
            return self.turn_page(turn);
        }
        if btn == ToolBtn(Tool::Cursor) {
            return self.select(Tool::Cursor);
        }
        if btn == LeaveZoom {
            self.close_popup()?;
            return self.request(Transition::FinishZoom);
        }
        self.commit_text()?;
        if let Menu(page) = btn {
            if self.popup.as_ref().is_some_and(|p| p.page == page) {
                return self.close_popup();
            }
            return self.open_popup(page);
        }
        if btn == QuickSave {
            if let Err(err) = self.storage.toggle_quick_save() {
                alert(&format!("바로 저장 설정을 변경하지 못했습니다.\n{err}"));
            }
            if let Some(panel) = &self.popup {
                panel.paint(&self.view())?;
            }
            return Ok(());
        }
        self.close_popup()?;
        match btn {
            Close => return Ok(()),
            Help => return self.toggle_help(),
            Spotlight | LeaveSpot | SpotShape | SpotSize(_) => {
                if self.tool == Tool::Cursor {
                    self.select(self.resume)?;
                }
                if btn == Spotlight || btn == LeaveSpot || self.spotlight.is_none() {
                    self.toggle_spotlight()?;
                }
                if let Some(spot) = &mut self.spotlight {
                    if btn == SpotShape {
                        spot.rectangular = !spot.rectangular
                    }
                    if let SpotSize(step) = btn {
                        spot.radius = (spot.radius + 16. * step as f32).clamp(32., 480.);
                    }
                }
                self.paint_layer()?;
                if matches!(btn, SpotShape | SpotSize(_)) {
                    self.open_popup(Page::Light)?;
                }
                return Ok(());
            }
            Magnify if self.zoom.is_some() => return self.open_popup(Page::Zoom),
            ZoomBy(step) => {
                if let Some(z) = &mut self.zoom {
                    let size = self.monitor.size;
                    z.view.wheel(
                        step as f32,
                        Pt::new(size.cx as f32 / 2., size.cy as f32 / 2.),
                    );
                    self.paint_layer()?;
                    self.open_popup(Page::Zoom)?;
                }
                return Ok(());
            }
            _ => (),
        }
        self.cancel_drag()?;
        match btn {
            Menu(_) | Turn(_) | Close | Help | QuickSave | Spotlight | LeaveSpot | SpotShape
            | SpotSize(_) | ZoomBy(_) | LeaveZoom | SaveAndLeave | Discard | Cancel => {
                unreachable!()
            }
            ToolBtn(tool) | Fixed(tool) => {
                if tool != Tool::Cursor {
                    self.fixed = matches!(btn, Fixed(_));
                    self.resume = tool;
                }
                return self.select(tool);
            }
            Resume => return self.select(self.resume),
            ResetNumber => {
                self.pages.current.reset_numbering();
                return self.select(Tool::Number);
            }
            Snap => self.snap = !self.snap,
            Position(side) => {
                self.toolbar.set_layout(
                    self.monitor.work,
                    self.monitor.scale,
                    side,
                    self.tool == Tool::Cursor,
                )?;
            }
            Hide => return self.toggle_visibility(),
            // The More menu already shows the scope before these two actions.
            End => return self.apply_transition(Transition::Stop),
            Folder | Reveal => {
                if let Err(err) = self.storage.open(btn == Reveal) {
                    alert(&format!("폴더를 열지 못했습니다.\n{err}"))
                }
            }
            PickFolder => {
                if let Err(err) = self.storage.pick_folder(self.ink) {
                    alert(&format!("저장 위치를 변경하지 못했습니다.\n{err}"))
                }
                return self.open_popup(Page::Camera);
            }
            Magnify => {
                if self.tool == Tool::Cursor {
                    self.select(self.resume)?;
                }
                return self.start_selection(Destination::Zoom);
            }
            SaveArea => return self.start_selection(Destination::Png),
            CopyArea => return self.start_selection(Destination::Clipboard),
            Collapse => {
                self.toolbar.toggle(self.monitor.work)?;
                return self.paint_bar();
            }
            Grip => {
                // The toolbar is non-activating. Its thread needs the foreground
                // to keep receiving mouse input outside the window in cursor mode.
                self.focus_ink();
                self.bar_drag = Some(BarDrag {
                    offset: self.toolbar.grip_offset(point),
                    moving: !self.toolbar.collapsed(),
                });
                self.toolbar.hover = None;
                unsafe {
                    SetCapture(self.bar);
                }
                return self.paint_bar();
            }
            Color(i) => {
                self.color = i;
                if matches!(self.tool, Tool::Cursor | Tool::Eraser | Tool::Move) {
                    return self.select(Tool::Pen);
                }
            }
            Size => self.heavy = !self.heavy,
            Undo => self.pages.current.undo(),
            Redo => self.pages.current.redo(),
            Clear => {
                self.pages.current.clear();
                self.clear_flashes();
            }
            Capture | Copy => {
                self.notice = None;
                return self.capture(
                    None,
                    if btn == Capture {
                        Destination::Png
                    } else {
                        Destination::Clipboard
                    },
                );
            }
            Quit => return self.apply_transition(Transition::Quit),
        }
        self.paint_layer()?;
        self.paint_bar()
    }
    fn start_space(&mut self) -> Result<()> {
        if !self.normal
            || self.tool == Tool::Cursor
            || self.hidden
            || self.holding_space
            || self.pages.current.dragging()
            || self.bar_drag.is_some()
            || self.editor.is_some()
            || self.selection.is_some()
        {
            return Ok(());
        }
        self.cancel_drag()?;
        // The app below can take foreground focus before Space is released.
        // Check only this key and only while the temporary cursor is active.
        if unsafe { SetTimer(Some(self.ink), SPACE_TIMER, 25, None) } == 0 {
            return Ok(());
        }
        self.holding_space = true;
        if self.tool == Tool::Move {
            self.paint_layer()?;
        }
        self.toolbar.hover = None;
        set_passthrough(self.ink, true)?;
        self.refresh_cursor()?;
        show(self.bar, false);
        self.return_to_desktop()
    }
    fn stop_space(&mut self) {
        if std::mem::take(&mut self.holding_space) {
            unsafe {
                let _ = KillTimer(Some(self.ink), SPACE_TIMER);
            }
        }
    }
    fn release_space(&mut self) -> Result<()> {
        if self.holding_space {
            self.select(self.tool)?;
        }
        Ok(())
    }
    fn key(&mut self, key: u16) -> Result<()> {
        use Button::*;
        if key == VK_SPACE.0 && !key_down(VK_CONTROL) {
            return self.start_space();
        }
        if key == VK_ESCAPE.0 {
            if self.pages.current.dragging() || self.bar_drag.is_some() {
                self.cancel_drag()?;
                self.paint_layer()?;
            } else if self.zoom.is_some() {
                self.request(Transition::FinishZoom)?;
            } else if self.normal {
                self.select(Tool::Cursor)?;
            } else {
                self.request_stop(false)?;
            }
            return Ok(());
        }
        if self.pages.current.dragging() || self.bar_drag.is_some() {
            return Ok(());
        }
        if key == VK_DELETE.0 {
            return self.action(Clear, Pt::default());
        }
        if key_down(VK_CONTROL)
            && !key_down(VK_MENU)
            && !key_down(VK_SHIFT)
            && self.tool != Tool::Cursor
        {
            match VIRTUAL_KEY(key) {
                VK_PRIOR => return self.turn_page(PageTurn::Previous),
                VK_NEXT => return self.turn_page(PageTurn::Next),
                _ => {}
            }
        }
        if key > 127 {
            return Ok(());
        }
        let btn = if key_down(VK_CONTROL) {
            match key as u8 {
                b'Z' if key_down(VK_SHIFT) => Redo,
                b'Z' => Undo,
                b'Y' => Redo,
                _ => return Ok(()),
            }
        } else {
            match key as u8 {
                b'\t' if self.normal => Collapse,
                b'V' => ToolBtn(Tool::Cursor),
                b'S' if self.normal => Spotlight,
                b'Q' => ToolBtn(Tool::Quick),
                b'L' => ToolBtn(Tool::Laser),
                b'P' => ToolBtn(Tool::Pen),
                b'Z' if self.normal && self.zoom.is_none() => {
                    return self.start_selection(Destination::Zoom);
                }
                b'H' => ToolBtn(Tool::Marker),
                b'A' => ToolBtn(Tool::Arrow),
                b'D' => ToolBtn(Tool::Line),
                b'R' if key_down(VK_SHIFT) => Fixed(Tool::Rect),
                b'O' if key_down(VK_SHIFT) => Fixed(Tool::Ellipse),
                b'R' => ToolBtn(Tool::Rect),
                b'O' => ToolBtn(Tool::Ellipse),
                b'E' => ToolBtn(Tool::Eraser),
                b'M' => ToolBtn(Tool::Move),
                b'N' if key_down(VK_SHIFT) => ResetNumber,
                b'N' => ToolBtn(Tool::Number),
                b'T' => ToolBtn(Tool::Text),
                b'1'..=b'5' => Color(key as usize - b'1' as usize),
                b'B' => Size,
                _ => return Ok(()),
            }
        };
        self.action(btn, Pt::default())
    }
    fn zoom_wheel(&mut self, msg: &MSG) -> Result<()> {
        if let Some(zoom) = &mut self.zoom {
            let origin = self.monitor.origin;
            let anchor = position(msg.lParam) - Pt::new(origin.x as f32, origin.y as f32);
            let steps = (msg.wParam.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32;
            zoom.view.wheel(steps, anchor);
            self.paint_layer()?;
        }
        Ok(())
    }
    fn end_bar_drag(&mut self, drop_at: Option<POINT>) -> Result<()> {
        let Some(drag) = self.bar_drag.take() else {
            return Ok(());
        };
        unsafe {
            if GetCapture() == self.bar {
                let _ = ReleaseCapture();
            }
        }
        if let Some(point) = drop_at {
            if drag.moving || self.toolbar.past_drag_threshold(point, drag.offset) {
                let target = Monitor::at_point(point)?;
                if self.monitor != target {
                    if self.zoom.is_some() {
                        self.paint_bar()?;
                        return self.request(Transition::DropBar(target, point, drag.offset));
                    }
                    self.switch_monitor(target)?;
                    self.paint_layer()?;
                }
                self.toolbar.place(point, drag.offset, target.work);
            } else {
                self.toolbar.toggle(self.monitor.work)?;
            }
        }
        self.paint_bar()?;
        if self.tool == Tool::Cursor {
            self.return_to_desktop()?;
        }
        Ok(())
    }
    fn toggle_help(&mut self) -> Result<()> {
        if !self.normal
            || self.pages.current.dragging()
            || self.bar_drag.is_some()
            || self.selection.is_some()
            || self.editor.is_some()
        {
            return Ok(());
        }
        self.close_popup()?;
        self.help_open = !self.help_open;
        if self.tool == Tool::Cursor {
            set_passthrough(self.ink, !self.help_open)?;
            if self.help_open {
                self.focus_ink();
            } else {
                self.return_to_desktop()?;
            }
        }
        self.toolbar.hover = None;
        show(self.bar, !self.help_open);
        self.paint_layer()?;
        self.paint_bar()
    }
    fn bar_motion(&mut self, point: Pt, screen: POINT) -> Result<()> {
        if let Some(drag) = &mut self.bar_drag {
            if !drag.moving && !self.toolbar.past_drag_threshold(screen, drag.offset) {
                return Ok(());
            }
            drag.moving = true;
            // Preview freely across monitors. Commit the destination only on release.
            let origin = self.toolbar.dragged_origin(screen, drag.offset);
            unsafe {
                SetWindowPos(
                    self.bar,
                    None,
                    origin.x,
                    origin.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
            }
        } else if !self.toolbar.collapsed() {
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
        if self.confirming() && kind != WM_TIMER {
            return self.prompt_input(msg);
        }
        if kind == CLOSE_REQUEST {
            return self.close_popup().map(|_| true);
        }
        if self.hidden && kind != WM_TIMER {
            return Ok(false);
        }
        if self.holding_space {
            match kind {
                WM_TIMER if msg.wParam.0 == SPACE_TIMER => {
                    if unsafe { GetAsyncKeyState(VK_SPACE.0 as i32) } >= 0 {
                        self.release_space()?;
                    }
                    return Ok(true);
                }
                WM_KEYUP if key == VK_SPACE.0 => {
                    self.release_space()?;
                    return Ok(true);
                }
                WM_KEYDOWN | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN => {
                    return Ok(true);
                }
                _ => {}
            }
        }
        if let Some(edit) = self.editor.as_ref().filter(|edit| edit.hwnd == hwnd) {
            if (kind == WM_KEYDOWN && key == VK_ESCAPE.0)
                || (kind == WM_SYSKEYDOWN && key == VK_F4.0)
            {
                self.editor = None;
                activate(self.ink);
                self.paint_layer()?;
                return Ok(true);
            }
            if kind == WM_KEYDOWN && key == VK_RETURN.0 && !key_down(VK_SHIFT) {
                if msg.lParam.0 & (1 << 30) == 0 && !edit.composition(true) {
                    self.commit_text()?;
                }
                return Ok(true);
            }
            return Ok(false);
        }
        if self.help_open && (hwnd == self.ink || hwnd == self.bar) {
            if (kind == WM_KEYDOWN
                && (key == VK_F1.0 || key == VK_ESCAPE.0)
                && msg.lParam.0 & (1 << 30) == 0)
                || (kind == WM_LBUTTONDOWN
                    && crate::help::close_hit(
                        position(msg.lParam),
                        self.monitor.size,
                        self.monitor.scale,
                    ))
            {
                self.toggle_help()?;
                return Ok(true);
            }
            if (WM_MOUSEFIRST..=WM_MOUSELAST).contains(&kind)
                || matches!(kind, WM_KEYDOWN | WM_KEYUP | WM_CHAR)
            {
                return Ok(true);
            }
        }
        // Resolve the chord before a modifier can dismiss a menu or the focus
        // returns to the app underneath. Never take Ctrl+C from a text editor.
        let camera = self.popup.as_ref().is_some_and(|p| p.page == Page::Camera);
        let ours = hwnd == self.ink
            || hwnd == self.bar
            || self.popup.as_ref().is_some_and(|p| p.hwnd == hwnd);
        if kind == WM_KEYDOWN
            && ours
            && !self.help_open
            && self.editor.is_none()
            && self.selection.is_none()
            && self.bar_drag.is_none()
            && !self.pages.current.dragging()
        {
            if self.popup.is_some() && matches!(VIRTUAL_KEY(key), VK_CONTROL | VK_SHIFT) {
                return Ok(true);
            }
            if (camera || self.tool != Tool::Cursor)
                && key_down(VK_CONTROL)
                && !key_down(VK_MENU)
                && let Some(command) = capture_shortcut(key, key_down(VK_SHIFT))
            {
                if msg.lParam.0 & (1 << 30) == 0 {
                    self.action(command, Pt::default())?;
                }
                return Ok(true);
            }
        }
        if let Some(panel) = &mut self.popup {
            if hwnd == panel.hwnd {
                let hit = panel.hit(position(msg.lParam));
                match kind {
                    WM_LBUTTONDOWN => {
                        if let Some(b) = hit {
                            self.action(b, Pt::default())?;
                        }
                    }
                    WM_MOUSEMOVE if panel.hover != hit => {
                        panel.hover = hit;
                        self.popup.as_ref().unwrap().paint(&self.view())?;
                    }
                    _ => return Ok(false),
                }
                return Ok(true);
            }
            if hwnd == self.ink {
                match kind {
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                        self.close_popup()?;
                        return Ok(true);
                    }
                    WM_KEYDOWN => {
                        if msg.lParam.0 & (1 << 30) != 0 {
                            return Ok(true);
                        }
                        if key == VK_ESCAPE.0 {
                            self.close_popup()?;
                            return Ok(true);
                        }
                        if self.tool == Tool::Cursor {
                            return Ok(true);
                        }
                        self.close_popup()?;
                    }
                    WM_MOUSEMOVE | WM_MOUSEWHEEL => return Ok(true),
                    _ => (),
                }
            }
        }
        if hwnd == self.ink && kind == WM_KEYDOWN && key == VK_F1.0 {
            if msg.lParam.0 & (1 << 30) == 0 {
                self.toggle_help()?;
            }
            return Ok(true);
        }
        let p = position(msg.lParam);
        if hwnd == self.bar {
            match kind {
                WM_RBUTTONDOWN | WM_LBUTTONDOWN => {
                    if let Some(mut b) = self.toolbar.hit(p) {
                        if b == Button::Menu(Page::Words) && key_down(VK_SHIFT) {
                            b = Button::ToolBtn(Tool::Number);
                        }
                        if b == Button::Menu(Page::Highlight) && kind == WM_RBUTTONDOWN {
                            b = Button::ToolBtn(Tool::Laser);
                        }
                        self.action(b, p)?;
                    }
                }
                WM_MOUSEMOVE => self.bar_motion(p, msg.pt)?,
                WM_LBUTTONUP => self.end_bar_drag(Some(msg.pt))?,
                WM_MOUSELEAVE if self.toolbar.hover.take().is_some() => {
                    self.paint_bar()?;
                }
                CAPTURE_LOST => {
                    if unsafe { GetCapture() } != self.bar {
                        self.end_bar_drag(None)?;
                    }
                }
                _ => return Ok(false),
            }
        } else if hwnd == self.ink {
            if self.spotlight.is_some() && self.spotlight_input(msg, p)? {
                return Ok(true);
            }
            if self.selection.is_some() && self.selection_input(msg, p)? {
                return Ok(true);
            }
            // Never pass clicks through an opaque frozen screen to the live app behind it.
            if self.zoom.is_some() && kind == WM_KEYDOWN && key == VK_SPACE.0 {
                return Ok(true);
            }
            if kind == WM_MOUSEWHEEL && self.zoom.is_some() {
                if !self.pages.current.dragging()
                    && self.selection.is_none()
                    && self.editor.is_none()
                {
                    self.zoom_wheel(msg)?;
                }
                return Ok(true);
            }
            match kind {
                WM_LBUTTONDOWN => self.begin(p)?,
                WM_MOUSEMOVE if self.pages.current.dragging() => {
                    self.pages.current.update(self.ink_point(p));
                    self.paint_layer()?;
                }
                WM_LBUTTONUP => self.release(p)?,
                WM_MOUSEMOVE if self.tool == Tool::Laser => self.point_laser(p)?,
                WM_MOUSELEAVE if self.tool == Tool::Laser => {
                    self.stop_laser();
                    self.paint_layer()?;
                }
                WM_TIMER if msg.wParam.0 == LASER_TIMER && self.laser.head.is_some() => {
                    self.laser.expire(Instant::now());
                    if self.laser.tail.is_empty() {
                        unsafe {
                            let _ = KillTimer(Some(self.ink), LASER_TIMER);
                        }
                    }
                    self.paint_layer()?;
                }
                WM_KEYDOWN | WM_KEYUP if key == VK_SHIFT.0 && self.pages.current.dragging() => {
                    self.pages
                        .current
                        .constrain(self.constrained(kind == WM_KEYDOWN));
                    self.paint_layer()?;
                }
                WM_KEYDOWN if self.tool != Tool::Cursor || self.bar_drag.is_some() => {
                    if msg.lParam.0 & (1 << 30) == 0 {
                        self.key(key)?;
                    }
                }
                WM_TIMER if msg.wParam.0 == FADE_TIMER => self.update_flashes()?,
                WM_TIMER if msg.wParam.0 == RESTACK => self.restack()?,
                WM_TIMER if msg.wParam.0 == NOTICE_TIMER => {
                    unsafe {
                        let _ = KillTimer(Some(self.ink), NOTICE_TIMER);
                    }
                    self.notice = None;
                    self.paint_layer()?;
                }
                CAPTURE_LOST
                    if self.pages.current.dragging() && unsafe { GetCapture() } != hwnd =>
                {
                    self.pages.current.cancel();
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
        self.popup = None;
        self.stop_space();
        self.editor = None;
        let _ = self.cancel_drag();
        self.clear_flashes();
        unsafe {
            let _ = KillTimer(Some(self.ink), NOTICE_TIMER);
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    #[test]
    fn held_space_restores_tool_and_cannot_reopen_hidden_ink() -> Result<()> {
        let ink = window(w!("YeogiPen.TestSpaceInk"), None)?;
        let bar = window(w!("YeogiPen.TestSpaceBar"), Some(ink))?;
        let display = monitor(-900, 0, 900, 600, 1.25);
        let mut s = Session::new(ink, bar, Tool::Marker, display)?;
        s.color = 2;
        s.heavy = true;
        let p = Pt::new(120., 130.);
        s.pages.current.begin(Tool::Pen, p, 0, 4., 1.);
        s.start_space()?;
        assert!(s.pages.current.dragging() && !s.holding_space);
        s.pages.current.finish(p);
        s.start_space()?;
        s.start_space()?;
        assert!(s.holding_space);
        s.release_space()?;
        assert!(!s.holding_space && s.on_monitor(display));
        assert_eq!((s.tool, s.color, s.heavy), (Tool::Marker, 2, true));
        s.pages.current.undo();
        assert!(s.pages.current.items.is_empty());
        s.start_space()?;
        s.toggle_visibility()?;
        s.release_space()?;
        assert!(s.hidden && !s.holding_space);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn numbered_clicks_render_and_resume_per_monitor() -> Result<()> {
        let ink = window(w!("YeogiPen.TestNumberInk"), None)?;
        let bar = window(w!("YeogiPen.TestNumberBar"), Some(ink))?;
        let left = monitor(-900, -50, 900, 600, 1.5);
        let right = monitor(0, 0, 1024, 768, 1.);
        let mut s = Session::new(ink, bar, Tool::Number, left)?;
        let p = Pt::new(100., 100.);
        s.begin(p)?;
        assert_eq!(s.pages.current.next_number(), 2);
        assert_eq!(s.pages.current.items[0].size, 51.);
        assert!(
            s.layer
                .bitmap
                .pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[3] == 255)
        );
        s.switch_monitor(right)?;
        assert_eq!(s.pages.current.next_number(), 1);
        s.begin(p)?;
        s.begin(Pt::new(200., 200.))?;
        s.switch_monitor(left)?;
        assert_eq!(s.pages.current.next_number(), 2);
        s.pages.current.reset_numbering();
        s.switch_monitor(right)?;
        assert_eq!(s.pages.current.next_number(), 3);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    fn monitor(x: i32, y: i32, width: i32, height: i32, scale: f32) -> Monitor {
        Monitor {
            origin: POINT { x, y },
            size: SIZE {
                cx: width,
                cy: height,
            },
            work: RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height - 40,
            },
            scale,
        }
    }

    #[test]
    fn pause_and_clickable_help_preserve_the_last_shape_and_ink() -> Result<()> {
        let ink = window(w!("YeogiPen.TestPauseInk"), None)?;
        let bar = window(w!("YeogiPen.TestPauseBar"), Some(ink))?;
        let display = monitor(-2100, 0, 1200, 800, 1.);
        let mut s = Session::new(ink, bar, Tool::Pen, display)?;
        let p = Pt::new(100., 100.);
        s.action(Button::Fixed(Tool::Ellipse), p)?;
        s.begin(p)?;
        s.release(Pt::new(180., 130.))?;
        let crate::board::Shape::Ellipse(a, b) = s.pages.current.items[0].shape else {
            panic!()
        };
        assert_eq!((b.X - a.X).abs(), (b.Y - a.Y).abs());
        s.key(VK_ESCAPE.0)?;
        assert!(s.tool == Tool::Cursor && !s.finished && s.pages.current.can_undo());
        s.action(Button::Help, p)?;
        assert!(s.help_open);
        s.process(&MSG {
            hwnd: ink,
            message: WM_LBUTTONDOWN,
            lParam: LPARAM((136 << 16) | 953),
            ..Default::default()
        })?;
        assert!(!s.help_open && s.tool == Tool::Cursor);
        s.toggle_pause()?;
        assert!(s.fixed && s.tool == Tool::Ellipse);
        s.action(Button::ToolBtn(Tool::Ellipse), p)?;
        assert!(!s.fixed);
        s.key(b'Q' as u16)?;
        assert_eq!(s.tool, Tool::Quick);
        s.key(b'4' as u16)?;
        assert_eq!(COLORS[s.color], 0);
        s.key(b'5' as u16)?;
        assert_eq!(COLORS[s.color], 0xffffff);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn capture_shortcuts_match_the_four_camera_buttons() {
        for (key, shift, button) in [
            (VK_S, false, Button::Capture),
            (VK_C, false, Button::Copy),
            (VK_S, true, Button::SaveArea),
            (VK_C, true, Button::CopyArea),
        ] {
            assert_eq!(capture_shortcut(key.0, shift), Some(button));
        }
        assert_eq!(capture_shortcut(VK_Z.0, false), None);
    }

    #[test]
    fn region_shortcuts_work_directly_or_with_the_camera_open() -> Result<()> {
        let ink = window(w!("YeogiPen.TestCaptureShortcutInk"), None)?;
        let bar = window(w!("YeogiPen.TestCaptureShortcutBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Pen, monitor(-1600, 0, 1000, 720, 1.))?;
        let mut original = [0; 256];
        unsafe { GetKeyboardState(&mut original)? };
        // Only change the test thread's input state. Never inject desktop keystrokes.
        let test = (|| -> Result<()> {
            for tool in [Tool::Pen, Tool::Cursor] {
                s.select(tool)?;
                for (key, destination) in [(VK_S, Destination::Png), (VK_C, Destination::Clipboard)]
                {
                    for target in 0..4 {
                        let open = target != 0;
                        if open {
                            s.open_popup(Page::Camera)?;
                        }
                        let hwnd = match target {
                            2 => bar,
                            3 => s.popup.as_ref().unwrap().hwnd,
                            _ => ink,
                        };
                        let mut keys = [0; 256];
                        for k in [VK_CONTROL, VK_SHIFT, key] {
                            keys[k.0 as usize] = 0x80;
                            unsafe { SetKeyboardState(&keys)? };
                            let msg = MSG {
                                hwnd,
                                message: WM_KEYDOWN,
                                wParam: WPARAM(k.0 as usize),
                                ..Default::default()
                            };
                            let handled = s.process(&msg)?;
                            if !open && tool == Tool::Cursor {
                                assert!(!handled && s.selection.is_none());
                                continue;
                            }
                            assert!(handled);
                            if k != key {
                                assert_eq!(s.popup.is_some(), open, "modifier changed the menu");
                            }
                        }
                        if !open && tool == Tool::Cursor {
                            continue;
                        }
                        assert!(s.popup.is_none());
                        assert_eq!(
                            s.pointer_tool(),
                            if key == VK_S {
                                Button::Capture
                            } else {
                                Button::CopyArea
                            }
                        );
                        assert!(
                            s.selection
                                .as_ref()
                                .is_some_and(|sel| sel.destination == destination)
                        );
                        s.end_selection(None)?;
                        assert_eq!(s.tool, tool);
                        assert_eq!(s.pointer_tool(), Button::ToolBtn(tool));
                    }
                }
            }
            Ok(())
        })();
        unsafe { SetKeyboardState(&original)? };
        drop(s);
        unsafe { DestroyWindow(ink)? };
        test
    }

    #[test]
    fn quick_save_uses_the_selected_folder_for_screen_and_region() -> Result<()> {
        use std::fs;
        let root = std::env::temp_dir().join(format!("yeogipen-save-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let config = root.join("capture.txt");
        let folder = root.join("강의 화면");
        // Old settings, before the checkbox was added. Use a frozen test image only.
        fs::write(&config, format!("{}\n", folder.display())).unwrap();
        let ink = window(w!("YeogiPen.TestSaveInk"), None)?;
        let bar = window(w!("YeogiPen.TestSaveBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Pen, monitor(-1600, 0, 900, 600, 1.))?;
        s.storage = capture::Storage::read(Some(config.clone()));
        assert!(!s.storage.quick_save);
        s.enter_zoom(Zoom::new(&s.layer, SIZE { cx: 3, cy: 2 }, &[42; 18])?);
        s.open_popup(Page::Camera)?;
        let popup = s.popup.as_ref().unwrap().hwnd;
        assert!(s.process(&MSG {
            hwnd: popup,
            message: WM_LBUTTONDOWN,
            lParam: LPARAM(31 | (292 << 16)),
            ..Default::default()
        })?);
        assert_eq!(s.popup.as_ref().unwrap().hwnd, popup);
        assert!(s.storage.quick_save && !folder.exists());
        s.storage = capture::Storage::read(Some(config.clone()));
        assert!(s.storage.quick_save && s.storage.recent.is_none());
        s.action(Button::Capture, Pt::default())?;
        let full = s.storage.recent.clone().unwrap();
        assert!(s.popup.is_none() && s.notice.is_some());
        s.action(Button::SaveArea, Pt::default())?;
        assert!(s.notice.is_none());
        s.end_selection(Some(RECT {
            left: 11,
            top: 20,
            right: 61,
            bottom: 50,
        }))?;
        let area = s.storage.recent.clone().unwrap();
        assert_ne!(full, area);
        assert!(s.popup.is_none() && s.notice.is_some());
        for (path, dimensions) in [(&full, (900, 600)), (&area, (50, 30))] {
            assert_eq!(path.parent(), Some(folder.as_path()));
            assert!(
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("여기펜_")
            );
            let image = png::Decoder::new(std::io::Cursor::new(fs::read(path).unwrap()))
                .read_info()
                .unwrap();
            assert_eq!((image.info().width, image.info().height), dimensions);
        }
        s.open_popup(Page::Camera)?;
        s.action(Button::QuickSave, Pt::default())?;
        let restored = capture::Storage::read(Some(config.clone()));
        assert!(!restored.quick_save);
        assert_eq!(restored.recent.as_ref(), Some(&area));
        drop(s);
        unsafe { DestroyWindow(ink)? };
        for path in [full, area, config] {
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(folder).unwrap();
        fs::remove_dir(root).unwrap();
        Ok(())
    }
    #[test]
    fn camera_opens_without_saving_and_can_cancel_region_from_pause() -> Result<()> {
        let ink = window(w!("YeogiPen.TestCameraInk"), None)?;
        let bar = window(w!("YeogiPen.TestCameraBar"), Some(ink))?;
        let a = monitor(-1900, 0, 1200, 800, 1.);
        let b = monitor(-700, 0, 700, 900, 1.5);
        let mut s = Session::new(ink, bar, Tool::Marker, a)?;
        let p = Pt::default();
        s.action(Button::Position(Side::Right), p)?;
        s.switch_monitor(b)?;
        s.action(Button::Position(Side::Left), p)?;
        s.switch_monitor(a)?;
        assert_eq!(s.toolbar.side, Side::Right);
        s.toggle_pause()?;
        let recent = s.storage.recent.clone();
        s.action(Button::Menu(Page::Camera), p)?;
        assert!(s.popup.as_ref().is_some_and(|m| m.page == Page::Camera));
        assert!(s.selection.is_none() && s.storage.recent == recent);
        s.action(Button::CopyArea, p)?;
        assert!(s.popup.is_none() && s.selection.is_some());
        s.end_selection(None)?;
        assert_eq!(s.tool, Tool::Cursor);
        s.action(Button::Resume, p)?;
        assert_eq!(s.tool, Tool::Marker);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn spotlight_changes_shape_and_radius_without_changing_history() -> Result<()> {
        let ink = window(w!("YeogiPen.TestSpotInk"), None)?;
        let bar = window(w!("YeogiPen.TestSpotBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Pen, monitor(-900, 0, 900, 600, 1.25))?;
        s.spotlight = Some(Spotlight {
            center: Pt::new(0., 0.),
            radius: 80.,
            rectangular: false,
        });
        let center = Pt::new(300., 200.);
        let mut m = MSG {
            message: WM_MOUSEMOVE,
            ..Default::default()
        };
        s.spotlight_input(&m, center)?;
        let alpha =
            |s: &Session, x: usize, y: usize| s.layer.bitmap.pixels()[(y * 900 + x) * 4 + 3];
        assert!(alpha(&s, 300, 200) < 3 && alpha(&s, 20, 20) > 120);
        assert!(alpha(&s, 300, 280) < 3);
        m.message = WM_RBUTTONDOWN;
        s.spotlight_input(&m, center)?;
        assert!(alpha(&s, 300, 280) > 120);
        m.message = WM_MOUSEWHEEL;
        m.wParam = WPARAM(120 << 16);
        s.spotlight_input(&m, center)?;
        assert_eq!(s.spotlight.as_ref().unwrap().radius, 96.);
        s.toggle_spotlight()?;
        assert!(s.spotlight.is_none() && !s.pages.current.can_undo());
        assert!(alpha(&s, 20, 20) < 3);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn laser_fades_to_a_steady_point_without_recording_ink() {
        let mut trail = LaserTrail::default();
        let t = Instant::now();
        let p = Pt::new(25., 30.);
        trail.move_to(Pt::default(), t);
        trail.move_to(p, t);
        trail.move_to(p, t);
        assert_eq!(trail.tail.len(), 1);
        trail.expire(t + TRAIL_TIME);
        assert!(trail.tail.is_empty());
        assert_eq!(trail.head, Some(p));
        let mut board = Board::default();
        board.begin(Tool::Laser, p, COLORS[0], 4., 1.);
        assert!(!board.dragging() && !board.can_undo());
    }

    #[test]
    fn quick_marks_fade_independently_and_leave_the_tool_selected() -> Result<()> {
        let ink = window(w!("YeogiPen.TestQuickInk"), None)?;
        let bar = window(w!("YeogiPen.TestQuickBar"), Some(ink))?;
        let display = monitor(0, 0, 1280, 720, 1.);
        for normal in [false, true] {
            let mut s = Session::new(ink, bar, Tool::Quick, display)?;
            s.normal = normal;
            for x in [40., 90.] {
                let p = Pt::new(x, 50.);
                s.pages.current.begin(s.tool, p, COLORS[0], s.width(), 1.);
                s.release(p)?;
                assert_eq!(s.tool, Tool::Quick);
            }
            assert_eq!(s.flashes.len(), 2);
            let first_end = s.flashes[0].expires;
            s.flashes[1].expires = first_end + FADE_TIME;
            let start = first_end - FLASH_LIFETIME;
            let middle = first_end - FADE_TIME / 2;
            assert_eq!(s.flashes[0].next_frame(start), FLASH_LIFETIME - FADE_TIME);
            assert_eq!(s.flashes[0].next_frame(middle), FRAME_TIME);
            assert_eq!(s.flashes[0].opacity(start), 1.);
            assert_eq!(s.flashes[0].opacity(middle), 0.5);
            assert_eq!(s.flashes[1].opacity(middle), 1.);
            assert_eq!(s.flashes[0].opacity(first_end), 0.);
            s.flashes[0].expires = Instant::now();
            s.update_flashes()?;
            assert_eq!(s.flashes.len(), 1);
            s.flashes[0].expires = Instant::now();
            s.update_flashes()?;
            assert!(s.flashes.is_empty() && !s.finished && !s.pages.current.can_undo());
            assert_eq!(s.tool, Tool::Quick);
        }
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn frozen_zoom_fits_the_selection_and_keeps_the_wheel_anchor() -> Result<()> {
        let ink = window(w!("YeogiPen.TestZoomInk"), None)?;
        let bar = window(w!("YeogiPen.TestZoomBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Marker, monitor(-900, -50, 900, 600, 1.5))?;
        let p = Pt::new(180., 120.);
        s.pages.current.begin(Tool::Pen, p, 0, 4., 1.);
        s.pages.current.finish(p);
        let mut rgb = [255, 0, 0].repeat(30 * 10);
        s.enter_zoom(Zoom::new(&s.layer, SIZE { cx: 30, cy: 10 }, &rgb)?);
        rgb.fill(0);
        s.paint_layer()?;
        let pixels = s.layer.bitmap.pixels();
        let center = (300 * 900 + 450) * 4;
        assert_eq!(&pixels[center..center + 4], &[0, 0, 255, 255]);
        assert_ne!(&pixels[0..4], &[0, 0, 255, 255]);
        let mut m = MSG {
            hwnd: ink,
            message: WM_MOUSEWHEEL,
            wParam: WPARAM(120 << 16),
            lParam: LPARAM((250 << 16) | (-600_i16 as u16 as isize)),
            ..Default::default()
        };
        s.process(&m)?;
        let zoom = &s.zoom.as_ref().unwrap().view;
        assert!((zoom.origin.X + 60.).abs() < 0.01 && (zoom.factor - 1.2).abs() < 0.01);
        m.message = WM_KEYDOWN;
        m.wParam = WPARAM(VK_ESCAPE.0 as usize);
        s.process(&m)?;
        assert!(s.zoom.is_none() && !s.finished && s.pages.current.can_undo());
        assert_eq!(s.tool, Tool::Marker);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn reedit_korean_text_preserves_style_and_anchor_in_zoom() -> Result<()> {
        let ink = window(w!("YeogiPen.TestEditText"), None)?;
        let bar = window(w!("YeogiPen.TestEditTextBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Text, monitor(-900, 0, 900, 600, 1.))?;
        s.enter_zoom(Zoom::new(&s.layer, SIZE { cx: 3, cy: 2 }, &[0; 18])?);
        let p = Pt::new(100., 100.);
        s.pages.current.add_text(
            p,
            "5만 원 초과\n무료 배송",
            26.,
            COLORS[1],
            Pt::new(200., 80.),
        );
        s.zoom.as_mut().unwrap().view.wheel(1., Pt::default());
        let click = Pt::new(130., 130.);
        let press = |hwnd, key: VIRTUAL_KEY| MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            ..Default::default()
        };
        s.begin(click)?;
        let edit = s.editor.as_ref().unwrap();
        assert_eq!(edit.target, Some(0));
        assert_eq!(edit.content(&s.layer)?.0, "5만 원 초과\n무료 배송");
        assert_eq!(edit.origin, Pt::new(120., 120.));
        let hwnd = edit.hwnd;
        unsafe {
            SetWindowTextW(hwnd, w!("취소할 글"))?;
        }
        s.process(&press(hwnd, VK_ESCAPE))?;
        assert!(s.editor.is_none());
        s.begin(click)?;
        let hwnd = s.editor.as_ref().unwrap().hwnd;
        s.process(&press(hwnd, VK_RETURN))?;
        s.begin(click)?;
        let hwnd = s.editor.as_ref().unwrap().hwnd;
        unsafe {
            SetWindowTextW(hwnd, w!("5만 원 이상\r\n무료 배송"))?;
        }
        s.process(&press(hwnd, VK_RETURN))?;
        assert_eq!(s.pages.current.items.len(), 1);
        let el = &s.pages.current.items[0];
        assert_eq!((el.offset, el.color, el.size), (p, COLORS[1], 26.));
        assert!(matches!(&el.shape, Shape::Text{value,..} if &**value=="5만 원 이상\n무료 배송"));
        s.pages.current.undo();
        assert!(
            matches!(&s.pages.current.items[0].shape, Shape::Text{value,..} if &**value=="5만 원 초과\n무료 배송")
        );
        s.pages.current.undo();
        assert!(s.pages.current.items.is_empty());
        s.begin(click)?;
        assert!(s.editor.as_ref().unwrap().target.is_none());
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }
    #[test]
    fn handles_and_page_notices_are_absent_from_both_capture_layers() -> Result<()> {
        let ink = window(w!("YeogiPen.TestHandles"), None)?;
        let bar = window(w!("YeogiPen.TestHandlesBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Move, monitor(-900, 0, 900, 600, 1.))?;
        for zoom in [false, true] {
            if zoom {
                s.enter_zoom(Zoom::new(&s.layer, SIZE { cx: 3, cy: 2 }, &[0; 18])?);
                s.zoom.as_mut().unwrap().view.wheel(1., Pt::default());
            }
            s.pages
                .current
                .begin(Tool::Line, Pt::new(100., 100.), COLORS[0], 4., 1.);
            s.pages.current.finish(Pt::new(300., 100.));
            s.notice = Some("필기 페이지  1/2".into());
            s.paint_layer()?;
            let center = if zoom { 120 } else { 100 };
            let green = |x, y| s.layer.bitmap.pixels()[(900usize * y + x) * 4 + 1];
            assert!(green(center, center) > 200);
            s.draw_capture()?;
            assert!(green(center, center) < 120);
            assert_eq!(green(450, 40), 0);
            assert!(s.layer.bitmap.pixels()[(900 * center + center) * 4 + 2] > 180);
        }
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }
    #[test]
    fn independent_pages_round_trip_on_two_displays() -> Result<()> {
        let left = monitor(-900, 0, 900, 600, 1.);
        let right = monitor(0, 0, 1000, 700, 1.5);
        verify_pages(left, right)
    }

    #[test]
    #[ignore = "실제 배율이 다른 두 모니터가 필요합니다"]
    fn physical_monitor_pages() -> Result<()> {
        use windows::Win32::UI::HiDpi::*;
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let a = Monitor::at_point(POINT::default())?;
        let b = [(-1, 0), (a.size.cx, 0), (0, -1), (0, a.size.cy)]
            .into_iter()
            .filter_map(|(x, y)| Monitor::at_point(POINT { x, y }).ok())
            .find(|m| m.scale != a.scale)
            .expect("인접 모니터의 배율이 다릅니다");
        println!("{a:?} / {b:?}");
        verify_pages(a, b)
    }
    fn verify_pages(a: Monitor, b: Monitor) -> Result<()> {
        let ink = window(w!("YeogiPen.TestPages"), None)?;
        let bar = window(w!("YeogiPen.TestPagesBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Number, a)?;
        let p = Pt::new(200., 210.);
        s.action(Button::Collapse, p)?;
        for (display, count, color) in [(a, 1, 0), (b, 4, 1)] {
            s.select_on(Tool::Number, display)?;
            s.color = color;
            for page in 0..3 {
                if page > 0 {
                    s.action(Button::Turn(PageTurn::New), p)?;
                }
                for _ in 0..count + page {
                    s.begin(p)?;
                }
                s.pages.current.clear();
                s.pages.current.undo();
            }
        }
        for _ in 0..20 {
            for (display, count, color) in [(a, 1, 0), (b, 4, 1)] {
                s.switch_monitor(display)?;
                assert_eq!(s.pages.position(), (3, 3));
                s.turn_page(PageTurn::Previous)?;
                assert_eq!(s.pages.position(), (2, 3));
                assert!(s.pages.current.can_redo() && s.toolbar.collapsed());
                assert_eq!(s.pages.current.next_number(), count + 2);
                assert!(
                    s.pages
                        .current
                        .items
                        .iter()
                        .all(|item| item.color == COLORS[color])
                );
                s.turn_page(PageTurn::Next)?;
                assert_eq!(s.pages.current.next_number(), count + 3);
                assert_eq!(s.layer.bitmap.size, display.size);
                assert!(
                    s.layer.bitmap.pixels()[(210 * display.size.cx as usize + 200) * 4 + 3] > 200
                );
            }
        }
        s.turn_page(PageTurn::New)?;
        assert!(s.pages.current.items.is_empty() && s.has_work());
        assert!(s.layer.bitmap.pixels()[(210 * b.size.cx as usize + 200) * 4 + 3] <= 1);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn page_shortcuts_respect_focus_and_menu_bounds() -> Result<()> {
        let ink = window(w!("YeogiPen.TestPageKeys"), None)?;
        let bar = window(w!("YeogiPen.TestPageKeysBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Quick, monitor(-900, 0, 900, 600, 1.))?;
        s.normal = true;
        let p = Pt::new(70., 120.);
        s.open_popup(Page::Notebook)?;
        let panel = s.popup.as_ref().unwrap();
        assert_eq!(panel.hit(p), None);
        assert_eq!(panel.hit(Pt::new(70., 160.)), None);
        assert_eq!(
            panel.hit(Pt::new(70., 204.)),
            Some(Button::Turn(PageTurn::New))
        );
        s.action(Button::Turn(PageTurn::New), p)?;
        s.begin(p)?;
        s.release(p)?;
        assert!(!s.flashes.is_empty());
        let mut old = [0; 256];
        unsafe {
            GetKeyboardState(&mut old)?;
        }
        let mut keys = [0; 256];
        keys[VK_CONTROL.0 as usize] = 0x80;
        unsafe { SetKeyboardState(&keys)? };
        let key = |k: VIRTUAL_KEY| MSG {
            hwnd: ink,
            message: WM_KEYDOWN,
            wParam: WPARAM(k.0 as usize),
            ..Default::default()
        };
        s.process(&key(VK_PRIOR))?;
        assert!(s.flashes.is_empty() && s.tool == Tool::Quick);
        assert_eq!(s.pages.position(), (1, 2));
        s.toggle_pause()?;
        s.process(&key(VK_NEXT))?;
        assert_eq!(s.pages.position(), (1, 2));
        s.toggle_pause()?;
        s.process(&key(VK_NEXT))?;
        assert_eq!(s.pages.position(), (2, 2));
        s.enter_zoom(Zoom::new(&s.layer, SIZE { cx: 3, cy: 2 }, &[0; 18])?);
        s.process(&key(VK_PRIOR))?;
        assert_eq!(s.pages.position(), (2, 2));
        unsafe { SetKeyboardState(&old)? };
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn cancelled_stop_restores_paused_input_after_area_selection() -> Result<()> {
        let ink = window(w!("YeogiPen.TestStopSelection"), None)?;
        let bar = window(w!("YeogiPen.TestStopSelectionBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Pen, monitor(-900, 0, 900, 600, 1.))?;
        s.pages
            .current
            .add_text(Pt::new(60., 60.), "첫 풀이", 24., 0, Pt::new(110., 32.));
        s.toggle_pause()?;
        s.start_selection(Destination::Clipboard)?;
        s.request_stop(false)?;
        s.answer(Button::Cancel)?;
        assert_eq!(s.tool, Tool::Cursor);
        assert!(s.selection.is_none() && !s.finished && s.pages.current.has_work());
        let style = unsafe { GetWindowLongPtrW(ink, GWL_EXSTYLE) };
        assert_ne!(style & WS_EX_TRANSPARENT.0 as isize, 0);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn stop_checks_all_screens_history_and_the_live_editor() -> Result<()> {
        let ink = window(w!("YeogiPen.TestStop"), None)?;
        let bar = window(w!("YeogiPen.TestStopBar"), Some(ink))?;
        let a = monitor(-1800, 0, 900, 600, 1.);
        let b = monitor(-900, 0, 900, 600, 1.5);
        let mut s = Session::new(ink, bar, Tool::Quick, a)?;
        let p = Pt::new(120., 130.);
        s.begin(p)?;
        s.release(p)?;
        assert_eq!(s.warning(Transition::Stop), None);
        s.normal = true;
        s.tool = Tool::Text;
        s.begin(p)?;
        let editor = s.editor.as_ref().unwrap().hwnd;
        unsafe {
            SetWindowTextW(editor, w!("한글 입력"))?;
        }
        s.request_stop(true)?;
        assert_eq!(
            s.pending.as_ref().unwrap().panel.page,
            Page::Ask(Question::Quit)
        );
        s.process(&MSG {
            hwnd: editor,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_ESCAPE.0 as usize),
            ..Default::default()
        })?;
        assert!(s.editor.as_ref().unwrap().has_text() && !s.confirming());
        s.commit_text()?;
        s.pages.current.clear();
        assert!(s.has_work());
        s.pages.current.undo();
        s.pages.current.undo();
        assert!(s.pages.current.items.is_empty() && s.pages.current.can_redo());
        s.switch_monitor(b)?;
        s.toggle_visibility()?;
        s.request_stop(false)?;
        assert!(s.confirming() && !s.finished);
        s.answer(Button::Cancel)?;
        assert!(s.hidden && !s.finished && !s.confirming());
        s.switch_monitor(a)?;
        s.pages.current.redo();
        assert_eq!(s.pages.current.items.len(), 1);
        s.request_stop(false)?;
        s.answer(Button::Discard)?;
        assert!(s.finished);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn zoom_save_only_moves_after_a_successful_write() -> Result<()> {
        use std::fs;
        let ink = window(w!("YeogiPen.TestZoomSave"), None)?;
        let bar = window(w!("YeogiPen.TestZoomSaveBar"), Some(ink))?;
        let a = monitor(-1800, 0, 900, 600, 1.);
        let b = monitor(-900, 0, 900, 600, 1.5);
        let mut s = Session::new(ink, bar, Tool::Pen, a)?;
        let p = Pt::new(120., 130.);
        s.pages.current.add_text(p, "원본", 24., 0, p);
        s.enter_zoom(Zoom::new(&s.layer, SIZE { cx: 3, cy: 2 }, &[32; 18])?);
        assert_eq!(s.warning(Transition::FinishZoom), None);
        assert_eq!(s.warning(Transition::Stop), Some(Question::Stop));
        s.begin(p)?;
        s.release(p)?;
        s.toggle_pause()?;
        assert_eq!(
            s.pending.as_ref().unwrap().panel.page,
            Page::Ask(Question::Pause)
        );
        s.answer(Button::Cancel)?;
        let root = std::env::temp_dir().join(format!("yeogipen-zoom-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let config = root.join("capture.txt");
        s.storage = capture::Storage::read(Some(config.clone()));
        s.storage.folder = config.clone();
        fs::write(&config, "폴더가 아닌 파일").unwrap();
        s.storage.quick_save = true;
        assert!(s.save_zoom().is_err());
        assert!(s.zoom.is_some() && s.pages.current.can_undo() && s.on_monitor(a));
        s.storage.folder = root.clone();
        s.notice = Some("이 메시지는 저장에서 제외".into());
        s.select_on(Tool::Pen, b)?;
        assert!(s.confirming() && s.on_monitor(a));
        s.answer(Button::SaveAndLeave)?;
        assert!(!s.confirming() && s.zoom.is_none() && s.on_monitor(b));
        let file = s.storage.recent.as_ref().unwrap();
        let mut image = png::Decoder::new(std::io::Cursor::new(fs::read(file).unwrap()))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; image.output_buffer_size().unwrap()];
        image.next_frame(&mut pixels).unwrap();
        assert!(pixels[..900 * 90 * 3].iter().all(|&c| c == 32));
        assert!(pixels[(900 * 130 + 120) * 3] > 150);
        fs::remove_file(file).unwrap();
        fs::remove_file(config).unwrap();
        fs::remove_dir(root).unwrap();
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn zoom_ink_tracks_pixels_and_keeps_history_separate() -> Result<()> {
        let ink = window(w!("YeogiPen.TestZoomDraw"), None)?;
        let bar = window(w!("YeogiPen.TestZoomDrawBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Marker, monitor(0, 0, 900, 600, 1.))?;
        let a = Pt::new(200., 200.);
        s.pages.current.add_text(a, "원본", 26., COLORS[2], a);
        let make_view = |s: &Session| Zoom::new(&s.layer, SIZE { cx: 3, cy: 2 }, &[0; 18]);
        s.enter_zoom(make_view(&s)?);
        let space = MSG {
            hwnd: ink,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_SPACE.0 as usize),
            ..Default::default()
        };
        assert!(s.process(&space)? && s.zoom.is_some());
        s.tool = Tool::Pen;
        s.heavy = true;
        s.begin(a)?;
        s.release(a)?;
        assert!(s.pages.current.can_undo());
        s.zoom.as_mut().unwrap().view.wheel(1., Pt::default());
        s.paint_layer()?;
        let moved = Pt::new(240., 240.);
        let pixel = |x: usize| s.layer.bitmap.pixels()[(x * 900 + x) * 4 + 2];
        assert!(pixel(240) > 200 && pixel(200) == 0);
        s.tool = Tool::Move;
        s.begin(moved)?;
        s.release(moved + Pt::new(60., 0.))?;
        assert!((s.pages.current.items[0].offset.X - 50.).abs() < 0.01);
        s.pages.current.clear();
        s.pages.current.undo();
        s.pages.current.undo();
        s.pages.current.undo();
        assert!(s.pages.current.items.is_empty() && !s.pages.current.can_undo());
        s.pages.current.redo();
        s.tool = Tool::Pen;
        s.begin(a)?;
        s.key(VK_ESCAPE.0)?;
        assert!(s.zoom.is_some() && !s.pages.current.dragging());
        s.key(VK_ESCAPE.0)?;
        assert!(s.confirming() && s.zoom.is_some());
        s.answer(Button::Cancel)?;
        assert_eq!(s.zoom.as_ref().unwrap().view.factor, 1.2);
        s.action(Button::LeaveZoom, Pt::default())?;
        s.answer(Button::Discard)?;
        assert_eq!(s.tool, Tool::Marker);
        assert!(!s.heavy && s.zoom.is_none() && s.pages.current.items[0].color == COLORS[2]);
        s.enter_zoom(make_view(&s)?);
        assert!(s.pages.current.items.is_empty());
        s.switch_monitor(monitor(-900, 0, 900, 600, 1.5))?;
        assert!(s.zoom.is_none() && s.pages.current.items.is_empty());
        s.switch_monitor(monitor(0, 0, 900, 600, 1.))?;
        s.pages.current.undo();
        assert!(s.pages.current.items.is_empty() && s.pages.current.can_redo());
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn escape_cancels_region_and_preserves_history_and_tool() -> Result<()> {
        let ink = window(w!("YeogiPen.TestRegionInk"), None)?;
        let bar = window(w!("YeogiPen.TestRegionBar"), Some(ink))?;
        let display = monitor(-32000, -32000, 800, 600, 1.5);
        let mut s = Session::new(ink, bar, Tool::Marker, display)?;
        let p = Pt::new(40., 50.);
        s.pages.current.add_text(p, "예시", 24., COLORS[0], p);
        s.start_selection(Destination::Png)?;
        let msg = MSG {
            hwnd: ink,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_ESCAPE.0 as usize),
            ..Default::default()
        };
        assert!(s.process(&msg)?);
        assert!(s.selection.is_none());
        s.start_selection(Destination::Clipboard)?;
        assert!(s.process(&msg)?);
        assert!(s.notice.is_none());
        assert!(s.selection.is_none() && !s.finished && s.pages.current.can_undo());
        assert_eq!(s.pages.current.items.len(), 1);
        assert_eq!(s.tool, Tool::Marker);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn folding_and_switching_displays_preserves_drawing_state() -> Result<()> {
        let ink = window(w!("YeogiPen.TestFoldInk"), None)?;
        let bar = window(w!("YeogiPen.TestFoldBar"), Some(ink))?;
        let center = monitor(0, 0, 1280, 720, 1.);
        let left = monitor(-1600, -183, 1600, 1000, 1.5);
        let mut s = Session::new(ink, bar, Tool::Marker, center)?;
        s.color = 1;
        s.heavy = true;
        s.action(Button::Collapse, Pt::default())?;
        assert!(s.toolbar.collapsed());
        s.pages
            .current
            .begin(s.tool, Pt::new(50., 50.), COLORS[s.color], s.width(), 1.);
        s.release(Pt::new(100., 50.))?;
        s.switch_monitor(left)?;
        assert!(s.toolbar.collapsed() && s.pages.current.items.is_empty());
        s.switch_monitor(center)?;
        assert!(s.toolbar.collapsed());
        s.action(Button::Collapse, Pt::default())?;
        assert!(!s.toolbar.collapsed() && !s.finished);
        assert_eq!((s.tool, s.color, s.heavy), (Tool::Marker, 1, true));
        assert!(s.pages.current.can_undo() && s.pages.current.items[0].marker);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn hiding_restores_the_original_monitor_toolbar_and_redo() -> Result<()> {
        let ink = window(w!("YeogiPen.TestHideInk"), None)?;
        let bar = window(w!("YeogiPen.TestHideBar"), Some(ink))?;
        let left = monitor(-32000, -32000, 720, 500, 1.5);
        let mut s = Session::new(ink, bar, Tool::Cursor, left)?;
        let p = Pt::new(60., 60.);
        for color in [COLORS[0], COLORS[1]] {
            s.pages.current.add_text(p, "필기", 24., color, p);
        }
        s.pages.current.undo();
        s.toolbar.toggle(left.work)?;
        s.toggle_visibility()?;
        assert!(s.hidden && !s.finished);
        s.toggle_visibility()?;
        assert!(!s.hidden && s.toolbar.collapsed() && s.on_monitor(left));
        assert_eq!(s.pages.current.items.len(), 1);
        assert!(s.pages.current.can_undo() && s.pages.current.can_redo());
        s.pages.current.redo();
        assert_eq!(s.pages.current.items.len(), 2);
        s.toggle_visibility()?;
        assert!(!unsafe { IsWindowVisible(ink).as_bool() || IsWindowVisible(bar).as_bool() });
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }

    #[test]
    fn help_is_modal_and_restores_ink_and_collapsed_toolbar() -> Result<()> {
        let ink = window(w!("YeogiPen.TestHelpInk"), None)?;
        let bar = window(w!("YeogiPen.TestHelpBar"), Some(ink))?;
        let display = monitor(-900, 0, 900, 600, 1.5);
        let mut s = Session::new(ink, bar, Tool::Marker, display)?;
        s.toolbar.toggle(display.work)?;
        let p = Pt::new(60., 60.);
        s.pages.current.begin(Tool::Pen, p, 0, 4., 1.);
        s.pages.current.finish(p);
        s.paint_layer()?;
        let before = s.layer.bitmap.pixels().to_vec();
        let mut m = MSG {
            hwnd: ink,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_F1.0 as usize),
            ..Default::default()
        };
        s.process(&m)?;
        assert!(s.help_open && s.layer.bitmap.pixels() != before);
        m.wParam = WPARAM(VK_DELETE.0 as usize);
        s.process(&m)?;
        m.message = WM_LBUTTONDOWN;
        s.process(&m)?;
        assert!(s.pages.current.items.len() == 1 && !s.pages.current.dragging());
        m.message = WM_KEYDOWN;
        m.wParam = WPARAM(VK_ESCAPE.0 as usize);
        s.process(&m)?;
        assert!(!s.help_open && !s.finished && s.toolbar.collapsed());
        assert!(s.layer.bitmap.pixels() == before && s.pages.current.can_undo());
        assert_eq!(s.tool, Tool::Marker);
        m.wParam = WPARAM(VK_F1.0 as usize);
        s.process(&m)?;
        s.process(&m)?;
        assert!(!s.help_open);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }
    #[test]
    fn three_displays_keep_separate_ink_and_history() -> Result<()> {
        let center = monitor(0, 0, 1280, 720, 1.);
        let right = monitor(1280, 0, 1280, 720, 1.);
        let left = monitor(-1600, -183, 1600, 1000, 1.5);
        let ink = window(w!("YeogiPen.TestInk"), None)?;
        let bar = window(w!("YeogiPen.TestBar"), Some(ink))?;
        let mut s = Session::new(ink, bar, Tool::Pen, center)?;
        let p = Pt::new(120., 90.);
        s.pages
            .current
            .begin(Tool::Pen, p, COLORS[1], s.width(), 1.);
        s.pages.current.finish(p);
        let dc = s.layer.bitmap.dc;
        s.switch_monitor(right)?;
        assert_eq!(s.layer.bitmap.dc, dc);
        assert!(s.pages.current.items.is_empty() && !s.pages.current.can_undo());
        s.pages
            .current
            .add_text(p, "오른쪽", 24., COLORS[2], Pt::new(85., 30.));
        s.pages.current.undo();
        s.switch_monitor(left)?;
        assert_eq!(s.layer.bitmap.size, left.size);
        assert_eq!(s.width(), 6.);
        assert!(!s.pages.current.can_redo());
        s.switch_monitor(center)?;
        assert_eq!(s.width(), 4.);
        assert_eq!(s.pages.current.items[0].color, COLORS[1]);
        s.pages.current.undo();
        assert!(s.pages.current.items.is_empty());
        s.switch_monitor(right)?;
        s.pages.current.redo();
        assert_eq!(s.pages.current.items[0].color, COLORS[2]);
        drop(s);
        unsafe { DestroyWindow(ink)? };
        Ok(())
    }
}
