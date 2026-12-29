use crate::{
    board::{Board, COLORS, PageTurn, Pages, Pt, Tool},
    native::toolbar_icon,
    render::{Bitmap, Surface, rect},
};
use Tool::*;
use windows::{Win32::Foundation::*, core::Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Side {
    #[default]
    Bottom,
    Left,
    Right,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Tools,
    Highlight,
    Lines,
    Shapes,
    Words,
    Palette,
    Camera,
    More,
    Notebook,
    Layout,
    Confirm,
    Ask(Question),
    Saved,
    Light,
    Zoom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    Stop,
    Quit,
    FinishZoom,
    Pause,
    MoveScreen,
}
impl Question {
    pub fn zoom(self) -> bool {
        !matches!(self, Self::Stop | Self::Quit)
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Stop => "필기를 중지할까요?",
            Self::Quit => "앱을 종료할까요?",
            Self::FinishZoom => "확대를 끝낼까요?",
            Self::Pause => "일시정지할까요?",
            Self::MoveScreen => "모니터를 옮길까요?",
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Grip,
    ToolBtn(Tool),
    Fixed(Tool),
    Color(usize),
    Size,
    Undo,
    Redo,
    Clear,
    Capture,
    Copy,
    SaveArea,
    CopyArea,
    QuickSave,
    Folder,
    PickFolder,
    Reveal,
    Collapse,
    Quit,
    End,
    Hide,
    Resume,
    Help,
    Menu(Page),
    Close,
    Position(Side),
    ResetNumber,
    Turn(PageTurn),
    Snap,
    Spotlight,
    SpotShape,
    SpotSize(i32),
    Magnify,
    ZoomBy(i32),
    LeaveZoom,
    Discard,
    SaveAndLeave,
    Cancel,
    LeaveSpot,
}
use Button::*;
#[path = "popup.rs"]
mod popup;
pub use popup::{Popup, View};
fn panel(g: &Surface, b: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, s: f32) {
    g.color(0x101a29, 1.);
    g.box_area(b, 14. * s, 0.);
    g.color(0x435065, 1.);
    g.box_area(b, 14. * s, s);
}
const FG: u32 = 0xe8f0f9;
const MINT: u32 = 0x82f2d0;
const ROW: f32 = 72.;
const HEIGHT: f32 = 102.;
const ICON_SIDE: f32 = 40.;
const ACTIVE: &[Button] = &[
    Grip,
    ToolBtn(Cursor),
    ToolBtn(Pen),
    ToolBtn(Marker),
    Menu(Page::Highlight),
    Menu(Page::Lines),
    Menu(Page::Shapes),
    Menu(Page::Words),
    ToolBtn(Move),
    ToolBtn(Eraser),
    Menu(Page::Palette),
    Magnify,
    Menu(Page::Camera),
    Help,
    Menu(Page::More),
];
const REST: &[Button] = &[
    Grip,
    Resume,
    Menu(Page::Tools),
    Menu(Page::Camera),
    Help,
    Menu(Page::More),
];
#[derive(Default, Clone, Copy)]
pub struct Mode {
    pub fixed: bool,
    pub snap: bool,
    pub zoom: bool,
    pub spot: bool,
    pub rectangular: bool,
}
impl Button {
    pub fn caption(self) -> (&'static str, &'static str) {
        match self {
            Grip => ("끌어서 도구 막대 이동", ""),
            ToolBtn(Cursor) => ("일시정지", "Esc / V"),
            Resume => ("여기펜 사용", "Ctrl+Alt+V"),
            ToolBtn(Quick) => ("한 번 짚기", "Q"),
            ToolBtn(Laser) => ("레이저", "L"),
            ToolBtn(Pen) => ("펜", "P"),
            ToolBtn(Marker) => ("형광펜", "H"),
            ToolBtn(Arrow) => ("화살표", "A"),
            ToolBtn(Line) => ("직선", "D"),
            ToolBtn(Rect) => ("사각형", "R"),
            ToolBtn(Ellipse) => ("타원", "O"),
            Fixed(Rect) => ("정사각형", "Shift+R"),
            Fixed(_) => ("원", "Shift+O"),
            ToolBtn(Text) => ("텍스트 추가·수정", "T"),
            ToolBtn(Number) => ("번호 찍기", "N"),
            ToolBtn(Move) => ("이동", "M"),
            ToolBtn(Eraser) => ("지우개", "E"),
            Color(i) => [
                ("빨강", "1"),
                ("파랑", "2"),
                ("노랑", "3"),
                ("검정", "4"),
                ("흰색", "5"),
            ][i],
            Size => ("굵기 전환", "B"),
            Undo => ("실행 취소", "Ctrl+Z"),
            Redo => ("다시 실행", "Ctrl+Y"),
            Clear => ("모두 지우기", "Del"),
            Capture => ("현재 화면 PNG 저장…", "Ctrl+S"),
            Copy => ("현재 화면 복사", "Ctrl+C"),
            SaveArea => ("선택 영역 PNG 저장…", "Ctrl+Shift+S"),
            CopyArea => ("선택 영역 복사", "Ctrl+Shift+C"),
            QuickSave => ("저장 창 없이 바로 저장", ""),
            Folder => ("저장 폴더 열기", ""),
            PickFolder => ("저장 위치 변경…", ""),
            Reveal => ("폴더에서 보기", ""),
            Collapse => ("아이콘으로 접기", "Tab"),
            Quit => ("앱 종료", ""),
            End => ("필기 중지", "Ctrl+Alt+W"),
            Hide => ("필기 숨기기", "Ctrl+Alt+H"),
            Help => ("도움말", "F1"),
            Close => ("닫기", "Esc"),
            ResetNumber => ("다음 번호를 1로", "Shift+N"),
            Turn(PageTurn::Previous) => ("이전 페이지", "Ctrl+PageUp"),
            Turn(PageTurn::Next) => ("다음 페이지", "Ctrl+PageDown"),
            Turn(PageTurn::New) => ("새 페이지", ""),
            Snap => ("선·형광펜 방향 보정", "Shift 유지"),
            Spotlight => ("스포트라이트", "S"),
            SpotShape => ("모양 바꾸기", "우클릭"),
            SpotSize(n) => (if n > 0 { "크게" } else { "작게" }, "휠"),
            Magnify => ("영역 확대", "Z"),
            ZoomBy(n) => (if n > 0 { "확대" } else { "축소" }, "휠"),
            LeaveZoom => ("확대 끝내기", "Esc"),
            Discard => ("저장 없이 끝내기", ""),
            SaveAndLeave => ("저장하고 확대 끝내기", ""),
            Cancel => ("취소", "Esc"),
            LeaveSpot => ("스포트라이트 끄기", "Esc"),
            Position(side) => (
                match side {
                    Side::Bottom => "가로 · 아래",
                    Side::Left => "세로 · 왼쪽",
                    Side::Right => "세로 · 오른쪽",
                },
                "",
            ),
            Menu(p) => (
                match p {
                    Page::Tools => "도구",
                    Page::Highlight => "강조",
                    Page::Lines => "선",
                    Page::Shapes => "도형",
                    Page::Words => "글자",
                    Page::Palette => "색상과 굵기",
                    Page::Camera => "캡처",
                    Page::More => "더보기",
                    Page::Notebook => "필기 페이지",
                    Page::Layout => "도구 막대 배치",
                    Page::Confirm => "필기 중지·앱 종료…",
                    Page::Ask(q) => q.title(),
                    Page::Saved => "PNG 저장 완료",
                    Page::Light => "스포트라이트 설정",
                    Page::Zoom => "확대 조절",
                },
                "",
            ),
        }
    }
    fn width(self, vertical: bool) -> f32 {
        if vertical {
            return match self {
                Grip => 24.,
                Resume => 118.,
                _ => 42.,
            };
        }
        match self {
            Grip => 24.,
            Resume => 308.,
            ToolBtn(Cursor) => 106.,
            Menu(Page::Lines) => 68.,
            Menu(Page::Highlight | Page::Camera | Page::Tools | Page::Words | Page::Shapes) => 86.,
            Menu(Page::Palette) => 57.,
            _ => 44.,
        }
    }
    fn selected(self, t: Tool, mode: Mode, c: usize) -> bool {
        if mode.spot {
            return matches!(self, Spotlight | Menu(Page::Highlight));
        }
        match self {
            ToolBtn(x) => x == t && !mode.fixed,
            Fixed(x) => x == t && mode.fixed,
            Color(i) => c == i,
            Snap => mode.snap,
            Magnify => mode.zoom,
            Menu(Page::Highlight) => matches!(t, Quick | Laser),
            Menu(Page::Lines) => matches!(t, Arrow | Line),
            Menu(Page::Shapes) => matches!(t, Rect | Ellipse),
            Menu(Page::Words) => matches!(t, Text | Number),
            _ => false,
        }
    }
}
pub struct Toolbar {
    surface: Surface,
    compact: Option<Bitmap>,
    origin: POINT,
    scale: f32,
    pub hover: Option<Button>,
    pub side: Side,
    idle: bool,
}
impl Toolbar {
    pub fn new(work: RECT, dpi: f32) -> Result<Self> {
        Self::build(work, dpi, Side::Bottom, false)
    }
    fn buttons(idle: bool) -> &'static [Button] {
        if idle { REST } else { ACTIVE }
    }
    fn build(work: RECT, dpi: f32, side: Side, idle: bool) -> Result<Self> {
        let v = side != Side::Bottom;
        let length = 16. + Self::buttons(idle).iter().map(|b| b.width(v)).sum::<f32>();
        let (w, h) = if v { (64., length) } else { (length, HEIGHT) };
        let scale = dpi
            .min((work.right - work.left - 12) as f32 / w)
            .min((work.bottom - work.top - 12) as f32 / h)
            .max(0.01);
        let size = SIZE {
            cx: (w * scale).ceil() as i32,
            cy: (h * scale).ceil() as i32,
        };
        let inset = (18. * scale) as i32;
        let origin = POINT {
            x: match side {
                Side::Left => work.left + inset,
                Side::Right => work.right - size.cx - inset,
                Side::Bottom => work.left + (work.right - work.left - size.cx) / 2,
            },
            y: if v {
                work.top + (work.bottom - work.top - size.cy) / 2
            } else {
                work.bottom - size.cy - inset
            },
        };
        let mut bar = Self {
            surface: Surface::new(size)?,
            compact: None,
            origin,
            scale,
            side,
            idle,
            hover: None,
        };
        bar.move_inside(origin, work);
        Ok(bar)
    }
    pub fn set_layout(&mut self, work: RECT, dpi: f32, side: Side, idle: bool) -> Result<()> {
        if (self.side, self.idle) == (side, idle) {
            return Ok(());
        }
        let mut next = Self::build(work, dpi, side, idle)?;
        if self.collapsed() {
            next.toggle(work)?;
        }
        if self.side == side {
            let a = self.size();
            let b = next.size();
            next.move_inside(
                POINT {
                    x: self.origin.x + (a.cx - b.cx) / 2,
                    y: self.origin.y + (a.cy - b.cy) / 2,
                },
                work,
            );
        }
        *self = next;
        Ok(())
    }
    pub fn position(&self) -> POINT {
        self.origin
    }
    pub fn restore(&mut self, p: POINT, work: RECT) {
        self.move_inside(p, work)
    }
    fn slots(&self) -> impl Iterator<Item = (Button, Pt, f32)> {
        let v = self.side != Side::Bottom;
        let mut start = 8.;
        Self::buttons(self.idle).iter().copied().map(move |b| {
            let w = b.width(v);
            let c = start + w / 2.;
            start += w;
            (b, if v { Pt::new(32., c) } else { Pt::new(c, ROW) }, w)
        })
    }
    pub fn attach(&self) -> RECT {
        let size = self.size();
        RECT {
            left: self.origin.x,
            top: self.origin.y
                + if self.side == Side::Bottom && !self.collapsed() {
                    (42. * self.scale) as i32
                } else {
                    0
                },
            right: self.origin.x + size.cx,
            bottom: self.origin.y + size.cy,
        }
    }
    pub fn collapsed(&self) -> bool {
        self.compact.is_some()
    }
    fn size(&self) -> SIZE {
        self.compact.as_ref().unwrap_or(&self.surface.bitmap).size
    }
    pub fn toggle(&mut self, work: RECT) -> Result<()> {
        let anchor = self.slots().last().unwrap().1;
        let side = (ICON_SIDE * self.scale).round() as i32;
        let direction = if self.collapsed() { -1 } else { 1 };
        self.compact = if self.collapsed() {
            None
        } else {
            Some(toolbar_icon(side)?)
        };
        self.hover = None;
        self.move_inside(
            POINT {
                x: self.origin.x + direction * ((anchor.X * self.scale).round() as i32 - side / 2),
                y: self.origin.y + direction * ((anchor.Y * self.scale).round() as i32 - side / 2),
            },
            work,
        );
        Ok(())
    }
    // Keep the grabbed point in toolbar units across changes of DPI or available width.
    pub fn grip_offset(&self, point: Pt) -> Pt {
        point * (1. / self.scale)
    }
    pub fn dragged_origin(&self, pointer: POINT, offset: Pt) -> POINT {
        POINT {
            x: pointer.x - (offset.X * self.scale).round() as i32,
            y: pointer.y - (offset.Y * self.scale).round() as i32,
        }
    }
    pub fn place(&mut self, pointer: POINT, offset: Pt, work: RECT) {
        self.move_inside(self.dragged_origin(pointer, offset), work);
    }
    fn move_inside(&mut self, p: POINT, work: RECT) {
        let size = self.size();
        self.origin = POINT {
            x: p.x.clamp(work.left, (work.right - size.cx).max(work.left)),
            y: p.y.clamp(work.top, (work.bottom - size.cy).max(work.top)),
        };
    }
    pub fn past_drag_threshold(&self, pointer: POINT, offset: Pt) -> bool {
        let p = self.dragged_origin(pointer, offset);
        let threshold = (4. * self.scale).round() as i32;
        (p.x - self.origin.x).abs() >= threshold || (p.y - self.origin.y).abs() >= threshold
    }
    pub fn hit(&self, p: Pt) -> Option<Button> {
        if let Some(icon) = &self.compact {
            return ((0. ..icon.size.cx as f32).contains(&p.X)
                && (0. ..icon.size.cy as f32).contains(&p.Y))
            .then_some(Grip);
        }
        let v = self.side != Side::Bottom;
        let p = p * (1. / self.scale);
        self.slots()
            .find(|(_, c, w)| {
                let d = p - *c;
                if v {
                    d.X.abs() <= 28. && d.Y.abs() < w / 2.
                } else {
                    d.Y.abs() <= 25. && d.X.abs() < w / 2.
                }
            })
            .map(|(b, _, _)| b)
    }
    pub fn paint(
        &self,
        hwnd: HWND,
        tool: Tool,
        color: usize,
        heavy: bool,
        board: &Board,
        mode: Mode,
    ) -> Result<()> {
        if let Some(icon) = &self.compact {
            return icon.present(hwnd, self.origin);
        }
        let s = self.scale;
        let v = self.side != Side::Bottom;
        let size = self.surface.bitmap.size;
        let width = size.cx as f32;
        self.surface.paint(hwnd, self.origin, false, |g| {
            let top = if v { s } else { 43. * s };
            let bounds = rect(s, top, width - 2. * s, size.cy as f32 - top - s);
            panel(g, bounds, s);
            for (b, center, w) in self.slots() {
                let p = center * s;
                let active = b.selected(tool, mode, color);
                let hover = self.hover == Some(b);
                let mut area = if v {
                    rect(6. * s, p.Y - (w - 3.) * s / 2., 52. * s, (w - 3.) * s)
                } else {
                    rect(
                        p.X - (w - 3.) * s / 2.,
                        p.Y - 21. * s,
                        (w - 3.) * s,
                        42. * s,
                    )
                };
                if b == Resume {
                    if v {
                        area.top += 30. * s;
                        g.color(FG, 1.);
                        g.label("대기 중", 12. * s, p - Pt::new(0., 44.) * s)?;
                    } else {
                        area.left += 173. * s;
                    }
                    g.color(MINT, 1.);
                    g.box_area(area, 9. * s, 0.);
                    g.color(0x102c29, 1.);
                    if v {
                        icon(g, p - Pt::new(0., 7.) * s, s, ToolBtn(Pen));
                        g.label("여기펜", 13. * s, p + Pt::new(0., 17.) * s)?;
                        g.label("사용", 13. * s, p + Pt::new(0., 36.) * s)?;
                    } else {
                        icon(g, p + Pt::new(45., 0.) * s, s, ToolBtn(Pen));
                        g.label("여기펜 사용", 14. * s, p + Pt::new(101., 0.) * s)?;
                        g.color(FG, 1.);
                        g.label("여기펜 대기 중", 14. * s, p - Pt::new(68., 9.) * s)?;
                        g.color(0xc3d1dd, 1.);
                        g.label(
                            "다른 앱을 사용할 수 있어요",
                            12. * s,
                            p + Pt::new(-68., 10.) * s,
                        )?;
                    }
                    continue;
                }
                if active || hover {
                    g.color(if active { 0x1d403f } else { 0x273548 }, 1.);
                    g.box_area(area, 9. * s, 0.);
                    if active {
                        g.color(MINT, 1.);
                        g.box_area(area, 9. * s, s);
                    }
                }
                g.color(if active { MINT } else { FG }, 1.);
                if b == Grip {
                    for u in [-3., 3.] {
                        for d in [-7., 0., 7.] {
                            g.disk(
                                p + if v { Pt::new(d, u) } else { Pt::new(u, d) } * s,
                                1.6 * s,
                            );
                        }
                    }
                } else {
                    let text = !v
                        && matches!(
                            b,
                            ToolBtn(Cursor)
                                | Menu(
                                    Page::Camera
                                        | Page::Tools
                                        | Page::Lines
                                        | Page::Shapes
                                        | Page::Words
                                        | Page::Highlight
                                )
                        );
                    let sub = matches!(b, Menu(page) if page != Page::More);
                    let pos = if text {
                        p - Pt::new(w / 2. - 18., 0.) * s
                    } else if sub {
                        p - Pt::new(7., 0.) * s
                    } else {
                        p
                    };
                    let graphic = match b {
                        Menu(Page::Camera) => Capture,
                        Menu(Page::Highlight) if mode.spot => Spotlight,
                        Menu(Page::Highlight | Page::Lines | Page::Shapes | Page::Words)
                            if active =>
                        {
                            if mode.fixed {
                                Fixed(tool)
                            } else {
                                ToolBtn(tool)
                            }
                        }
                        Menu(Page::Highlight) => ToolBtn(Quick),
                        Menu(Page::Lines) => ToolBtn(Line),
                        Menu(Page::Words) => ToolBtn(Text),
                        _ => b,
                    };
                    match graphic {
                        Menu(Page::Palette) => {
                            swatch(g, pos, s, color);
                            if heavy {
                                g.color(MINT, 1.);
                                g.disk(pos + Pt::new(10., 9.) * s, 3. * s);
                            }
                        }
                        ToolBtn(Number) => {
                            g.number(pos, 25. * s, COLORS[color], board.next_number())?
                        }
                        _ => icon(g, pos, s, graphic),
                    }
                    if text {
                        g.label(
                            b.caption().0,
                            14. * s,
                            p + Pt::new(if sub { 5. } else { 14. }, 0.) * s,
                        )?;
                    }
                    if sub {
                        g.color(if active { MINT } else { FG }, 1.);
                        let d = if v {
                            Pt::new(17., 0.)
                        } else {
                            Pt::new(w / 2. - 13., 0.)
                        };
                        let (a, c) = if v {
                            (
                                Pt::new(0., 4.),
                                Pt::new(if self.side == Side::Right { -3. } else { 3. }, 0.),
                            )
                        } else {
                            (Pt::new(4., 0.), Pt::new(0., 3.))
                        };
                        g.line(p + (d - a) * s, p + (d + c) * s, 1.4 * s);
                        g.line(p + (d + a) * s, p + (d + c) * s, 1.4 * s);
                    }
                }
            }
            if !v
                && let Some(b) = self.hover
                && let Some((_, p, _)) = self.slots().find(|(btn, _, _)| *btn == b)
            {
                let (title, key) = b.caption();
                let text = format!("{title}  {key}");
                let w = (g.measure(&text, 13. * s, width)?.X + 22. * s).min(width);
                let x = (p.X * s).clamp(w / 2., width - w / 2.);
                g.color(0x101a29, 1.);
                g.box_area(rect(x - w / 2., 4. * s, w, 32. * s), 8. * s, 0.);
                g.color(FG, 1.);
                g.label(&text, 13. * s, Pt::new(x, 20. * s))?;
            }
            Ok(())
        })
    }
}
fn swatch(g: &Surface, p: Pt, s: f32, i: usize) {
    g.color(0x92a6b9, 1.);
    g.disk(p, 11. * s);
    g.color(COLORS[i], 1.);
    g.disk(p, 10. * s);
}
// Icons share the same 24-unit drawing grid, independent of installed icon fonts.
pub(crate) fn icon(g: &Surface, center: Pt, s: f32, b: Button) {
    let at = |x: f32, y: f32| center + Pt::new(x - 12., y - 12.) * s;
    let path = |points: &[(i32, i32)]| {
        for pair in points.windows(2) {
            let p = |a: (i32, i32)| at(a.0 as f32, a.1 as f32);
            g.line(p(pair[0]), p(pair[1]), 1.85 * s);
        }
    };
    let outline = |x: f32, y: f32, w: f32, h: f32, r: f32| {
        let p = at(x, y);
        g.box_area(rect(p.X, p.Y, w * s, h * s), r * s, 1.8 * s);
    };
    match b {
        ToolBtn(Line) => path(&[(4, 20), (20, 4)]),
        ToolBtn(Ellipse) => g.ellipse(center, 10. * s, 7. * s, 1.8 * s),
        Fixed(Rect) => outline(4., 4., 16., 16., 1.),
        Fixed(_) => outline(3., 3., 18., 18., 9.),
        ToolBtn(Laser) => {
            outline(4., 4., 16., 16., 8.);
            g.disk(center, 4. * s);
        }
        ToolBtn(Number) => {
            path(&[(10, 3), (6, 21)]);
            path(&[(18, 3), (14, 21)]);
            path(&[(4, 9), (21, 9)]);
            path(&[(3, 15), (20, 15)]);
        }
        Menu(Page::Tools) => {
            for x in [3., 14.] {
                for y in [3., 14.] {
                    outline(x, y, 7., 7., 1.);
                }
            }
        }
        Menu(Page::Shapes) => {
            outline(3., 3., 12., 12., 1.);
            outline(10., 10., 11., 11., 5.5);
        }
        Menu(Page::More) => {
            for x in [5., 12., 19.] {
                g.disk(at(x, 12.), 1.8 * s);
            }
        }
        Help => {
            outline(2., 2., 20., 20., 10.);
            path(&[
                (9, 9),
                (10, 7),
                (13, 7),
                (15, 9),
                (15, 11),
                (12, 13),
                (12, 14),
            ]);
            g.disk(at(12., 17.), s);
        }
        Spotlight => {
            outline(2., 4., 20., 16., 2.);
            outline(8., 8., 8., 8., 4.);
        }
        Magnify => {
            outline(3., 3., 14., 14., 7.);
            path(&[(15, 15), (21, 21)]);
            path(&[(7, 10), (13, 10)]);
            path(&[(10, 7), (10, 13)]);
        }
        Folder | Reveal => path(&[(2, 5), (9, 5), (12, 8), (22, 8), (22, 20), (2, 20), (2, 5)]),
        Copy | CopyArea => {
            outline(4., 5., 16., 17., 2.);
            outline(9., 2., 6., 5., 1.);
            path(&[(8, 12), (16, 12)]);
            path(&[(8, 16), (14, 16)]);
        }
        SaveArea => {
            path(&[(3, 3), (16, 3), (21, 8), (21, 21), (3, 21), (3, 3)]);
            path(&[(8, 3), (8, 9), (15, 9), (15, 3)]);
            path(&[(7, 21), (7, 13), (17, 13), (17, 21)]);
        }
        Collapse => path(&[(5, 12), (19, 12)]),
        ToolBtn(Cursor) => {
            path(&[(5, 3), (20, 13), (13, 14), (10, 20), (5, 3)]);
            path(&[(13, 14), (18, 21)])
        }
        ToolBtn(Quick) => {
            path(&[(3, 20), (6, 18), (12, 20), (16, 18)]);
            outline(15., 8., 7., 7., 3.5);
            path(&[(3, 11), (6, 12)]);
            path(&[(6, 5), (8, 8)]);
            path(&[(13, 3), (12, 6)]);
        }
        ToolBtn(Pen) => {
            path(&[(3, 21), (4, 16), (17, 3), (21, 7), (8, 20), (3, 21)]);
            path(&[(5, 16), (8, 19)]);
            path(&[(14, 6), (18, 10)])
        }
        ToolBtn(Marker) => {
            path(&[(15, 3), (21, 9), (12, 18), (6, 12), (15, 3)]);
            path(&[(7, 14), (3, 18), (6, 21), (10, 17)]);
            path(&[(2, 21), (11, 21)])
        }
        ToolBtn(Arrow) => {
            path(&[(4, 20), (20, 4), (8, 4)]);
            path(&[(20, 4), (20, 16)])
        }
        ToolBtn(Rect) => outline(3., 5., 18., 14., 2.),
        ToolBtn(Text) => {
            path(&[(4, 7), (4, 4), (20, 4), (20, 7)]);
            path(&[(12, 4), (12, 20)]);
            path(&[(8, 20), (16, 20)])
        }
        ToolBtn(Move) => {
            path(&[(12, 2), (12, 22)]);
            path(&[(2, 12), (22, 12)]);
            path(&[(8, 6), (12, 2), (16, 6)]);
            path(&[(8, 18), (12, 22), (16, 18)]);
            path(&[(6, 8), (2, 12), (6, 16)]);
            path(&[(18, 8), (22, 12), (18, 16)]);
        }
        ToolBtn(Eraser) => {
            path(&[
                (8, 20),
                (3, 15),
                (14, 4),
                (21, 11),
                (12, 20),
                (8, 20),
                (21, 20),
            ]);
            path(&[(8, 10), (15, 17)])
        }
        Undo | Redo => {
            let x = |i| if b == Undo { i } else { 24 - i };
            path(&[(x(9), 5), (x(3), 11), (x(9), 17)]);
            path(&[
                (x(3), 11),
                (x(13), 11),
                (x(17), 12),
                (x(20), 15),
                (x(21), 19),
            ])
        }
        Clear => {
            path(&[(3, 6), (21, 6)]);
            path(&[(9, 6), (9, 3), (15, 3), (15, 6)]);
            path(&[(5, 7), (7, 21), (17, 21), (19, 7)]);
            path(&[(10, 10), (10, 17)]);
            path(&[(14, 10), (14, 17)])
        }
        Capture => {
            path(&[
                (3, 7),
                (7, 7),
                (9, 4),
                (15, 4),
                (17, 7),
                (21, 7),
                (21, 20),
                (3, 20),
                (3, 7),
            ]);
            outline(8., 9., 8., 8., 4.)
        }
        _ => (),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_buttons_fit_and_hit_in_both_modes_on_each_side() -> Result<()> {
        let work = RECT {
            left: -720,
            top: 40,
            right: 0,
            bottom: 620,
        };
        for side in [Side::Left, Side::Right, Side::Bottom] {
            for idle in [true, false] {
                let bar = Toolbar::build(work, 1.5, side, idle)?;
                let area = bar.attach();
                assert!(
                    area.left >= work.left
                        && area.top >= work.top
                        && area.right <= work.right
                        && area.bottom <= work.bottom
                );
                for (b, center, _) in bar.slots() {
                    assert_eq!(bar.hit(center * bar.scale), Some(b));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn collapse_keeps_the_icon_under_more_and_restores_the_bar() -> Result<()> {
        let work = RECT {
            left: -2560,
            top: -183,
            right: 0,
            bottom: 1370,
        };
        for scale in [1., 1.25, 1.5] {
            let mut bar = Toolbar::new(work, scale)?;
            let original = bar.origin;
            let size = bar.size();
            let button = bar.slots().last().unwrap().1 * scale;
            assert_eq!(bar.hit(button), Some(Menu(Page::More)));
            let center = POINT {
                x: original.x + button.X.round() as i32,
                y: original.y + button.Y.round() as i32,
            };
            bar.hover = Some(Collapse);
            bar.toggle(work)?;
            let side = (40. * scale) as i32;
            assert_eq!(bar.size(), SIZE { cx: side, cy: side });
            assert_eq!(bar.origin.x + side / 2, center.x);
            assert_eq!(bar.origin.y + side / 2, center.y);
            assert!(bar.hover.is_none() && bar.hit(button).is_none());
            let grip = Pt::new(20., 20.) * scale;
            assert_eq!(bar.hit(grip), Some(Grip));
            let offset = bar.grip_offset(grip);
            assert!(!bar.past_drag_threshold(
                POINT {
                    x: center.x + 2,
                    ..center
                },
                offset
            ));
            assert!(bar.past_drag_threshold(
                POINT {
                    y: center.y - 10,
                    ..center
                },
                offset
            ));
            let pixels = bar.compact.as_ref().unwrap().pixels();
            assert_eq!(pixels[3], 0);
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[1] > 200 && p[3] > 240)
            );
            bar.toggle(work)?;
            assert_eq!((bar.origin, bar.size()), (original, size));
        }
        Ok(())
    }

    #[test]
    fn icon_can_reach_the_edges_and_restore_inside_the_display() -> Result<()> {
        let work = RECT {
            left: 1920,
            top: 25,
            right: 3840,
            bottom: 1050,
        };
        let mut bar = Toolbar::new(work, 1.)?;
        bar.toggle(work)?;
        bar.place(POINT { x: 1921, y: 1049 }, Pt::new(20., 20.), work);
        assert_eq!(bar.origin, POINT { x: 1920, y: 1010 });
        bar.toggle(work)?;
        assert_eq!(bar.origin.x, work.left);
        assert_eq!(bar.origin.y + bar.size().cy, work.bottom);
        Ok(())
    }

    #[test]
    fn drop_rescales_the_grip_and_keeps_the_whole_bar_in_the_work_area() -> Result<()> {
        let work = RECT {
            left: -2560,
            top: -183,
            right: 0,
            bottom: 1370,
        };
        let offset = Toolbar::new(work, 1.)?.grip_offset(Pt::new(20., 72.));
        let mut bar = Toolbar::new(work, 1.5)?;
        let drop = POINT { x: -1970, y: 170 };
        bar.place(drop, offset, work);
        assert_eq!(bar.origin, POINT { x: -2000, y: 62 });
        assert_eq!(bar.hit(Pt::new(30., 108.)), Some(Grip));
        bar.place(POINT { x: -1, y: 1416 }, offset, work);
        assert_eq!(bar.origin.x + bar.surface.bitmap.size.cx, work.right);
        assert_eq!(bar.origin.y + bar.surface.bitmap.size.cy, work.bottom);
        bar.place(POINT { x: -2560, y: -183 }, offset, work);
        assert_eq!(
            bar.origin,
            POINT {
                x: work.left,
                y: work.top
            }
        );
        Ok(())
    }
}
