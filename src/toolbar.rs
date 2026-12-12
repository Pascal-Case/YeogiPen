use crate::{
    board::{Board, COLORS, Pt, Tool},
    render::{Surface, rect},
};
use Tool::*;
use windows::{Win32::Foundation::*, core::Result};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Grip,
    ToolBtn(Tool),
    Color(usize),
    Size,
    Undo,
    Redo,
    Clear,
    Capture,
    Finish,
}
use Button::*;

const ORDER: [Button; 19] = [
    Grip,
    ToolBtn(Cursor),
    ToolBtn(Quick),
    ToolBtn(Pen),
    ToolBtn(Marker),
    ToolBtn(Arrow),
    ToolBtn(Rect),
    ToolBtn(Text),
    ToolBtn(Move),
    ToolBtn(Eraser),
    Color(0),
    Color(1),
    Color(2),
    Size,
    Undo,
    Redo,
    Clear,
    Capture,
    Finish,
];
const GAP: f32 = 13.;
const ROW: f32 = 72.;
const HEIGHT: f32 = 102.;
const FG: u32 = 0xe8f0f9;
const MINT: u32 = 0x82f2d0;

impl Button {
    pub fn hint(self) -> &'static str {
        match self {
            Grip => "다른 모니터로 끌어 이동",
            ToolBtn(Cursor) => "커서  V  ·  원래 화면 조작",
            ToolBtn(Quick) => "한 번 짚기  ·  3초 후 사라짐  ·  V 커서",
            ToolBtn(Pen) => "펜  P",
            ToolBtn(Marker) => "형광펜  H",
            ToolBtn(Arrow) => "화살표  A",
            ToolBtn(Rect) => "사각형  R",
            ToolBtn(Text) => "텍스트 상자  T",
            ToolBtn(Move) => "요소 이동  M",
            ToolBtn(Eraser) => "지우개  E",
            Color(0) => "빨강  1",
            Color(1) => "파랑  2",
            Color(_) => "노랑  3",
            Size => "굵기 전환  B",
            Undo => "실행 취소  Ctrl+Z",
            Redo => "다시 실행  Ctrl+Y",
            Clear => "모두 지우기  Del",
            Capture => "이 화면과 필기 저장  Ctrl+S",
            Finish => "필기 끝내기  Ctrl+Alt+W",
        }
    }
    fn width(self) -> f32 {
        match self {
            Grip => 24.,
            Color(_) => 34.,
            Finish => 74.,
            _ => 43.,
        }
    }
    fn gap(self) -> f32 {
        match self {
            Color(0) | Undo | Capture | Finish => GAP,
            _ => 0.,
        }
    }
    fn center(self) -> f32 {
        let mut x = 8.;
        for b in ORDER {
            x += b.gap();
            if self == b {
                return x + b.width() / 2.;
            }
            x += b.width();
        }
        unreachable!()
    }
    fn right(self) -> f32 {
        self.center() + self.width() / 2.
    }
}

pub struct Toolbar {
    surface: Surface,
    origin: POINT,
    scale: f32,
    pub hover: Option<Button>,
}
impl Toolbar {
    pub fn new(work: RECT, dpi: f32) -> Result<Self> {
        let width = Finish.right() + 8.;
        let scale = dpi.min((work.right - work.left - 12) as f32 / width);
        let size = SIZE {
            cx: (width * scale).ceil() as i32,
            cy: (HEIGHT * scale).ceil() as i32,
        };
        let origin = POINT {
            x: work.left + (work.right - work.left - size.cx) / 2,
            y: work.bottom - size.cy - (22. * scale) as i32,
        };
        Ok(Self {
            origin,
            scale,
            surface: Surface::new(size)?,
            hover: None,
        })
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
        let p = self.dragged_origin(pointer, offset);
        let size = self.surface.bitmap.size;
        self.origin = POINT {
            x: p.x.clamp(work.left, (work.right - size.cx).max(work.left)),
            y: p.y.clamp(work.top, (work.bottom - size.cy).max(work.top)),
        };
    }
    pub fn hit(&self, p: Pt) -> Option<Button> {
        if (p.Y / self.scale - ROW).abs() > 25. {
            return None;
        }
        ORDER
            .into_iter()
            .find(|b| (p.X / self.scale - b.center()).abs() < b.width() / 2.)
    }
    pub fn paint(
        &self,
        hwnd: HWND,
        tool: Tool,
        color: usize,
        heavy: bool,
        board: &Board,
    ) -> Result<()> {
        let s = self.scale;
        let width = self.surface.bitmap.size.cx as f32;
        self.surface.paint(hwnd, self.origin, false, |g| {
            let bounds = rect(s, 43. * s, width - 2. * s, 58. * s);
            g.color(0x101a29, 1.);
            g.box_area(bounds, 16. * s, 0.);
            g.color(0x435065, 1.);
            g.box_area(bounds, 16. * s, s);
            for b in ORDER {
                let x = b.center() * s;
                let pos = Pt::new(x, ROW * s);
                let active = b == ToolBtn(tool);
                let dim = match b {
                    Undo => !board.can_undo(),
                    Redo => !board.can_redo(),
                    Clear => board.items.is_empty(),
                    _ => false,
                };
                if b.gap() > 0. {
                    let dx = x - (b.width() + b.gap()) * 0.5 * s;
                    g.color(0x374458, 1.);
                    g.line(Pt::new(dx, 60. * s), Pt::new(dx, 84. * s), s);
                }
                if active || (self.hover == Some(b) && !dim) {
                    let w = b.width() - 3.;
                    let area = rect(x - w * s * 0.5, 52. * s, w * s, 40. * s);
                    g.color(if active { 0x1d403f } else { 0x273548 }, 1.);
                    g.box_area(area, 10. * s, 0.);
                    if active {
                        g.color(MINT, 1.);
                        g.box_area(area, 10. * s, 1.4 * s);
                    }
                }
                g.color(if active { MINT } else { FG }, if dim { 0.34 } else { 1. });
                match b {
                    Finish => g.label("끝내기", 14. * s, pos)?,
                    Grip => {
                        g.color(0x91a4bc, 1.);
                        for u in [-3., 3.] {
                            for v in [-7., 0., 7.] {
                                g.disk(pos + Pt::new(u, v) * s, 1.7 * s);
                            }
                        }
                    }
                    Color(i) => {
                        if i == color {
                            g.color(0xffffff, 1.);
                            g.disk(pos, 14. * s);
                            g.color(0x101a29, 1.);
                            g.disk(pos, 12. * s);
                        }
                        g.color(COLORS[i], 1.);
                        g.disk(pos, 9.5 * s);
                    }
                    Size => {
                        if heavy {
                            g.color(MINT, 1.);
                        }
                        g.disk(
                            pos - Pt::new(5., 0.) * s,
                            if heavy { 6.5 * s } else { 3.4 * s },
                        );
                        for d in [-1., 1.] {
                            g.line(
                                pos + Pt::new(4., 3. * d) * s,
                                pos + Pt::new(7., 6. * d) * s,
                                1.5 * s,
                            );
                            g.line(
                                pos + Pt::new(10., 3. * d) * s,
                                pos + Pt::new(7., 6. * d) * s,
                                1.5 * s,
                            );
                        }
                    }
                    _ => icon(g, pos, s, b),
                }
            }
            if let Some(b) = self.hover {
                let text = b.hint();
                let w = g.measure(text, 13. * s, width)?.X + 24. * s;
                let x = (b.center() * s).clamp(w / 2., width - w / 2.);
                g.color(0x101a29, 1.);
                g.box_area(rect(x - w / 2., 3. * s, w, 31. * s), 8. * s, 0.);
                g.color(FG, 1.);
                g.label(text, 13. * s, Pt::new(x, 18. * s))?;
            }
            Ok(())
        })
    }
}

// Icons share the same 24-unit drawing grid, independent of installed icon fonts.
fn icon(g: &Surface, center: Pt, s: f32, b: Button) {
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
