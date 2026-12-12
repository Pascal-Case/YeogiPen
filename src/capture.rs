use crate::render::Bitmap;
use std::{
    ffi::OsString,
    fs,
    io::{self, BufWriter, Write},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::DwmFlush, Gdi::*},
        UI::Controls::Dialogs::*,
    },
    core::{Error, PWSTR, Result, w},
};

pub struct Picture {
    size: SIZE,
    rgb: Vec<u8>,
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
    pub fn save(&self, path: &Path) -> io::Result<()> {
        // Keep an existing file intact until encoding and flushing have succeeded.
        let tmp = path.with_file_name(format!(".yeogipen-{}.tmp", std::process::id()));
        let file = fs::File::create_new(&tmp)?;
        let result = (|| {
            let mut buf = BufWriter::new(file);
            let mut encoder = png::Encoder::new(&mut buf, self.size.cx as u32, self.size.cy as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut out = encoder.write_header()?;
            out.write_image_data(&self.rgb)?;
            out.finish()?;
            buf.flush()?;
            drop(buf);
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

pub fn choose_path(owner: HWND) -> Result<Option<PathBuf>> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut name = vec![0u16; 32768];
    for (slot, c) in name
        .iter_mut()
        .zip(format!("여기펜-{stamp}.png").encode_utf16())
    {
        *slot = c;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: w!("PNG 이미지 (*.png)\0*.png\0"),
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

#[cfg(test)]
mod tests {
    use super::*;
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
