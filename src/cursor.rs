use crate::{
    board::{Pt, Tool},
    render::Surface,
    toolbar::{Button, icon},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::{CreateBitmap, DeleteObject},
        UI::WindowsAndMessaging::*,
    },
    core::{Error, Result},
};

#[derive(Clone, Copy, PartialEq)]
struct Style {
    tool: Button,
    color: u32,
    heavy: bool,
    side: i32,
}

// A class cursor stays installed after its window is hidden. Detach it before
// releasing the handle, including when the same ink window starts a new session.
pub struct Pointer {
    hwnd: HWND,
    current: Option<Style>,
    custom: Option<HCURSOR>,
}

impl Pointer {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            current: None,
            custom: None,
        }
    }

    pub fn update(&mut self, tool: Button, color: u32, heavy: bool, scale: f32) -> Result<()> {
        let style = Style {
            tool,
            color,
            heavy,
            side: (32. * scale).round().clamp(32., 256.) as i32,
        };
        if self.current == Some(style) {
            return Ok(());
        }
        let system = match tool {
            Button::ToolBtn(Tool::Cursor) => Some(IDC_ARROW),
            Button::ToolBtn(Tool::Move) => Some(IDC_SIZEALL),
            Button::ToolBtn(Tool::Text) => Some(IDC_IBEAM),
            _ => None,
        };
        let custom = if system.is_none() {
            style.create().ok()
        } else {
            None
        };
        // If Windows is low on graphics resources, keep drawing with a crosshair.
        let handle = match custom {
            Some(h) => h,
            None => unsafe { LoadCursorW(None, system.unwrap_or(IDC_CROSS))? },
        };
        unsafe {
            SetClassLongPtrW(self.hwnd, GCLP_HCURSOR, handle.0 as isize);
            if self.custom == Some(GetCursor())
                || crate::native::mouse().is_ok_and(|p| WindowFromPoint(p) == self.hwnd)
            {
                SetCursor(Some(handle));
            }
            if let Some(old) = self.custom {
                let _ = DestroyCursor(old);
            }
        }
        self.custom = custom;
        self.current = Some(style);
        Ok(())
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        if let Some(old) = self.custom.take() {
            unsafe {
                let arrow = LoadCursorW(None, IDC_ARROW).ok();
                SetClassLongPtrW(self.hwnd, GCLP_HCURSOR, arrow.map_or(0, |c| c.0 as isize));
                if GetCursor() == old {
                    SetCursor(arrow);
                }
                let _ = DestroyCursor(old);
            }
        }
    }
}

impl Style {
    fn hotspot(self) -> Pt {
        use Tool::*;
        let (x, y) = match self.tool {
            Button::ToolBtn(Pen | Marker) => (5., 26.),
            Button::ToolBtn(Eraser) => (8., 23.),
            Button::ToolBtn(Quick | Laser) | Button::Spotlight => (16., 16.),
            _ => (7., 7.),
        };
        let s = self.side as f32 / 32.;
        Pt::new((x * s).round(), (y * s).round())
    }

    fn create(self) -> Result<HCURSOR> {
        let side = self.side;
        let surface = Surface::new(SIZE { cx: side, cy: side })?;
        surface.draw(false, |g| {
            self.paint(g);
            Ok(())
        })?;
        let hot = self.hotspot();
        unsafe {
            let mask = CreateBitmap(side, side, 1, 1, None);
            if mask.is_invalid() {
                return Err(Error::from_thread());
            }
            // CreateIconIndirect copies the color bitmap and the monochrome mask.
            let result = surface.bitmap.with_unselected(|color| {
                CreateIconIndirect(&ICONINFO {
                    fIcon: false.into(),
                    xHotspot: hot.X as u32,
                    yHotspot: hot.Y as u32,
                    hbmMask: mask,
                    hbmColor: color,
                })
            });
            let _ = DeleteObject(mask.into());
            result.map(|h| HCURSOR(h.0))
        }
    }

    fn paint(self, g: &Surface) {
        use Tool::*;
        let s = self.side as f32 / 32.;
        let hot = self.hotspot() + Pt::new(0.5, 0.5);
        let at = |x, y| hot + Pt::new(x, y) * s;
        const DARK: u32 = 0x101a29;
        const WHITE: u32 = 0xffffff;
        let dot = |radius: f32, color: u32| {
            g.color(WHITE, 1.);
            g.disk(hot, (radius + 2.) * s);
            g.color(DARK, 1.);
            g.disk(hot, (radius + 1.) * s);
            g.color(color, 1.);
            g.disk(hot, radius * s);
        };
        match self.tool {
            Button::ToolBtn(Pen | Marker) => {
                let marker = self.tool == Button::ToolBtn(Marker);
                let width = if marker { 9. } else { 5. } + if self.heavy { 2. } else { 0. };
                let start = if marker { 7. } else { 5. };
                let end = if marker { 17. } else { 19. };
                for (color, pad) in [(WHITE, 4.), (DARK, 2.), (self.color, 0.)] {
                    g.color(color, 1.);
                    g.line(at(start, -start), at(end, -end), (width + pad) * s);
                    if marker {
                        g.line(at(-1., -2.), at(5., -2.), (3. + pad) * s);
                        g.line(at(2., -3.), at(6., -7.), (4. + pad) * s);
                    } else {
                        g.line(hot, at(5., -5.), (2. + pad) * s);
                    }
                }
                let band = if marker { 9. } else { 16. };
                let d = width * 0.33;
                g.color(
                    if self.color == DARK || self.color == 0 {
                        WHITE
                    } else {
                        DARK
                    },
                    1.,
                );
                g.line(at(band - d, -band - d), at(band + d, -band + d), 1.6 * s);
                if !marker {
                    dot(if self.heavy { 3. } else { 1.6 }, self.color);
                }
            }
            Button::ToolBtn(Eraser) => {
                for (color, stroke) in [(WHITE, 3.), (DARK, 1.4)] {
                    g.color(color, 1.);
                    g.ellipse(hot, 6. * s, 6. * s, stroke * s);
                }
                badge(g, at(13., -13.), s, self.tool);
            }
            Button::ToolBtn(Laser) => {
                dot(4., self.color);
                g.color(WHITE, 1.);
                g.disk(hot, 1.75 * s);
            }
            Button::ToolBtn(Quick) => {
                dot(3., self.color);
                for (color, width) in [(WHITE, 3.6), (DARK, 1.6)] {
                    g.color(color, 1.);
                    g.ellipse(hot, 9. * s, 9. * s, width * s);
                }
            }
            Button::Spotlight => {
                for (color, width) in [(DARK, 3.), (WHITE, 1.5)] {
                    g.color(color, 1.);
                    g.ellipse(hot, 5. * s, 5. * s, width * s);
                }
            }
            _ => {
                for (color, width) in [(WHITE, 3.5), (DARK, 1.5)] {
                    g.color(color, 1.);
                    for sign in [-1., 1.] {
                        g.line(at(sign * 3., 0.), at(sign * 5.5, 0.), width * s);
                        g.line(at(0., sign * 3.), at(0., sign * 5.5), width * s);
                    }
                }
                g.color(
                    if matches!(
                        self.tool,
                        Button::Capture | Button::CopyArea | Button::Magnify
                    ) {
                        DARK
                    } else {
                        self.color
                    },
                    1.,
                );
                g.disk(hot, 1.35 * s);
                badge(g, at(13., 13.), s, self.tool);
            }
        }
    }
}

fn badge(g: &Surface, center: Pt, s: f32, b: Button) {
    g.color(0xffffff, 1.);
    g.disk(center, 10.75 * s);
    g.color(0x101a29, 1.);
    g.disk(center, 9.6 * s);
    g.color(0xffffff, 1.);
    icon(g, center, 0.68 * s, b);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::window;
    use windows::core::w;

    #[test]
    fn native_cursors_keep_their_hotspots_across_scales() -> Result<()> {
        use Tool::*;
        let hwnd = window(w!("YeogiPen.TestToolPointer"), None)?;
        let mut cursor = Pointer::new(hwnd);
        for scale in [1., 1.25, 1.5, 2.] {
            for (tool, x, y) in [
                (Button::ToolBtn(Pen), 5., 26.),
                (Button::ToolBtn(Marker), 5., 26.),
                (Button::ToolBtn(Eraser), 8., 23.),
                (Button::ToolBtn(Quick), 16., 16.),
                (Button::ToolBtn(Laser), 16., 16.),
                (Button::Fixed(Ellipse), 7., 7.),
                (Button::ToolBtn(Arrow), 7., 7.),
                (Button::CopyArea, 7., 7.),
                (Button::Magnify, 7., 7.),
            ] {
                cursor.update(tool, 0xff514b, false, scale)?;
                let handle = cursor.custom.expect("custom cursor");
                let mut info = ICONINFO::default();
                unsafe {
                    GetIconInfo(HICON(handle.0), &mut info)?;
                    let _ = DeleteObject(info.hbmColor.into());
                    let _ = DeleteObject(info.hbmMask.into());
                }
                assert!(!info.fIcon.as_bool());
                assert_eq!(info.xHotspot, (x * scale).round() as u32);
                assert_eq!(info.yHotspot, (y * scale).round() as u32);
                cursor.update(tool, 0xff514b, false, scale)?;
                assert_eq!(cursor.custom, Some(handle));
            }
        }
        cursor.update(Button::ToolBtn(Cursor), 0, false, 1.)?;
        assert!(cursor.custom.is_none());
        drop(cursor);
        unsafe { DestroyWindow(hwnd)? };
        Ok(())
    }
}
