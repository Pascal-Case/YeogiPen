use crate::board::{Element, Pt, Shape, arrow_head};
use std::{ffi::c_void, mem::size_of, ptr::null_mut};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
    },
    core::{Error, Result, w},
};

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn rgba(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let channel = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a,
    }
}

// A top-down 32-bit DIB is shared by Direct2D and UpdateLayeredWindow.
pub struct Bitmap {
    pub size: SIZE,
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut c_void,
}
impl Bitmap {
    pub fn new(size: SIZE) -> Result<Self> {
        if size.cx <= 0 || size.cy <= 0 {
            return Err(Error::new(E_INVALIDARG, "화면 크기를 확인하세요."));
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                let err = Error::from_thread();
                let _ = DeleteObject(bitmap.into());
                return Err(err);
            }
            let old = SelectObject(dc, bitmap.into());
            let result = Self {
                size,
                dc,
                bitmap,
                old,
                pixels,
            };
            if old.is_invalid() {
                return Err(Error::from_thread());
            }
            Ok(result)
        }
    }
    pub fn with_unselected<T>(&self, copy: impl FnOnce(HBITMAP) -> Result<T>) -> Result<T> {
        unsafe {
            let previous = SelectObject(self.dc, self.old);
            if previous.is_invalid() {
                return Err(Error::from_thread());
            }
            let result = copy(self.bitmap);
            SelectObject(self.dc, previous);
            result
        }
    }
    pub fn pixels(&self) -> &[u8] {
        // The DIB has one tightly packed BGRA row per physical monitor row.
        // We read it only after EndDraw or GdiFlush, on the window thread.
        unsafe {
            std::slice::from_raw_parts(
                self.pixels.cast(),
                self.size.cx as usize * self.size.cy as usize * 4,
            )
        }
    }
    pub fn present(&self, hwnd: HWND, origin: POINT) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            BlendFlags: 0,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&origin),
                Some(&self.size),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

// The selected pixels live on the render target only while the frozen view is active.
pub struct Zoom {
    image: ID2D1Bitmap,
    size: Pt,
    viewport: Pt,
    pub origin: Pt,
    pub factor: f32,
}

impl Zoom {
    pub fn new(surface: &Surface, size: SIZE, rgb: &[u8]) -> Result<Self> {
        let (width, height) = (size.cx as u32, size.cy as u32);
        if width == 0 || height == 0 || rgb.len() != width as usize * height as usize * 3 {
            return Err(Error::new(E_INVALIDARG, "확대할 영역의 크기를 확인하세요."));
        }
        let pixels: Vec<[u8; 4]> = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[r, g, b]| [b, g, r, 255])
            .collect();
        let image = unsafe {
            surface.target.CreateBitmap(
                D2D_SIZE_U { width, height },
                Some(pixels.as_ptr().cast()),
                width * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                },
            )?
        };
        let screen = surface.bitmap.size;
        let viewport = Pt::new(screen.cx as f32, screen.cy as f32);
        let source = Pt::new(width as f32, height as f32);
        let size = source * (viewport.X / source.X).min(viewport.Y / source.Y);
        Ok(Self {
            image,
            size,
            viewport,
            origin: (viewport - size) * 0.5,
            factor: 1.,
        })
    }
    pub fn wheel(&mut self, steps: f32, anchor: Pt) {
        let new_factor = (self.factor * 1.2_f32.powf(steps)).clamp(1., 8.);
        let desired = anchor - (anchor - self.origin) * (new_factor / self.factor);
        self.factor = new_factor;
        let gap = self.viewport - self.size * self.factor;
        let bounded = |value: f32, gap: f32| {
            if gap >= 0. {
                gap * 0.5
            } else {
                value.clamp(gap, 0.)
            }
        };
        self.origin = Pt::new(bounded(desired.X, gap.X), bounded(desired.Y, gap.Y));
    }
    pub fn to_local(&self, point: Pt) -> Pt {
        (point - self.origin) * self.factor.recip()
    }
    pub fn paint(&self, surface: &Surface) {
        let size = self.size * self.factor;
        let area = rect(self.origin.X, self.origin.Y, size.X, size.Y);
        unsafe {
            surface.target.Clear(Some(&rgba(0x101a29, 1.)));
            surface.target.DrawBitmap(
                &self.image,
                Some(&area),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
}

pub struct Surface {
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    d2d: ID2D1Factory,
    fonts: IDWriteFactory,
    pub bitmap: Bitmap,
}

impl Surface {
    pub fn new(size: SIZE) -> Result<Self> {
        unsafe {
            let bitmap = Bitmap::new(size)?;
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let fonts: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                // Concurrent offscreen tests must also work without a hardware renderer.
                r#type: if cfg!(test) {
                    D2D1_RENDER_TARGET_TYPE_SOFTWARE
                } else {
                    D2D1_RENDER_TARGET_TYPE_DEFAULT
                },
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            })?;
            target.BindDC(
                bitmap.dc,
                &RECT {
                    left: 0,
                    right: size.cx,
                    top: 0,
                    bottom: size.cy,
                },
            )?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&rgba(0, 1.), None)?;
            let round = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.,
                    ..Default::default()
                },
                None,
            )?;
            Ok(Self {
                target,
                brush,
                round,
                d2d,
                fonts,
                bitmap,
            })
        }
    }
    pub fn paint(
        &self,
        hwnd: HWND,
        origin: POINT,
        interactive: bool,
        draw: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<()> {
        self.draw(interactive, draw)?;
        self.bitmap.present(hwnd, origin)
    }
    pub fn draw(&self, interactive: bool, draw: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe {
            self.target.BeginDraw();
            // Completely transparent pixels in a layered window pass clicks to the desktop.
            let alpha = if interactive { 1. / 255. } else { 0. };
            self.target.Clear(Some(&rgba(0, alpha)));
            let result = draw(self);
            self.target.EndDraw(None, None)?;
            result
        }
    }
    pub fn ink_transform(&self, zoom: Option<&Zoom>) {
        let (factor, origin) = zoom.map_or((1., Pt::default()), |view| (view.factor, view.origin));
        unsafe {
            self.target.SetTransform(&windows_numerics::Matrix3x2 {
                M11: factor,
                M22: factor,
                M31: origin.X,
                M32: origin.Y,
                ..Default::default()
            });
        }
    }
    pub fn color(&self, rgb: u32, alpha: f32) {
        unsafe { self.brush.SetColor(&rgba(rgb, alpha)) }
    }
    pub fn disk(&self, p: Pt, r: f32) {
        unsafe {
            self.target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: p,
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
            )
        }
    }
    pub fn ellipse(&self, point: Pt, x: f32, y: f32, size: f32) {
        if x > 0. && y > 0. {
            unsafe {
                self.target.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point,
                        radiusX: x,
                        radiusY: y,
                    },
                    &self.brush,
                    size,
                    &self.round,
                );
            }
        }
    }
    pub fn line(&self, a: Pt, b: Pt, size: f32) {
        unsafe { self.target.DrawLine(a, b, &self.brush, size, &self.round) }
    }
    pub fn box_area(&self, bounds: D2D_RECT_F, r: f32, stroke: f32) {
        let area = D2D1_ROUNDED_RECT {
            rect: bounds,
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            if stroke == 0. {
                self.target.FillRoundedRectangle(&area, &self.brush)
            } else {
                self.target
                    .DrawRoundedRectangle(&area, &self.brush, stroke, &self.round)
            }
        }
    }
    pub fn spotlight(&self, center: Pt, radius: f32, rectangular: bool) -> Result<()> {
        let w = self.bitmap.size.cx as f32;
        let h = self.bitmap.size.cy as f32;
        self.color(0x060d1b, 0.67);
        unsafe {
            // Even-odd fill leaves the original pixels in the aperture untouched.
            let mask = self.d2d.CreatePathGeometry()?;
            let sink = mask.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
            sink.BeginFigure(Pt::default(), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&[Pt::new(w, 0.), Pt::new(w, h), Pt::new(0., h)]);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let r = radius;
            if rectangular {
                let half = r * 0.6;
                sink.BeginFigure(center - Pt::new(r, half), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&[
                    center + Pt::new(r, -half),
                    center + Pt::new(r, half),
                    center + Pt::new(-r, half),
                ]);
            } else {
                sink.BeginFigure(center - Pt::new(r, 0.), D2D1_FIGURE_BEGIN_FILLED);
                for x in [r, -r] {
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: center + Pt::new(x, 0.),
                        size: D2D_SIZE_F {
                            width: r,
                            height: r,
                        },
                        rotationAngle: 0.,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                }
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            self.target.FillGeometry(&mask, &self.brush, None);
        }
        Ok(())
    }
    fn path(&self, pts: &[Pt], offset: Pt, size: f32) -> Result<()> {
        if pts.len() == 1 {
            self.disk(pts[0] + offset, size * 0.5);
            return Ok(());
        }
        unsafe {
            // Stroke the entire path at once so highlighter segments do not darken at joins.
            let geo = self.d2d.CreatePathGeometry()?;
            let sink = geo.Open()?;
            sink.BeginFigure(pts[0] + offset, D2D1_FIGURE_BEGIN_HOLLOW);
            if offset == Pt::default() {
                sink.AddLines(&pts[1..])
            } else {
                for p in &pts[1..] {
                    sink.AddLine(*p + offset);
                }
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            self.target
                .DrawGeometry(&geo, &self.brush, size, &self.round);
        }
        Ok(())
    }
    fn layout(&self, text: &str, size: f32, limit: f32) -> Result<IDWriteTextLayout> {
        unsafe {
            let fmt = self.fonts.CreateTextFormat(
                w!("Malgun Gothic"),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("ko-KR"),
            )?;
            self.fonts.CreateTextLayout(
                &text.encode_utf16().collect::<Vec<_>>(),
                &fmt,
                limit,
                65535.,
            )
        }
    }
    pub fn measure(&self, text: &str, size: f32, limit: f32) -> Result<Pt> {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            self.layout(text, size, limit)?.GetMetrics(&mut metrics)?;
        }
        Ok(Pt::new(
            metrics.width.ceil().min(limit),
            metrics.height.ceil(),
        ))
    }
    pub fn label(&self, text: &str, size: f32, center: Pt) -> Result<()> {
        let layout = self.layout(text, size, 1000.)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.GetMetrics(&mut metrics)?;
            let off = Pt::new(metrics.width, metrics.height) * 0.5;
            self.target.DrawTextLayout(
                center - off,
                &layout,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }
    pub fn number(&self, center: Pt, diameter: f32, color: u32, number: u32) -> Result<()> {
        let contrast = if color == 0 { 0xffffff } else { 0x101a29 };
        let label = number.to_string();
        let font = diameter * 0.58;
        let width = self.measure(&label, font, 1000.)?.X;
        self.color(contrast, 1.);
        self.disk(center, diameter * 0.5);
        self.color(color, 1.);
        self.disk(center, diameter * 0.45);
        self.color(contrast, 1.);
        self.label(&label, font * (diameter * 0.74 / width).min(1.), center)
    }
    pub fn handles(&self, [start, end]: [Pt; 2], scale: f32) {
        let radius = (5.5 * scale).min((start - end).length() / 3.);
        for p in [start, end] {
            self.color(0x101a29, 1.);
            self.disk(p, radius);
            self.color(0x82f2d0, 1.);
            self.disk(p, radius * 0.68);
        }
    }
    pub fn element(&self, el: &Element, opacity: f32) -> Result<()> {
        let o = el.offset;
        let size = el.size;
        self.color(el.color, opacity * if el.marker { 0.36 } else { 1. });
        match &el.shape {
            Shape::Path(pts) => self.path(pts, o, size)?,
            Shape::Line(a, b) => self.line(*a + o, *b + o, size),
            Shape::Arrow(a, b) => {
                self.line(*a + o, *b + o, size);
                self.path(&arrow_head(*a, *b, size), o, size)?;
            }
            Shape::Ellipse(a, b) => self.ellipse(
                (*a + *b) * 0.5 + o,
                (b.X - a.X).abs() * 0.5,
                (b.Y - a.Y).abs() * 0.5,
                size,
            ),
            Shape::Rect(a, b) => self.box_area(
                rect(
                    a.X.min(b.X) + o.X,
                    a.Y.min(b.Y) + o.Y,
                    (b.X - a.X).abs(),
                    (b.Y - a.Y).abs(),
                ),
                1.,
                size,
            ),
            Shape::Number(n) => self.number(o, size, el.color, *n)?,
            Shape::Text { value, extent } => {
                let gap = (size * 0.24).round();
                let bg = rect(
                    o.X - gap,
                    o.Y - gap * 0.5,
                    extent.X + gap * 2.,
                    extent.Y + gap,
                );
                self.color(
                    if el.color == 0 { 0xffffff } else { 0x101a27 },
                    0.94 * opacity,
                );
                self.box_area(bg, gap, 0.);
                self.color(el.color, opacity);
                let layout = self.layout(value, size, extent.X + 0.5)?;
                unsafe {
                    self.target.DrawTextLayout(
                        o,
                        &layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }
        }
        Ok(())
    }
}
