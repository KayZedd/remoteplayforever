//! A game's own icon, taken from its executable and kept as a PNG the window can show.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};

/// Edge of the extracted icon in pixels; Windows scales down when the file has no such size.
const SIZE: i32 = 256;

/// The icon of `exe` as a PNG in `cache_dir`, extracting it on first use.
/// `None` when the file is missing or has no colour icon.
pub fn cached(exe: &Path, cache_dir: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(exe).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let file = cache_dir.join(cache_name(exe, modified, meta.len()));
    if file.is_file() {
        return Some(file);
    }
    let png = extract_png(exe)?;
    std::fs::create_dir_all(cache_dir).ok()?;
    // Written whole under another name first, so a half-written file is never shown.
    let partial = file.with_extension("tmp");
    std::fs::write(&partial, png).ok()?;
    std::fs::rename(&partial, &file).ok()?;
    Some(file)
}

/// One file per path and build of the executable: a game update brings its new icon.
fn cache_name(exe: &Path, modified: u64, len: u64) -> String {
    let mut hash = crc32fast::Hasher::new();
    hash.update(exe.to_string_lossy().to_lowercase().as_bytes());
    hash.update(&modified.to_le_bytes());
    hash.update(&len.to_le_bytes());
    format!("{:08x}.png", hash.finalize())
}

fn extract_png(exe: &Path) -> Option<Vec<u8>> {
    let wide: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut icon: HICON = std::ptr::null_mut();
    // SAFETY: `wide` is NUL-terminated and outlives the call; room for exactly one icon.
    let found = unsafe {
        PrivateExtractIconsW(
            wide.as_ptr(),
            0,
            SIZE,
            SIZE,
            &mut icon,
            std::ptr::null_mut(),
            1,
            0,
        )
    };
    if found == 0 || found == u32::MAX || icon.is_null() {
        return None;
    }
    // SAFETY: `icon` is a valid icon handle owned here and destroyed right after.
    let pixels = unsafe {
        let pixels = icon_rgba(icon);
        DestroyIcon(icon);
        pixels
    }?;
    encode_png(&pixels)
}

/// Width, height and RGBA rows, top row first.
struct Pixels {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// # Safety
/// `icon` must be a valid icon handle.
unsafe fn icon_rgba(icon: HICON) -> Option<Pixels> {
    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(icon, &mut info) } == 0 {
        return None;
    }
    let result = unsafe { read_icon_bitmaps(info.hbmColor, info.hbmMask) };
    unsafe {
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
    }
    result
}

/// # Safety
/// Both handles must be valid bitmaps or null.
unsafe fn read_icon_bitmaps(color: HBITMAP, mask: HBITMAP) -> Option<Pixels> {
    if color.is_null() {
        // A monochrome icon; the generated cover looks better than a black and white one.
        return None;
    }
    let mut bitmap: BITMAP = unsafe { std::mem::zeroed() };
    let got = unsafe {
        GetObjectW(
            color,
            std::mem::size_of::<BITMAP>() as i32,
            (&raw mut bitmap).cast(),
        )
    };
    let (width, height) = (bitmap.bmWidth, bitmap.bmHeight);
    if got == 0 || !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
        return None;
    }
    let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
    if dc.is_null() {
        return None;
    }
    let read = |bitmap: HBITMAP| -> Option<Vec<u8>> {
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: rows top to bottom.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..unsafe { std::mem::zeroed() }
        };
        let mut buf = vec![0u8; width as usize * height as usize * 4];
        let rows = unsafe {
            GetDIBits(
                dc,
                bitmap,
                0,
                height as u32,
                buf.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        (rows == height).then_some(buf)
    };
    let bgra = read(color);
    let mask = if mask.is_null() { None } else { read(mask) };
    unsafe { DeleteDC(dc) };
    let mut rgba = bgra?;
    to_rgba(&mut rgba, mask.as_deref());
    Some(Pixels {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

/// Turn the icon's BGRA pixels into RGBA. Old icons carry no alpha; their AND mask
/// (black where the icon is drawn) gives it instead.
fn to_rgba(pixels: &mut [u8], mask: Option<&[u8]>) {
    let has_alpha = pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    for (ix, px) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        px.swap(0, 2);
        if !has_alpha {
            let transparent = mask
                .and_then(|m| m.get(ix * 4))
                .is_some_and(|value| *value != 0);
            px[3] = if transparent { 0 } else { 255 };
        }
    }
}

fn encode_png(pixels: &Pixels) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, pixels.width, pixels.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels.rgba).ok()?;
    writer.finish().ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_channels_and_keeps_real_alpha() {
        let mut px = vec![1, 2, 3, 128, 4, 5, 6, 0];
        to_rgba(&mut px, Some(&[255, 255, 255, 0, 0, 0, 0, 0]));
        assert_eq!(px, vec![3, 2, 1, 128, 6, 5, 4, 0]);
    }

    #[test]
    fn icons_without_alpha_take_it_from_the_mask() {
        let mut px = vec![10, 20, 30, 0, 40, 50, 60, 0];
        to_rgba(&mut px, Some(&[0, 0, 0, 0, 255, 255, 255, 0]));
        assert_eq!(px, vec![30, 20, 10, 255, 60, 50, 40, 0]);
        let mut px = vec![10, 20, 30, 0];
        to_rgba(&mut px, None);
        assert_eq!(px, vec![30, 20, 10, 255]);
    }

    #[test]
    fn the_cache_name_changes_with_the_build_but_not_the_letter_case() {
        let a = cache_name(Path::new(r"C:\Games\a.exe"), 100, 5);
        assert_eq!(a, cache_name(Path::new(r"c:\games\A.EXE"), 100, 5));
        assert_ne!(a, cache_name(Path::new(r"C:\Games\a.exe"), 101, 5));
        assert_ne!(a, cache_name(Path::new(r"C:\Games\a.exe"), 100, 6));
        assert!(a.ends_with(".png") && a.len() == 12);
    }

    #[test]
    fn extracts_a_png_from_a_windows_program_and_caches_it() {
        let windir = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\windows".into());
        let exe = Path::new(&windir).join("system32").join("notepad.exe");
        let cache = std::env::temp_dir().join(format!("rpf-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cache);
        let file = cached(&exe, &cache).expect("notepad.exe has an icon");
        let bytes = std::fs::read(&file).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(cached(&exe, &cache), Some(file));
        assert_eq!(cached(&cache.join("missing.exe"), &cache), None);
        std::fs::remove_dir_all(&cache).unwrap();
    }
}
