use std::rc::Rc;
pub use windows_numerics::Vector2 as Pt;

pub const COLORS: [u32; 5] = [0xff514b, 0x3495ff, 0xffcd32, 0x000000, 0xffffff];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Cursor,
    Quick,
    Laser,
    Pen,
    Marker,
    Arrow,
    Line,
    Rect,
    Ellipse,
    Text,
    Number,
    Move,
    Eraser,
}

#[derive(Clone)]
pub enum Shape {
    Path(Rc<Vec<Pt>>),
    Arrow(Pt, Pt),
    Line(Pt, Pt),
    Rect(Pt, Pt),
    Ellipse(Pt, Pt),
    Text { value: Rc<str>, extent: Pt },
    Number(u32),
}

#[derive(Clone)]
pub struct Element {
    pub shape: Shape,
    pub offset: Pt,
    pub color: u32,
    pub size: f32,
    pub marker: bool,
}

pub fn arrow_head(a: Pt, b: Pt, size: f32) -> [Pt; 3] {
    let delta = b - a;
    let len = delta.length().max(0.01);
    let tip = delta * ((size * 4.7).min(len * 0.48) / len);
    let perp = Pt::new(-tip.Y, tip.X) * 0.5;
    [b - tip + perp, b, b - tip - perp]
}

fn near(p: Pt, a: Pt, b: Pt, radius: f32) -> bool {
    let ab = b - a;
    let ap = p - a;
    let t = ((ab.X * ap.X + ab.Y * ap.Y) / ab.length_squared().max(0.0001)).clamp(0., 1.);
    (ap - ab * t).length_squared() <= radius * radius
}

impl Element {
    pub fn handles(&self) -> Option<[Pt; 2]> {
        match self.shape {
            Shape::Line(a, b) | Shape::Arrow(a, b) if !self.marker => {
                Some([a + self.offset, b + self.offset])
            }
            _ => None,
        }
    }
    fn grab(&self, p: Pt, scale: f32) -> Option<Grab> {
        if let Some([a, b]) = self.handles() {
            // Leave a draggable body between the two grips, even on short lines.
            let radius = (7. * scale).min((a - b).length() / 3.);
            if (p - a).length() <= radius {
                return Some(Grab::Start);
            }
            if (p - b).length() <= radius {
                return Some(Grab::End);
            }
        }
        self.hit(p, 5. * scale).then_some(Grab::Body)
    }
    pub fn hit(&self, point: Pt, slack: f32) -> bool {
        let p = point - self.offset;
        let r = self.size * 0.5 + slack;
        let segment = |a, b| near(p, a, b, r);
        match &self.shape {
            Shape::Number(_) => p.length_squared() <= r * r,
            Shape::Path(pts) => {
                pts.windows(2).any(|s| segment(s[0], s[1]))
                    || (pts.len() == 1 && segment(pts[0], pts[0]))
            }
            Shape::Line(a, b) => segment(*a, *b),
            Shape::Arrow(a, b) => {
                let [c, _, d] = arrow_head(*a, *b, self.size);
                segment(*a, *b) || segment(c, *b) || segment(d, *b)
            }
            Shape::Ellipse(a, b) => {
                let d = p - (*a + *b) * 0.5;
                let x = (a.X - b.X).abs() * 0.5;
                let y = (a.Y - b.Y).abs() * 0.5;
                // Reject points outside the stroke's bounding box before testing the contour.
                if d.X.abs() > x + r || d.Y.abs() > y + r {
                    return false;
                }
                let inside = |rx: f32, ry: f32| (d.X / rx).powi(2) + (d.Y / ry).powi(2) <= 1.;
                inside(x + r, y + r) && (x <= r || y <= r || !inside(x - r, y - r))
            }
            Shape::Rect(a, b) => {
                let c = Pt::new(a.X, b.Y);
                let d = Pt::new(b.X, a.Y);
                segment(*a, c) || segment(c, *b) || segment(*b, d) || segment(d, *a)
            }
            Shape::Text { extent, .. } => {
                p.X >= -slack && p.Y >= -slack && p.X <= extent.X + slack && p.Y <= extent.Y + slack
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Start,
    End,
    Body,
}
struct Gesture {
    before: Vec<Element>,
    start: Pt,
    previous: Pt,
    moving: Option<(usize, Grab)>,
    tool: Tool,
    scale: f32,
    constrained: bool,
    free_marker: Option<Shape>,
}

fn constrained_end(tool: Tool, start: Pt, p: Pt) -> Pt {
    let d = p - start;
    let (x, y) = (d.X.abs(), d.Y.abs());
    let direction = Pt::new(d.X.signum(), d.Y.signum());
    let offset = match tool {
        Tool::Rect | Tool::Ellipse => direction * x.max(y),
        Tool::Arrow | Tool::Line | Tool::Marker => {
            // The diagonal sector starts halfway between the horizontal and 45 degrees.
            if tool != Tool::Marker && x.min(y) >= x.max(y) * std::f32::consts::FRAC_PI_8.tan() {
                direction * ((x + y) * 0.5)
            } else if x >= y {
                Pt::new(d.X, 0.)
            } else {
                Pt::new(0., d.Y)
            }
        }
        _ => d,
    };
    start + offset
}

struct Snapshot {
    items: Vec<Element>,
    last_number: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTurn {
    Previous,
    Next,
    New,
}

// The end of each stack is the nearest page. Switching moves the board including
// its history, never a desktop bitmap or a copy of its strokes.
#[derive(Default)]
pub struct Pages {
    pub current: Board,
    before: Vec<Board>,
    after: Vec<Board>,
}
impl Pages {
    pub fn position(&self) -> (usize, usize) {
        let current = self.before.len() + 1;
        (current, current + self.after.len())
    }
    pub fn has_work(&self) -> bool {
        self.current.has_work() || self.before.iter().chain(&self.after).any(Board::has_work)
    }
    pub fn can_turn(&self, turn: PageTurn) -> bool {
        match turn {
            PageTurn::Previous => !self.before.is_empty(),
            PageTurn::Next => !self.after.is_empty(),
            PageTurn::New => true,
        }
    }
    pub fn turn(&mut self, turn: PageTurn) -> bool {
        let (from, to) = match turn {
            PageTurn::Previous => (&mut self.before, &mut self.after),
            PageTurn::Next => (&mut self.after, &mut self.before),
            PageTurn::New => {
                self.before.push(std::mem::take(&mut self.current));
                self.before.extend(self.after.drain(..).rev());
                return true;
            }
        };
        let Some(next) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.current, next));
        true
    }
}

// Paths and text are shared between snapshots. A drag creates just one undo entry.
#[derive(Default)]
pub struct Board {
    pub items: Vec<Element>,
    pub preview: Option<Element>,
    drag: Option<Gesture>,
    last_number: u32,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}
impl Board {
    pub fn has_work(&self) -> bool {
        !self.items.is_empty()
            || self.can_undo()
            || self.can_redo()
            || self.drag.as_ref().is_some_and(|g| {
                g.tool != Tool::Quick && (!g.before.is_empty() || self.preview.is_some())
            })
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    fn remember(&mut self, before: Vec<Element>) {
        if self.undo.len() >= 64 {
            self.undo.remove(0);
        }
        self.undo.push(Snapshot {
            items: before,
            last_number: self.last_number,
        });
        self.redo.clear();
    }
    fn restore(&mut self, mut state: Snapshot) -> Snapshot {
        std::mem::swap(&mut self.items, &mut state.items);
        std::mem::swap(&mut self.last_number, &mut state.last_number);
        state
    }
    pub fn undo(&mut self) {
        self.cancel();
        if let Some(last) = self.undo.pop() {
            let current = self.restore(last);
            self.redo.push(current);
        }
    }
    pub fn redo(&mut self) {
        self.cancel();
        if let Some(next) = self.redo.pop() {
            let current = self.restore(next);
            self.undo.push(current);
        }
    }
    pub fn clear(&mut self) {
        self.cancel();
        if !self.items.is_empty() || self.last_number != 0 {
            let prev = std::mem::take(&mut self.items);
            self.remember(prev);
            self.last_number = 0;
        }
    }
    pub fn next_number(&self) -> u32 {
        self.last_number.saturating_add(1)
    }
    pub fn reset_numbering(&mut self) {
        self.cancel();
        if self.last_number != 0 {
            self.remember(self.items.clone());
            self.last_number = 0;
        }
    }
    pub fn add_text(&mut self, origin: Pt, text: &str, size: f32, color: u32, extent: Pt) {
        if text.trim().is_empty() {
            return;
        }
        self.remember(self.items.clone());
        self.items.push(Element {
            shape: Shape::Text {
                value: text.into(),
                extent,
            },
            offset: origin,
            color,
            size,
            marker: false,
        });
    }
    pub fn text_at(&self, point: Pt, scale: f32) -> Option<usize> {
        self.items.iter().rposition(|item| {
            matches!(item.shape, Shape::Text { .. }) && item.hit(point, 5. * scale)
        })
    }
    pub fn edit_text(&mut self, index: usize, text: &str, extent: Pt) {
        let Some(Shape::Text { value, .. }) = self.items.get(index).map(|e| &e.shape) else {
            return;
        };
        if text.trim().is_empty() || text == value.as_ref() {
            return;
        }
        self.remember(self.items.clone());
        self.items[index].shape = Shape::Text {
            value: text.into(),
            extent,
        };
    }
    pub fn begin(&mut self, tool: Tool, p: Pt, color: u32, size: f32, scale: f32) {
        self.cancel();
        if tool == Tool::Number {
            self.remember(self.items.clone());
            self.last_number = self.next_number();
            self.items.push(Element {
                shape: Shape::Number(self.last_number),
                offset: p,
                color,
                size,
                marker: false,
            });
            return;
        }
        let before = self.items.clone();
        let mut moving = None;
        match tool {
            Tool::Move => {
                moving = self
                    .items
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(i, item)| item.grab(p, scale).map(|grab| (i, grab)));
                if moving.is_none() {
                    return;
                }
            }
            Tool::Eraser => (),
            Tool::Cursor | Tool::Laser | Tool::Text => return,
            _ => {
                self.preview = Some(Element {
                    shape: match tool {
                        Tool::Arrow => Shape::Arrow(p, p),
                        Tool::Line => Shape::Line(p, p),
                        Tool::Rect => Shape::Rect(p, p),
                        Tool::Ellipse => Shape::Ellipse(p, p),
                        _ => Shape::Path(Rc::new(vec![p])),
                    },
                    offset: Pt::default(),
                    color,
                    size,
                    marker: tool == Tool::Marker,
                });
            }
        }
        self.drag = Some(Gesture {
            before,
            start: p,
            previous: p,
            moving,
            tool,
            scale,
            constrained: false,
            free_marker: None,
        });
        self.update(p);
    }
    pub fn constrain(&mut self, held: bool) {
        let Some(g) = &mut self.drag else { return };
        if g.constrained == held
            || (self.preview.is_none() && !matches!(g.moving, Some((_, Grab::Start | Grab::End))))
        {
            return;
        }
        g.constrained = held;
        let point = g.previous;
        self.update(point);
    }
    pub fn update(&mut self, p: Pt) {
        let Some(g) = &mut self.drag else { return };
        if let Some(el) = &mut self.preview {
            // Keep collecting raw marker points so releasing Shift restores the original stroke.
            if let Some(path) = g.free_marker.take() {
                el.shape = path;
            }
            let endpoint = if g.constrained {
                constrained_end(g.tool, g.start, p)
            } else {
                p
            };
            match &mut el.shape {
                Shape::Line(_, end)
                | Shape::Arrow(_, end)
                | Shape::Rect(_, end)
                | Shape::Ellipse(_, end) => *end = endpoint,
                Shape::Path(pts) if (p - *pts.last().unwrap()).length_squared() > 0.16 => {
                    Rc::make_mut(pts).push(p);
                }
                _ => (),
            }
            if g.tool == Tool::Marker && g.constrained {
                g.free_marker = Some(std::mem::replace(
                    &mut el.shape,
                    Shape::Line(g.start, endpoint),
                ));
            }
        } else if let Some((i, grab)) = g.moving {
            let original = &g.before[i];
            let delta = p - g.start;
            if grab == Grab::Body {
                self.items[i].offset = original.offset + delta;
            } else if let Shape::Line(a, b) | Shape::Arrow(a, b) = original.shape {
                let (fixed, moving) = if grab == Grab::Start { (b, a) } else { (a, b) };
                let mut end = moving + delta;
                if g.constrained && p != g.start {
                    end = constrained_end(Tool::Line, fixed, end);
                }
                if (end - fixed).length() < 2. * g.scale {
                    end = moving;
                }
                let (a, b) = if grab == Grab::Start {
                    (end, fixed)
                } else {
                    (fixed, end)
                };
                self.items[i].shape = match original.shape {
                    Shape::Arrow(..) => Shape::Arrow(a, b),
                    _ => Shape::Line(a, b),
                };
            }
        } else {
            let delta = p - g.previous;
            let steps = ((delta.length() / (5. * g.scale)).ceil() as u32).max(1);
            for step in 1..=steps {
                let sample = g.previous + delta * (step as f32 / steps as f32);
                if let Some(i) = self.items.iter().rposition(|s| s.hit(sample, 7. * g.scale)) {
                    self.items.remove(i);
                }
            }
        }
        g.previous = p;
    }
    pub fn cancel(&mut self) {
        self.preview = None;
        if let Some(g) = self.drag.take() {
            self.items = g.before;
        }
    }
    pub fn finish(&mut self, p: Pt) -> Option<Element> {
        self.update(p);
        let g = self.drag.take()?;
        if let Some(mut el) = self.preview.take() {
            if g.tool == Tool::Quick {
                if (p - g.start).length() < 2. {
                    el.size = 13. * g.scale;
                }
                return Some(el);
            }
            if matches!(el.shape, Shape::Ellipse(a,b) if a.X == b.X || a.Y == b.Y) {
                return None;
            }
            if matches!(
                g.tool,
                Tool::Line | Tool::Arrow | Tool::Rect | Tool::Ellipse
            ) && (p - g.start).length() < 2.
            {
                return None;
            }
            self.items.push(el);
        }
        let moved = g.moving.is_some_and(|(i, _)| {
            self.items[i].offset != g.before[i].offset
                || self.items[i].handles() != g.before[i].handles()
        });
        if self.items.len() != g.before.len() || moved {
            self.remember(g.before);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(x: f32, y: f32) -> Pt {
        Pt::new(x, y)
    }
    fn line(b: &mut Board, t: Tool) {
        b.begin(t, p(100., 100.), 0, 4., 1.);
        b.finish(p(200., 200.));
    }
    #[test]
    fn appending_from_the_middle_preserves_every_page_and_redo() {
        let mut book = Pages::default();
        assert!(!book.turn(PageTurn::Previous));
        for i in 1..=3 {
            if i > 1 {
                book.turn(PageTurn::New);
            }
            book.current.begin(Tool::Number, p(10., 20.), i, 30., 1.);
        }
        book.turn(PageTurn::Previous);
        book.current.undo();
        assert_eq!(book.position(), (2, 3));
        book.turn(PageTurn::New);
        assert_eq!(book.position(), (4, 4));
        assert!(!book.turn(PageTurn::Next) && !book.current.has_work() && book.has_work());
        for i in (1..=3).rev() {
            assert!(book.turn(PageTurn::Previous));
            if i == 2 {
                book.current.redo();
            }
            assert_eq!(book.current.items[0].color, i);
            assert_eq!(book.current.next_number(), 2);
        }
    }

    #[test]
    fn snapping_reacts_to_shift_without_moving_the_pointer() {
        let mut b = Board::default();
        let a = p(100., 100.);
        let end = p(50., 70.);
        b.begin(Tool::Ellipse, a, 0, 4., 1.);
        b.update(end);
        b.constrain(true);
        assert!(
            matches!(b.preview.as_ref().unwrap().shape, Shape::Ellipse(_, q) if q == p(50.,50.))
        );
        b.constrain(false);
        assert!(matches!(b.preview.as_ref().unwrap().shape, Shape::Ellipse(_, q) if q == end));
        b.constrain(true);
        b.finish(end);
        b.undo();
        assert!(b.items.is_empty());
        b.redo();
        assert!(matches!(b.items[0].shape, Shape::Ellipse(_, q) if q == p(50.,50.)));
        assert_eq!(constrained_end(Tool::Rect, a, p(100., 60.)), p(140., 60.));
        assert_eq!(constrained_end(Tool::Arrow, a, end), p(60., 60.));
        assert_eq!(constrained_end(Tool::Line, a, p(98., 60.)), p(100., 60.));
    }
    #[test]
    fn marker_keeps_the_free_path_until_shift_is_committed() {
        let mut b = Board::default();
        b.begin(Tool::Marker, p(0., 0.), 0, 19., 1.);
        b.constrain(true);
        b.update(p(5., 20.));
        b.update(p(100., 80.));
        b.constrain(false);
        assert!(matches!(&b.preview.as_ref().unwrap().shape, Shape::Path(pts) if pts.len()==3));
        b.constrain(true);
        b.finish(p(100., 80.));
        assert!(b.items[0].marker);
        assert!(matches!(b.items[0].shape, Shape::Line(_,q) if q == p(100.,0.)));
    }
    #[test]
    fn straight_line_ignores_intermediate_points_and_empty_clicks() {
        let mut b = Board::default();
        let a = p(120., 40.);
        let end = p(10., 40.);
        b.begin(Tool::Line, a, COLORS[0], 4., 1.);
        b.finish(a);
        assert!(!b.can_undo());
        b.begin(Tool::Line, a, COLORS[0], 4., 1.);
        b.update(p(60., 100.));
        b.finish(end);
        assert!(b.items[0].hit(p(60., 40.), 0.));
        assert!(!b.items[0].hit(p(60., 100.), 0.));
        b.begin(Tool::Eraser, end, 0, 0., 1.);
        b.finish(end);
        assert!(b.items.is_empty());
        b.undo();
        assert!(matches!(b.items[0].shape, Shape::Line(_, _)));
        b.redo();
        assert!(b.items.is_empty());
    }
    #[test]
    fn reversed_ellipse_has_a_selectable_outline_and_empty_center() {
        let mut b = Board::default();
        let start = p(160., 140.);
        b.begin(Tool::Ellipse, start, COLORS[1], 4., 1.5);
        b.update(p(40., 60.));
        assert!(b.preview.as_ref().unwrap().hit(p(100., 60.), 0.));
        b.cancel();
        assert!(!b.can_undo());
        b.begin(Tool::Ellipse, start, COLORS[1], 4., 1.5);
        b.finish(p(40., 60.));
        assert!(!b.items[0].hit(p(100., 100.), 4.));
        b.begin(Tool::Move, p(40., 100.), 0, 0., 1.);
        b.finish(p(70., 100.));
        assert_eq!(b.items[0].offset, p(30., 0.));
        b.begin(Tool::Eraser, p(190., 100.), 0, 0., 1.);
        b.finish(p(190., 100.));
        assert!(b.items.is_empty());
        b.undo();
        assert_eq!(b.items[0].color, COLORS[1]);
        b.redo();
        assert!(b.items.is_empty());
    }
    #[test]
    fn number_undo_redo_and_reset_belong_to_each_board() {
        let mut b = Board::default();
        let other = Board::default();
        for x in [40., 120.] {
            b.begin(Tool::Number, p(x, 50.), COLORS[2], 34., 1.);
        }
        assert!(matches!(b.items[1].shape, Shape::Number(2)));
        assert_eq!(b.items[1].color, COLORS[2]);
        b.undo();
        assert_eq!(b.next_number(), 2);
        b.redo();
        assert_eq!(b.next_number(), 3);
        b.reset_numbering();
        assert_eq!(b.next_number(), 1);
        assert_eq!(b.items.len(), 2);
        b.undo();
        assert_eq!(b.next_number(), 3);
        assert_eq!(other.next_number(), 1);
        b.clear();
        assert_eq!(b.next_number(), 1);
        b.undo();
        assert_eq!(b.next_number(), 3);
    }
    #[test]
    fn moving_and_erasing_never_renumber_existing_stamps() {
        let mut b = Board::default();
        let a = p(40., 50.);
        let end = p(100., 90.);
        b.begin(Tool::Number, a, COLORS[1], 34., 1.);
        b.begin(Tool::Move, a, 0, 4., 1.);
        b.finish(end);
        assert!(b.items[0].hit(end, 0.) && !b.items[0].hit(a, 0.));
        b.begin(Tool::Eraser, end, 0, 4., 1.);
        b.finish(end);
        assert!(b.items.is_empty());
        assert_eq!(b.next_number(), 2);
        b.undo();
        assert!(matches!(b.items[0].shape, Shape::Number(1)));
        b.undo();
        assert!(b.items[0].hit(a, 0.));
        b.redo();
        b.redo();
        assert!(b.items.is_empty() && b.next_number() == 2);
    }
    #[test]
    fn newest_element_moves_and_keeps_shape() {
        let mut b = Board::default();
        line(&mut b, Tool::Pen);
        b.add_text(p(90., 90.), "5만 원 포함\n>= 50000", 26., 0, p(180., 70.));
        b.begin(Tool::Move, p(100., 100.), 0, 4., 1.);
        b.update(p(200., 300.));
        b.finish(p(300., 400.));
        assert_eq!(b.items[0].offset, Pt::default());
        assert!(b.items[1].hit(p(300., 400.), 0.));
        b.undo();
        assert!(b.items[1].hit(p(100., 100.), 0.));
        b.redo();
        assert!(!b.items[1].hit(p(100., 100.), 0.));
    }
    #[test]
    fn endpoint_drag_preserves_other_end_and_uses_one_undo() {
        for tool in [Tool::Line, Tool::Arrow] {
            let mut b = Board::default();
            let a = p(100., 150.);
            let end = p(300., 150.);
            b.begin(tool, a, 1, 4., 1.);
            b.finish(end);
            let delta = p(40., 20.);
            b.begin(Tool::Move, p(200., 150.), 0, 4., 1.);
            b.finish(p(200., 150.) + delta);
            let (a, end) = (a + delta, end + delta);
            assert_eq!(b.items[0].handles(), Some([a, end]));
            let grip = p(2., 1.);
            b.begin(Tool::Move, end + grip, 0, 4., 1.);
            let moved = p(350., 205.);
            b.update(moved + grip);
            b.constrain(true);
            assert_eq!(b.items[0].handles(), Some([a, p(350., 170.)]));
            b.constrain(false);
            assert_eq!(b.items[0].handles(), Some([a, moved]));
            b.finish(moved + grip);
            b.undo();
            assert_eq!(b.items[0].handles(), Some([a, end]));
            b.redo();
            b.begin(Tool::Move, a, 0, 4., 1.);
            b.finish(p(80., 100.));
            assert_eq!(b.items[0].handles(), Some([p(80., 100.), moved]));
            assert_eq!(
                matches!(b.items[0].shape, Shape::Arrow(..)),
                tool == Tool::Arrow
            );
            b.begin(Tool::Move, moved, 0, 4., 1.);
            b.finish(p(80., 100.));
            b.undo();
            assert_eq!(b.items[0].handles(), Some([a, moved]));
        }
    }
    #[test]
    fn endpoint_grips_respect_overlays_and_straight_highlighter_strokes() {
        let mut b = Board::default();
        line(&mut b, Tool::Arrow);
        let start = p(100., 100.);
        b.begin(Tool::Marker, start, 1, 18., 1.);
        b.constrain(true);
        b.finish(p(300., 100.));
        assert_eq!(b.items[1].handles(), None);
        b.begin(Tool::Move, start, 0, 0., 1.);
        b.finish(p(100., 150.));
        assert_eq!(b.items[1].offset, p(0., 50.));
        assert_eq!(b.items[0].handles(), Some([start, p(200., 200.)]));
    }
    #[test]
    fn editing_only_the_top_text_preserves_redo_on_empty_or_unchanged_input() {
        let mut b = Board::default();
        let a = p(120., 40.);
        let extent = p(100., 30.);
        b.add_text(a, "아래", 24., 7, extent);
        b.add_text(a, "위", 36., 8, extent);
        assert_eq!(b.text_at(a, 1.), Some(1));
        b.edit_text(1, "위\n수정", extent * 2.);
        b.undo();
        b.edit_text(1, "위", extent * 2.);
        b.edit_text(1, "  ", extent);
        assert!(b.can_redo());
        b.redo();
        assert!(
            matches!(&b.items[1].shape, Shape::Text{value,extent: size} if &**value=="위\n수정" && *size==extent*2.)
        );
        assert!(matches!(&b.items[0].shape, Shape::Text{value,..} if &**value=="아래"));
    }
    #[test]
    fn undo_is_per_gesture() {
        for tool in [
            Tool::Pen,
            Tool::Marker,
            Tool::Arrow,
            Tool::Rect,
            Tool::Line,
            Tool::Ellipse,
        ] {
            let mut b = Board::default();
            line(&mut b, tool);
            let edge = if tool == Tool::Ellipse {
                p(150., 100.)
            } else {
                p(100., 100.)
            };
            b.begin(Tool::Move, edge, 0, 4., 1.);
            assert!(b.dragging());
            b.update(p(215., 300.));
            b.cancel();
            assert!(b.items[0].hit(edge, 0.));
            b.begin(Tool::Eraser, p(50., 100.), 0, 4., 1.);
            b.finish(p(300., 100.));
            assert!(b.items.is_empty());
            b.undo();
            assert_eq!(b.items.len(), 1);
            b.clear();
            b.undo();
            assert_eq!(b.items.len(), 1);
            line(&mut b, Tool::Arrow);
            assert!(!b.can_redo());
        }
    }
    #[test]
    fn no_history_for_temporary_or_empty_edits() {
        let mut b = Board::default();
        b.add_text(Pt::default(), " \r\n", 26., 0, Pt::default());
        b.begin(Tool::Quick, p(1., 1.), 0, 4., 1.);
        assert!(b.finish(p(1., 1.)).is_some());
        b.begin(Tool::Move, p(100., 100.), 0, 4., 1.);
        assert!(b.items.is_empty() && !b.can_undo() && !b.dragging());
    }
}
