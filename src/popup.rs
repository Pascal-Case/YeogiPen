use super::*;
use crate::{
    capture::Storage,
    native::{show, window},
};
use windows::{
    Win32::{Graphics::Direct2D::Common::D2D_RECT_F, UI::WindowsAndMessaging::DestroyWindow},
    core::w,
};

fn choices(page: Page, mode: Mode, recent: bool) -> Vec<Button> {
    use Page::*;
    match page {
        Tools => vec![
            ToolBtn(Pen),
            ToolBtn(Marker),
            Menu(Highlight),
            Menu(Lines),
            Menu(Shapes),
            Menu(Words),
            ToolBtn(Move),
            ToolBtn(Eraser),
            Magnify,
        ],
        Highlight => vec![ToolBtn(Quick), ToolBtn(Laser), Spotlight, Menu(Light)],
        Lines => vec![ToolBtn(Line), ToolBtn(Arrow), Snap],
        Shapes => vec![ToolBtn(Rect), Fixed(Rect), Fixed(Ellipse), ToolBtn(Ellipse)],
        Words => vec![ToolBtn(Text), ToolBtn(Number), ResetNumber],
        Palette => vec![Color(0), Color(1), Color(2), Color(3), Color(4), Size],
        Camera => {
            let mut v = vec![QuickSave, Folder, PickFolder];
            if recent {
                v.push(Reveal)
            }
            v
        }
        Saved => vec![Reveal, Folder],
        Layout => vec![
            Position(Side::Bottom),
            Position(Side::Left),
            Position(Side::Right),
        ],
        More => vec![
            Menu(Tools),
            Menu(Notebook),
            Menu(Layout),
            Collapse,
            Hide,
            Undo,
            Redo,
            Clear,
            Menu(Confirm),
        ],
        Notebook => vec![
            Turn(PageTurn::Previous),
            Turn(PageTurn::Next),
            Turn(PageTurn::New),
        ],
        Confirm => vec![Menu(Camera), End, Quit],
        Ask(q) if q.zoom() => vec![SaveAndLeave, Discard, Cancel],
        Ask(_) => vec![Cancel, Discard],
        Light => {
            let mut v = vec![SpotShape, SpotSize(1), SpotSize(-1)];
            if mode.spot {
                v.push(LeaveSpot)
            }
            v
        }
        Zoom => vec![ZoomBy(1), ZoomBy(-1), LeaveZoom],
    }
}

const WIDTH: f32 = 334.;
const ROW_H: f32 = 41.;
struct Item {
    button: Button,
    bounds: D2D_RECT_F,
    disabled: bool,
}
impl Item {
    fn new(button: Button, x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            button,
            bounds: rect(x, y, width, height),
            disabled: false,
        }
    }
    fn contains(&self, p: Pt) -> bool {
        let b = self.bounds;
        (b.left..b.right).contains(&p.X) && (b.top..b.bottom).contains(&p.Y)
    }
}

pub struct Popup {
    pub hwnd: HWND,
    pub page: Page,
    pub hover: Option<Button>,
    surface: Surface,
    items: Vec<Item>,
    origin: POINT,
    scale: f32,
}
pub struct View<'a> {
    pub hidden: bool,
    pub has_work: bool,
    pub storage: &'a Storage,
    pub mode: Mode,
    pub side: Side,
    pub tool: Tool,
    pub color: usize,
    pub heavy: bool,
    pub pages: &'a Pages,
}
fn rows(page: Page, mode: Mode, recent: bool) -> (Vec<Item>, f32) {
    let mut items = if matches!(page, Page::Ask(_)) {
        vec![]
    } else {
        vec![Item::new(Close, 257., 6., 70., 36.)]
    };
    let mut y = match page {
        Page::Camera => 273.,
        Page::Notebook => 104.,
        Page::Saved => 90.,
        Page::Confirm | Page::Ask(_) => 85.,
        _ => 48.,
    };
    if page == Page::Camera {
        for (n, b) in [Capture, Copy, SaveArea, CopyArea].into_iter().enumerate() {
            items.push(Item::new(
                b,
                114. + (n % 2) as f32 * 105.,
                76. + (n / 2) as f32 * 60.,
                97.,
                54.,
            ));
        }
    }
    for b in choices(page, mode, recent) {
        items.push(Item::new(b, 9., y, WIDTH - 18., ROW_H - 2.));
        y += ROW_H;
    }
    (items, y + 9.)
}

impl Popup {
    pub fn new(
        owner: HWND,
        page: Page,
        bar: &Toolbar,
        monitor: crate::native::Monitor,
        view: &View<'_>,
    ) -> Result<Self> {
        let (mut items, h) = rows(page, view.mode, view.storage.recent.is_some());
        for item in &mut items {
            let board = &view.pages.current;
            item.disabled = match item.button {
                Undo => !board.can_undo(),
                Redo => !board.can_redo(),
                Clear => board.items.is_empty() && board.next_number() == 1,
                Menu(Page::Notebook) => view.mode.zoom,
                Turn(turn) => view.mode.zoom || !view.pages.can_turn(turn),
                _ => false,
            };
        }
        let work = monitor.work;
        let anchor = bar.attach();
        let s = monitor
            .scale
            .min(
                (work.bottom - work.top - 12) as f32
                    / (h + if bar.side == Side::Bottom { 66. } else { 0. }),
            )
            .min((work.right - work.left - 12) as f32 / WIDTH)
            .max(0.01);
        let size = SIZE {
            cx: (WIDTH * s).ceil() as i32,
            cy: (h * s).ceil() as i32,
        };
        let gap = (8. * s) as i32;
        let pointer = crate::native::mouse().unwrap_or(POINT {
            x: anchor.right,
            y: anchor.top,
        });
        let prompt = matches!(page, Page::Ask(_));
        let (x, y) = if prompt {
            (
                (work.left + work.right - size.cx) / 2,
                (work.top + work.bottom - size.cy) / 2,
            )
        } else if bar.side == Side::Bottom {
            let above = anchor.top - size.cy - gap;
            let below = anchor.bottom + gap;
            let y = if above >= work.top
                || (below + size.cy > work.bottom
                    && anchor.top - work.top > work.bottom - anchor.bottom)
            {
                above
            } else {
                below
            };
            (pointer.x - size.cx / 2, y)
        } else {
            let right = anchor.right + gap;
            (
                if right + size.cx <= work.right
                    && (bar.side == Side::Left || anchor.left - size.cx - gap < work.left)
                {
                    right
                } else {
                    anchor.left - size.cx - gap
                },
                pointer.y - size.cy / 2,
            )
        };
        let origin = POINT {
            x: x.clamp(work.left, (work.right - size.cx).max(work.left)),
            y: y.clamp(work.top, (work.bottom - size.cy).max(work.top)),
        };
        let surface = Surface::new(size)?;
        // A hidden session has no visible owner to receive Escape.
        let hwnd = if prompt {
            window(crate::native::PROMPT_CLASS, None)?
        } else {
            window(w!("YeogiPen.Panel"), Some(owner))?
        };
        let panel = Self {
            hwnd,
            page,
            items,
            surface,
            origin,
            scale: s,
            hover: None,
        };
        panel.paint(view)?;
        show(hwnd, true);
        Ok(panel)
    }
    pub fn hit(&self, p: Pt) -> Option<Button> {
        self.items
            .iter()
            .find(|item| !item.disabled && item.contains(p * (1. / self.scale)))
            .map(|i| i.button)
    }
    pub fn paint(&self, view: &View<'_>) -> Result<()> {
        let s = self.scale;
        self.surface.paint(self.hwnd, self.origin, false, |g| {
            let at = |x, y| Pt::new(x, y) * s;
            let size = g.bitmap.size;
            panel(
                g,
                rect(s, s, size.cx as f32 - 2. * s, size.cy as f32 - 2. * s),
                s,
            );
            let left = |txt: &str, x: f32, y: f32, font: f32| -> Result<()> {
                let w = g.measure(txt, font * s, 1000.)?.X;
                g.label(txt, font * s, at(x, y) + Pt::new(w / 2., 0.))
            };
            let (current, total) = view.pages.position();
            let page_count = format!("필기 페이지  {current}/{total}");
            let title = match self.page {
                Page::Notebook => &page_count,
                Page::Camera => "화면과 필기 캡처",
                Page::Confirm => "필기를 끝낼까요?",
                _ => Menu(self.page).caption().0,
            };
            g.color(MINT, 1.);
            left(title, 17., 25., 16.)?;
            g.color(0xc3d1dd, 1.);
            let short = |path: &std::path::Path| {
                let label = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                if label.chars().count() > 20 {
                    format!(
                        "…{}",
                        label
                            .chars()
                            .skip(label.chars().count() - 19)
                            .collect::<String>()
                    )
                } else {
                    label.into_owned()
                }
            };
            match self.page {
                Page::Notebook => {
                    left("필기만 바뀝니다. 원래 문서나 슬라이드는", 17., 57., 13.)?;
                    left("직접 맞춰 주세요.", 17., 79., 13.)?;
                }
                Page::Camera => {
                    let hint = match self.hover {
                        Some(Capture) if view.storage.quick_save => "현재 화면 PNG 바로 저장",
                        Some(SaveArea) if view.storage.quick_save => "선택 영역 PNG 바로 저장",
                        Some(b @ (Capture | Copy | SaveArea | CopyArea)) => b.caption().0,
                        _ => "도구 막대 제외 · 복사는 파일을 남기지 않습니다.",
                    };
                    left(hint, 17., 55., 12.)?;
                    g.color(FG, 1.);
                    left("현재 화면", 18., 103., 14.)?;
                    left("선택 영역", 18., 163., 14.)?;
                    g.color(0x203146, 1.);
                    g.box_area(rect(12. * s, 199. * s, 310. * s, 66. * s), 8. * s, 0.);
                    g.color(0xc3d1dd, 1.);
                    left("저장 위치", 22., 219., 12.)?;
                    left("기본 이름", 22., 245., 12.)?;
                    g.color(FG, 1.);
                    g.label("여기펜_날짜_시분초.png", 13. * s, at(199., 245.))?;
                    let name = short(&view.storage.folder);
                    let label = if name == "여기펜"
                        && view
                            .storage
                            .folder
                            .parent()
                            .and_then(|p| p.file_name())
                            .is_some_and(|n| n == "Pictures")
                    {
                        "사진  ＼  여기펜".into()
                    } else {
                        name
                    };
                    let width = g.measure(&label, 13. * s, 1000.)?.X;
                    g.label(&label, 13. * s * (210. * s / width).min(1.), at(199., 219.))?;
                }
                Page::Saved => {
                    if let Some(file) = &view.storage.recent {
                        let name = file.file_name().unwrap_or_default().to_string_lossy();
                        let label = if name.chars().count() > 32 {
                            short(file)
                        } else {
                            name.into_owned()
                        };
                        let width = g.measure(&label, 14. * s, 1000.)?.X;
                        g.label(&label, 14. * s * (300. * s / width).min(1.), at(167., 62.))?;
                    }
                }
                Page::Ask(q) if q.zoom() => left("확대 필기가 지워집니다.", 17., 57., 14.)?,
                Page::Confirm if !view.has_work => left("지울 필기가 없습니다.", 17., 57., 14.)?,
                Page::Ask(_) | Page::Confirm => {
                    left("모든 화면의 필기가 지워집니다.", 17., 57., 14.)?
                }
                _ => {}
            }
            for item in &self.items {
                let b = item.button;
                let r = item.bounds;
                let x = (r.left + r.right) / 2.;
                let y = (r.top + r.bottom) / 2.;
                let selected = b == Cancel
                    || b.selected(view.tool, view.mode, view.color)
                    || b == Position(view.side)
                    || b == Size && view.heavy;
                let capture = matches!(b, Capture | SaveArea | Copy | CopyArea);
                let disabled = item.disabled;
                let hover = !disabled && self.hover == Some(b);
                if hover || selected || capture {
                    g.color(
                        if selected {
                            0x1d403f
                        } else if hover {
                            0x30465c
                        } else {
                            0x24374c
                        },
                        1.,
                    );
                    g.box_area(
                        rect(
                            r.left * s,
                            r.top * s,
                            (r.right - r.left) * s,
                            (r.bottom - r.top) * s,
                        ),
                        8. * s,
                        0.,
                    );
                }
                let fg = if disabled {
                    0x8594a8
                } else if selected || hover || b == Close {
                    MINT
                } else if matches!(b, Quit | End | Discard) {
                    0xff928d
                } else {
                    FG
                };
                g.color(fg, 1.);
                let (name, key) = b.caption();
                if b == Close {
                    g.label("×  닫기", 14. * s, at(x, y))?;
                    continue;
                }
                if b == QuickSave {
                    let checked = view.storage.quick_save;
                    g.color(if checked { MINT } else { fg }, 1.);
                    g.box_area(
                        rect(22. * s, (y - 9.) * s, 18. * s, 18. * s),
                        4. * s,
                        if checked { 0. } else { 1.5 * s },
                    );
                    if checked {
                        g.color(0x101a29, 1.);
                        g.line(at(26., y), at(30., y + 4.), 2. * s);
                        g.line(at(30., y + 4.), at(36., y - 4.), 2. * s);
                        g.color(MINT, 1.);
                    }
                    left(name, 54., y, 14.)?;
                    continue;
                }
                if capture {
                    icon(g, at(x, y - 9.), s, if b == Capture { SaveArea } else { b });
                    g.color(0xcbd9e8, 1.);
                    g.label(key, 12. * s, at(x, y + 13.))?;
                    continue;
                }
                let has_icon = matches!(
                    b,
                    ToolBtn(_)
                        | Fixed(_)
                        | Undo
                        | Redo
                        | Clear
                        | Folder
                        | Reveal
                        | Color(_)
                        | Spotlight
                        | Magnify
                );
                if let Color(i) = b {
                    swatch(g, at(31., y), s, i);
                    g.color(fg, 1.)
                } else if has_icon {
                    icon(g, at(31., y), s, b);
                }
                let name = match (self.page, b) {
                    (Page::Ask(Question::Stop), Discard) => "필기 중지",
                    (Page::Ask(Question::Quit), Discard) => "앱 종료",
                    (Page::Ask(Question::Stop | Question::Quit), Cancel)
                        if !view.hidden && view.tool != Cursor =>
                    {
                        "계속 필기"
                    }
                    (Page::Ask(Question::Pause), SaveAndLeave) => "저장하고 일시정지",
                    (Page::Ask(Question::Pause), Discard) => "저장 없이 일시정지",
                    (Page::Ask(Question::MoveScreen), SaveAndLeave) => "저장하고 모니터 이동",
                    (Page::Ask(Question::MoveScreen), Discard) => "저장 없이 모니터 이동",
                    _ => name,
                };
                let name = match b {
                    Menu(Page::Notebook) => &page_count,
                    Reveal if self.page == Page::Camera => "최근 파일을 폴더에서 보기",
                    SpotShape if view.mode.rectangular => "원형으로 변경",
                    SpotShape => "사각형으로 변경",
                    Size if view.heavy => "굵게",
                    Size => "보통",
                    _ => name,
                };
                left(name, if has_icon { 54. } else { 23. }, y, 14.)?;
                if selected && b != Cancel {
                    g.label("✓", 15. * s, at(209., y))?;
                }
                let key = if matches!(b, Menu(_)) { "›" } else { key };
                if !key.is_empty() {
                    g.color(if disabled { 0x8594a8 } else { 0xc3d1dd }, 1.);
                    let width = g.measure(key, 13. * s, 1000.)?.X;
                    g.label(key, 13. * s, at(309., y) - Pt::new(width / 2., 0.))?;
                }
            }
            Ok(())
        })
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_buttons_are_distinct_and_save_is_on_left() {
        let (items, _) = rows(Page::Camera, Mode::default(), true);
        for (point, b) in [
            (Pt::new(170., 100.), Capture),
            (Pt::new(260., 100.), Copy),
            (Pt::new(170., 162.), SaveArea),
            (Pt::new(260., 162.), CopyArea),
            (Pt::new(31., 292.), QuickSave),
            (Pt::new(152., 292.), QuickSave),
            (Pt::new(152., 333.), Folder),
        ] {
            assert_eq!(
                items
                    .iter()
                    .filter(|i| i.contains(point))
                    .map(|i| i.button)
                    .collect::<Vec<_>>(),
                [b]
            );
        }
    }
    #[test]
    fn lines_do_not_leak_into_shapes() {
        let lines = choices(Page::Lines, Mode::default(), false);
        let shapes = choices(Page::Shapes, Mode::default(), false);
        for t in [Line, Arrow] {
            assert!(lines.contains(&ToolBtn(t)) && !shapes.contains(&ToolBtn(t)));
        }
        assert_eq!(shapes.len(), 4);
    }
}
