use crate::{
    board::Pt,
    render::{Bitmap, Surface, rect},
};
use std::{
    ffi::OsString,
    fs,
    io::{self, BufWriter, Write},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            SystemInformation::GetLocalTime,
        },
        UI::{Controls::Dialogs::*, Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{Error, HSTRING, PWSTR, Result, w},
};

pub struct Picture {
    size: SIZE,
    rgb: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Destination {
    #[default]
    Png,
    Clipboard,
    Zoom,
}

// Client coordinates are physical pixels on this per-monitor DPI aware window.
#[derive(Default)]
pub struct Selection {
    pub destination: Destination,
    pub drag: Option<(Pt, Pt)>,
}

impl Selection {
    pub fn bounds(&self, size: SIZE) -> Option<RECT> {
        let (a, b) = self.drag?;
        let x = |v: f32| (v as i32).clamp(0, size.cx - 1);
        let y = |v: f32| (v as i32).clamp(0, size.cy - 1);
        let (x1, y1, x2, y2) = (x(a.X), y(a.Y), x(b.X), y(b.Y));
        (x1 != x2 && y1 != y2).then_some(RECT {
            left: x1.min(x2),
            top: y1.min(y2),
            right: x1.max(x2) + 1,
            bottom: y1.max(y2) + 1,
        })
    }

    pub fn paint(&self, g: &Surface, scale: f32) -> Result<()> {
        let size = g.bitmap.size;
        let (w, h) = (size.cx as f32, size.cy as f32);
        g.color(0x091223, 0.42);
        if let Some(r) = self.bounds(size) {
            let (x, y) = (r.left as f32, r.top as f32);
            let (dx, dy) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
            for area in [
                rect(0., 0., w, y),
                rect(0., y + dy, w, h - y - dy),
                rect(0., y, x, dy),
                rect(x + dx, y, w - x - dx, dy),
            ] {
                g.box_area(area, 0., 0.);
            }
            g.color(0x82f2d0, 1.);
            g.box_area(rect(x, y, dx, dy), 0., 2. * scale);
        } else {
            g.box_area(rect(0., 0., w, h), 0., 0.);
            let p = Pt::new(w / 2., h / 2.);
            g.color(0x101a29, 0.98);
            g.box_area(
                rect(
                    p.X - 134. * scale,
                    p.Y - 20. * scale,
                    268. * scale,
                    40. * scale,
                ),
                9. * scale,
                0.,
            );
            g.color(0xffffff, 1.);
            let hint = match self.destination {
                Destination::Png => "저장할 영역을 드래그하세요  ·  Esc 취소",
                Destination::Clipboard => "복사할 영역을 드래그하세요  ·  Esc 취소",
                Destination::Zoom => "확대할 영역을 드래그하세요  ·  Esc 취소",
            };
            g.label(hint, 14. * scale, p)?;
        }
        Ok(())
    }
}

fn compose(background: &[u8], ink: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity(background.len() / 4 * 3);
    for (bg, fg) in background
        .as_chunks::<4>()
        .0
        .iter()
        .zip(ink.as_chunks::<4>().0)
    {
        // BGRA from Direct2D is premultiplied. Alpha 1 is solely for pointer input.
        if fg[3] <= 1 {
            data.extend_from_slice(&[bg[2], bg[1], bg[0]]);
            continue;
        }
        let remaining = 255 - fg[3] as u16;
        for i in [2, 1, 0] {
            data.push(fg[i].saturating_add(((bg[i] as u16 * remaining + 127) / 255) as u8));
        }
    }
    data
}

impl Picture {
    pub fn from_opaque_layer(layer: &Bitmap) -> Self {
        let rgb = layer
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[b, g, r, _]| [r, g, b])
            .collect();
        Self {
            size: layer.size,
            rgb,
        }
    }

    pub fn zoom(&self, surface: &Surface) -> Result<crate::render::Zoom> {
        crate::render::Zoom::new(surface, self.size, &self.rgb)
    }

    // CF_DIB uses a 40-byte BITMAPINFOHEADER followed by bottom-up, DWORD-aligned BGR rows.
    fn dib(&self) -> Vec<u8> {
        let width = self.size.cx as usize * 3;
        let stride = width.next_multiple_of(4);
        let mut bytes = vec![0; 40 + stride * self.size.cy as usize];
        bytes[0..4].copy_from_slice(&40u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.size.cx.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.size.cy.to_le_bytes());
        bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
        bytes[14..16].copy_from_slice(&24u16.to_le_bytes());
        for (src, dst) in self
            .rgb
            .chunks_exact(width)
            .rev()
            .zip(bytes[40..].chunks_exact_mut(stride))
        {
            for (&[r, g, b], pixel) in src
                .as_chunks::<3>()
                .0
                .iter()
                .zip(dst.as_chunks_mut::<3>().0)
            {
                *pixel = [b, g, r];
            }
        }
        bytes
    }

    pub fn copy_to_clipboard(&self, owner: HWND) -> Result<()> {
        const CF_DIB: u32 = 8;
        let data = self.dib();
        unsafe {
            let mem = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
            let result = (|| {
                let dest = GlobalLock(mem);
                if dest.is_null() {
                    return Err(Error::from_thread());
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), dest.cast::<u8>(), data.len());
                let _ = GlobalUnlock(mem);
                OpenClipboard(Some(owner))?;
                let transfer =
                    EmptyClipboard().and_then(|_| SetClipboardData(CF_DIB, Some(HANDLE(mem.0))));
                let _ = CloseClipboard();
                transfer.map(|_| ())
            })();
            // Ownership passes to Windows only after a successful SetClipboardData.
            if result.is_err() {
                let _ = GlobalFree(Some(mem));
            }
            result
        }
    }
    pub fn crop(mut self, region: RECT) -> Self {
        let width = (region.right - region.left) as usize;
        let height = (region.bottom - region.top) as usize;
        for row in 0..height {
            let start =
                ((region.top as usize + row) * self.size.cx as usize + region.left as usize) * 3;
            self.rgb
                .copy_within(start..start + width * 3, row * width * 3);
        }
        self.rgb.truncate(width * height * 3);
        self.size = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
        self
    }
    pub fn grab(origin: POINT, ink: &Bitmap) -> Result<Self> {
        let size = ink.size;
        let screen = Bitmap::new(size)?;
        unsafe {
            DwmFlush()?;
            let source = GetDC(None);
            if source.is_invalid() {
                return Err(Error::from_thread());
            }
            let result = BitBlt(
                screen.dc,
                0,
                0,
                size.cx,
                size.cy,
                Some(source),
                origin.x,
                origin.y,
                SRCCOPY | CAPTUREBLT,
            );
            ReleaseDC(None, source);
            result?;
            GdiFlush().ok()?;
        }
        Ok(Self {
            size,
            rgb: compose(screen.pixels(), ink.pixels()),
        })
    }
    fn encode(&self, file: fs::File) -> io::Result<()> {
        let mut buf = BufWriter::new(file);
        let mut encoder = png::Encoder::new(&mut buf, self.size.cx as u32, self.size.cy as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut out = encoder.write_header()?;
        out.write_image_data(&self.rgb)?;
        out.finish()?;
        buf.flush()
    }
    fn save(&self, path: &Path) -> io::Result<()> {
        // Keep an existing file intact until encoding and flushing have succeeded.
        let tmp = path.with_file_name(format!(".yeogipen-{}.tmp", std::process::id()));
        let file = fs::File::create_new(&tmp)?;
        let result = self.encode(file).and_then(|()| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
    fn save_new(&self, folder: &Path, stem: &str) -> io::Result<PathBuf> {
        let mut path = folder.join(format!("{stem}.png"));
        let mut n = 1u64;
        loop {
            // Claim the name atomically, including when two saves share a timestamp.
            match fs::File::create_new(&path) {
                Ok(file) => {
                    if let Err(err) = self.encode(file) {
                        let _ = fs::remove_file(&path);
                        return Err(err);
                    }
                    return Ok(path);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    n += 1;
                    path = folder.join(format!("{stem}_{n}.png"));
                }
                Err(e) => return Err(e),
            }
        }
    }
}

fn take_path(ptr: PWSTR) -> PathBuf {
    unsafe {
        let path = OsString::from_wide(ptr.as_wide());
        CoTaskMemFree(Some(ptr.0.cast()));
        path.into()
    }
}
fn known(id: &windows::core::GUID) -> Option<PathBuf> {
    unsafe {
        SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)
            .ok()
            .map(take_path)
    }
}

pub struct Storage {
    pub folder: PathBuf,
    pub recent: Option<PathBuf>,
    pub quick_save: bool,
    config: Option<PathBuf>,
}
impl Storage {
    pub fn load() -> Self {
        let config = known(&FOLDERID_LocalAppData).map(|p| p.join("YeogiPen").join("capture.txt"));
        Self::read(config)
    }
    pub(crate) fn read(config: Option<PathBuf>) -> Self {
        let saved = config
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .unwrap_or_default();
        let mut lines = saved.lines();
        let folder = lines
            .next()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                known(&FOLDERID_Pictures)
                    .unwrap_or_else(|| {
                        PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
                            .join("Pictures")
                    })
                    .join("여기펜")
            });
        let recent = lines.next().map(PathBuf::from).filter(|p| p.is_absolute());
        Self {
            folder,
            recent,
            quick_save: lines.next() == Some("quick_save=1"),
            config,
        }
    }
    pub fn remember(&mut self, path: PathBuf, saved: bool) -> io::Result<()> {
        if saved {
            if let Some(parent) = path.parent() {
                self.folder = parent.to_owned();
            }
            self.recent = Some(path);
        } else {
            self.folder = path;
        }
        self.persist()
    }
    pub fn toggle_quick_save(&mut self) -> io::Result<()> {
        self.quick_save = !self.quick_save;
        if let Err(e) = self.persist() {
            self.quick_save = !self.quick_save;
            return Err(e);
        }
        Ok(())
    }
    fn persist(&self) -> io::Result<()> {
        if let Some(file) = &self.config {
            fs::create_dir_all(file.parent().unwrap())?;
            let recent = self.recent.as_deref().unwrap_or(Path::new(""));
            fs::write(
                file,
                format!(
                    "{}\n{}\nquick_save={}",
                    self.folder.display(),
                    recent.display(),
                    u8::from(self.quick_save)
                ),
            )?;
        }
        Ok(())
    }
    pub fn pick_folder(&mut self, owner: HWND) -> Result<()> {
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(
                dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
            )?;
            dialog.SetTitle(w!("여기펜 캡처 저장 위치"))?;
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                &HSTRING::from(self.folder.as_os_str()),
                None,
            ) {
                dialog.SetFolder(&item)?;
            }
            if let Err(err) = dialog.Show(Some(owner)) {
                if err.code() == ERROR_CANCELLED.to_hresult() {
                    return Ok(());
                }
                return Err(err);
            }
            let path = take_path(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?);
            self.remember(path, false)
                .map_err(|e| Error::new(E_FAIL, e.to_string()))
        }
    }
    pub fn open(&self, reveal: bool) -> Result<()> {
        let path = if reveal {
            self.recent
                .as_ref()
                .filter(|p| p.is_file())
                .ok_or_else(|| {
                    Error::new(E_FAIL, "최근 저장한 파일이 이동되었거나 삭제되었습니다.")
                })?
        } else {
            self.prepare()?;
            &self.folder
        };
        unsafe {
            let name = HSTRING::from(path.as_os_str());
            if reveal {
                let pidl = ILCreateFromPathW(&name);
                if pidl.is_null() {
                    return Err(Error::new(E_FAIL, "파일 위치를 찾지 못했습니다."));
                }
                let result = SHOpenFolderAndSelectItems(pidl, None, 0);
                CoTaskMemFree(Some(pidl.cast()));
                result
            } else {
                let status = ShellExecuteW(None, w!("open"), &name, None, None, SW_SHOWNORMAL);
                if status.0 as isize <= 32 {
                    return Err(Error::new(E_FAIL, "저장 폴더를 열 수 없습니다."));
                }
                Ok(())
            }
        }
    }
    fn prepare(&self) -> Result<()> {
        fs::create_dir_all(&self.folder)
            .map_err(|e| Error::new(E_FAIL, format!("저장 위치를 변경해 주세요.\n{e}")))
    }
    pub fn save_png(&self, owner: HWND, picture: &Picture) -> Result<Option<PathBuf>> {
        self.prepare()?;
        let t = unsafe { GetLocalTime() };
        let stem = format!(
            "여기펜_{:04}-{:02}-{:02}_{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        let saved = if self.quick_save {
            picture.save_new(&self.folder, &stem)
        } else if let Some(path) = self.choose_path(owner, &stem)? {
            picture.save(&path).map(|()| path)
        } else {
            return Ok(None);
        };
        saved
            .map(Some)
            .map_err(|e| Error::new(E_FAIL, format!("PNG를 저장할 수 없습니다.\n{e}")))
    }
    fn choose_path(&self, owner: HWND, stem: &str) -> Result<Option<PathBuf>> {
        let folder = HSTRING::from(self.folder.as_os_str());
        let mut name = vec![0u16; 32768];
        for (slot, c) in name.iter_mut().zip(format!("{stem}.png").encode_utf16()) {
            *slot = c;
        }
        let mut dialog = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: w!("PNG 이미지 (*.png)\0*.png\0"),
            lpstrInitialDir: windows::core::PCWSTR(folder.as_ptr()),
            lpstrFile: PWSTR(name.as_mut_ptr()),
            nMaxFile: name.len() as u32,
            lpstrDefExt: w!("png"),
            lpstrTitle: w!("화면과 필기 저장"),
            Flags: OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_EXPLORER,
            ..Default::default()
        };
        unsafe {
            if !GetSaveFileNameW(&mut dialog).as_bool() {
                if CommDlgExtendedError().0 == 0 {
                    return Ok(None);
                }
                return Err(Error::new(E_FAIL, "저장 창을 열 수 없습니다."));
            }
        }
        let end = name.iter().position(|v| *v == 0).unwrap_or(name.len());
        let path = PathBuf::from(OsString::from_wide(&name[..end]));
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            return Err(Error::new(E_INVALIDARG, "파일 이름을 .png로 끝내 주세요."));
        }
        Ok(Some(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    #[test]
    fn clipboard_dib_has_padded_bottom_up_bgr_rows() {
        let image = Picture {
            size: SIZE { cx: 2, cy: 2 },
            rgb: (1..=12).collect(),
        };
        let bytes = image.dib();
        assert_eq!(
            &bytes[..16],
            &[40, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 1, 0, 24, 0]
        );
        assert_eq!(
            &bytes[40..],
            &[9, 8, 7, 12, 11, 10, 0, 0, 3, 2, 1, 6, 5, 4, 0, 0]
        );
    }

    #[test]
    fn zoom_copy_includes_the_frozen_pixels_and_new_ink() -> Result<()> {
        let hwnd = crate::native::window(w!("YeogiPen.TestZoomCopy"), None)?;
        let g = Surface::new(SIZE { cx: 80, cy: 80 })?;
        let source = Picture {
            size: SIZE { cx: 2, cy: 2 },
            rgb: [0, 0, 255].repeat(4),
        };
        let zoom = source.zoom(&g)?;
        g.paint(hwnd, POINT::default(), true, |surface| {
            zoom.paint(surface);
            surface.color(0xff0000, 1.);
            surface.disk(Pt::new(40., 40.), 10.);
            Ok(())
        })?;
        let shot = Picture::from_opaque_layer(&g.bitmap);
        assert_eq!(&shot.rgb[..3], &[0, 0, 255]);
        let marked = shot.crop(RECT {
            left: 39,
            top: 39,
            right: 41,
            bottom: 41,
        });
        assert_eq!(marked.rgb, [255, 0, 0].repeat(4));
        assert_eq!(&marked.dib()[40..43], &[0, 0, 255]);
        unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd)? };
        Ok(())
    }

    #[test]
    fn reverse_selection_clips_to_pixels_and_keeps_the_last_row() {
        let size = SIZE { cx: 4, cy: 3 };
        let mut selection = Selection {
            destination: Destination::Png,
            drag: Some((Pt::new(8., 6.), Pt::new(2., 1.))),
        };
        let r = selection.bounds(size).unwrap();
        assert_eq!(
            r,
            RECT {
                left: 2,
                top: 1,
                right: 4,
                bottom: 3
            }
        );
        let shot = Picture {
            size,
            rgb: (0..36).collect(),
        }
        .crop(r);
        assert_eq!(shot.size, SIZE { cx: 2, cy: 2 });
        assert_eq!(shot.rgb, [18, 19, 20, 21, 22, 23, 30, 31, 32, 33, 34, 35]);
        selection.drag = Some((Pt::new(-30., -10.), Pt::new(3., 2.)));
        assert_eq!(
            selection.bounds(size).unwrap(),
            RECT {
                left: 0,
                top: 0,
                right: 4,
                bottom: 3
            }
        );
        selection.drag = Some((Pt::new(1., 1.), Pt::new(1., 1.)));
        assert!(selection.bounds(size).is_none());
    }

    #[test]
    fn changing_folders_preserves_the_previous_saved_file() -> io::Result<()> {
        let temp = std::env::temp_dir();
        let file = temp.join(format!(
            "yeogipen-{}-{}.txt",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let png = temp.join("여기펜").join("화면 1.png");
        let mut storage = Storage {
            config: Some(file.clone()),
            folder: temp.clone(),
            recent: None,
            quick_save: false,
        };
        storage.remember(png.clone(), true)?;
        assert_eq!(
            Storage::read(Some(file.clone())).folder,
            png.parent().unwrap()
        );
        storage.remember(temp.clone(), false)?;
        let restored = Storage::read(Some(file.clone()));
        fs::remove_file(file)?;
        assert_eq!(restored.folder, temp);
        assert_eq!(restored.recent, Some(png));
        Ok(())
    }
    #[test]
    fn quick_save_preserves_existing_names_and_removes_failed_writes() -> io::Result<()> {
        let folder = std::env::temp_dir().join(format!(
            "여기펜-바로저장-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&folder)?;
        let stem = "여기펜_2026-12-13_121314";
        let original = folder.join(format!("{stem}.png"));
        fs::write(&original, b"keep")?;
        let mut shot = Picture {
            size: SIZE { cx: 1, cy: 1 },
            rgb: vec![1, 2, 3],
        };
        let second = shot.save_new(&folder, stem)?;
        let third = shot.save_new(&folder, stem)?;
        assert_eq!(second, folder.join(format!("{stem}_2.png")));
        assert_eq!(third, folder.join(format!("{stem}_3.png")));
        shot.rgb.clear();
        assert!(shot.save_new(&folder, stem).is_err());
        assert_eq!(fs::read(&original)?, b"keep");
        assert_eq!(fs::read_dir(&folder)?.count(), 3);
        for path in [original, second, third] {
            fs::remove_file(path)?;
        }
        fs::remove_dir(folder)
    }
    #[test]
    fn save_png_to_unicode_path_and_replace_only_on_success() {
        let path = std::env::temp_dir().join(format!(
            "여기펜-test-{}-{}.png",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut shot = Picture {
            size: SIZE { cx: 2, cy: 1 },
            rgb: vec![1, 2, 3, 4, 5, 6],
        };
        shot.save(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        shot.rgb.clear();
        assert!(shot.save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        shot.rgb = vec![7, 8, 9, 10, 11, 12];
        shot.save(&path).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(fs::read(&path).unwrap()))
            .read_info()
            .unwrap();
        let mut data = [0; 6];
        let frame = reader.next_frame(&mut data).unwrap();
        assert_eq!((frame.width, frame.height), (2, 1));
        assert_eq!(data.as_slice(), shot.rgb);
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn blends_premultiplied_ink_and_preserves_transparent_pixels() {
        let bg = [255, 240, 80, 0].repeat(3);
        let fg = [0, 0, 0, 1, 0, 0, 255, 255, 0, 128, 0, 128];
        assert_eq!(compose(&bg, &fg), [80, 240, 255, 255, 0, 0, 40, 248, 127]);
    }
}
