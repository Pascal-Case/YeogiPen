use crate::{
    board::Pt,
    render::{Surface, rect},
};
use windows::{Win32::Foundation::SIZE, core::Result};

const WIDTH: f32 = 880.;
const HEIGHT: f32 = 556.;
const MINT: u32 = 0x82f2d0;
const INK: u32 = 0xe8f0f9;

const TOOLS: &[(&str, &str)] = &[
    ("P  ·  H", "펜  ·  형광펜"),
    ("A  ·  D", "화살표  ·  직선"),
    ("R  ·  O", "사각형  ·  원형과 타원"),
    ("Shift 유지", "각도·비율 보정, 형광펜 직선"),
    ("T", "텍스트  ·  Enter 확정  ·  Shift+Enter 줄바꿈"),
    ("N  ·  Shift+N", "번호 찍기  ·  다음 번호를 1로"),
    ("M  ·  E", "요소 이동  ·  지우개"),
    ("1  ·  2  ·  3", "빨강  ·  파랑  ·  노랑"),
    ("B", "굵기 전환"),
    ("Ctrl+Z  ·  Ctrl+Y", "실행 취소  ·  다시 실행"),
    ("Delete", "현재 화면 모두 지우기"),
    ("Esc", "작업 취소  ·  확대 해제  ·  필기 종료"),
];
const PRESENT: &[(&str, &str)] = &[
    ("V  ·  Space 유지", "커서  ·  임시 커서"),
    ("Tab", "도구 막대 접기·펼치기"),
    ("L", "레이저  ·  한 번 짚기 우클릭"),
    ("S", "스포트라이트  ·  우클릭 모양  ·  휠 크기"),
    ("Z", "영역 확대  ·  휠로 배율 조절"),
    ("Ctrl+S", "전체 화면 저장"),
    ("Ctrl+Shift+S", "선택 영역 저장"),
    ("Ctrl+Shift+C", "선택 영역 복사"),
];
const GLOBAL: &[(&str, &str)] = &[
    ("Ctrl+Alt+W", "필기 시작·중지 또는 화면 이동"),
    ("Ctrl+Alt+Q", "한 번 짚기"),
    ("Ctrl+Alt+H", "필기 숨기기·복원"),
];

fn layout(size: SIZE, scale: f32) -> (Pt, f32) {
    let screen = Pt::new(size.cx as f32, size.cy as f32);
    let s = scale
        .min((screen.X - 24.).max(1.) / WIDTH)
        .min((screen.Y - 24.).max(1.) / HEIGHT);
    ((screen - Pt::new(WIDTH, HEIGHT) * s) * 0.5, s)
}

pub fn paint(g: &Surface, scale: f32) -> Result<()> {
    let screen = g.bitmap.size;
    let (origin, s) = layout(screen, scale);
    let at = |x, y| origin + Pt::new(x, y) * s;
    g.color(0x030711, 0.5);
    g.box_area(rect(0., 0., screen.cx as f32, screen.cy as f32), 0., 0.);
    let panel = rect(origin.X, origin.Y, WIDTH * s, HEIGHT * s);
    g.color(0x101a29, 0.98);
    g.box_area(panel, 20. * s, 0.);
    g.color(0x48617a, 1.);
    g.box_area(panel, 20. * s, s);
    g.color(INK, 1.);
    g.label("여기펜 단축키", 23. * s, at(100., 36.))?;
    g.color(MINT, 1.);
    g.label("F1  또는  Esc로 닫기", 14. * s, at(776., 36.))?;
    for (x, y, title, entries) in [
        (24., 78., "필기 도구와 편집", TOOLS),
        (452., 78., "화면 설명과 캡처", PRESENT),
        (452., 366., "다른 앱에서도 쓰는 전역 단축키", GLOBAL),
    ] {
        g.color(0x1d3542, 1.);
        g.box_area(rect(at(x, y).X, at(x, y).Y, 404. * s, 30. * s), 7. * s, 0.);
        g.color(MINT, 1.);
        g.label(title, 14. * s, at(x + 202., y + 15.))?;
        for (index, (keys, action)) in entries.iter().enumerate() {
            let row = y + 48. + index as f32 * 32.;
            g.color(MINT, 1.);
            g.label(keys, 14. * s, at(x + 68., row))?;
            g.color(INK, 1.);
            let font = 14. * s;
            let width = g.measure(action, font, 1000.)?.X;
            g.label(action, font * (260. * s / width).min(1.), at(x + 270., row))?;
        }
    }
    g.color(0x364960, 1.);
    g.line(at(28., 492.), at(852., 492.), s);
    g.color(0xb3c7da, 1.);
    g.label(
        "화살표·사각형 우클릭으로 도형 선택    ·    텍스트 버튼 Shift+클릭으로 번호 찍기",
        14. * s,
        at(440., 522.),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn help_fits_small_and_high_dpi_displays() {
        for (cx, cy, scale) in [
            (800, 600, 1.5),
            (1280, 720, 2.),
            (3840, 2160, 2.),
            (720, 1280, 1.),
        ] {
            let (origin, s) = layout(SIZE { cx, cy }, scale);
            assert!(origin.X >= 10. && origin.Y >= 10.);
            assert!((2. * origin.X + WIDTH * s - cx as f32).abs() < 0.01);
            assert!((2. * origin.Y + HEIGHT * s - cy as f32).abs() < 0.01);
        }
    }
}
