//! An executable's icon as straight (non-premultiplied) RGBA pixels, ready to encode as PNG (BB-TOOL-01).
//!
//! Caching, hashing and encoding stay with the caller, as in `IconExtractorService`.

use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, HDC,
    HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{ExtractIconExW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::PCWSTR;

use crate::Error;
use crate::handle::wide;

/// Pixels in row-major RGBA order, top row first: `pixels.len() == width * height * 4`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The large (shell-sized, 32 px at 100 %) icon of `path`. `Ok(None)` when the file doesn't exist or Windows has no
/// icon for it. An exe without its own icon gets the shell's icon for it (the generic application icon), as
/// `Icon.ExtractAssociatedIcon` does.
pub fn extract_icon(path: &Path) -> Result<Option<RgbaImage>, Error> {
    let name = wide("ExtractIconExW", path.as_os_str())?;
    let Some(icon) = own_icon(&name).or_else(|| shell_icon(&name)) else {
        return Ok(None);
    };
    icon_to_rgba(icon.0).map(Some)
}

/// Icon index 0 from the file's own resources.
fn own_icon(name: &[u16]) -> Option<Icon> {
    let mut large = HICON::default();
    // SAFETY: `name` is null-terminated; one slot is passed for one icon, and no small-icon slot.
    let count = unsafe { ExtractIconExW(PCWSTR(name.as_ptr()), 0, Some(&raw mut large), None, 1) };
    (count != 0 && count != u32::MAX && !large.is_invalid()).then_some(Icon(large))
}

/// The icon Explorer shows for the file, for files with no icon resources of their own.
fn shell_icon(name: &[u16]) -> Option<Icon> {
    let mut info = SHFILEINFOW::default();
    #[allow(clippy::cast_possible_truncation)]
    let size = size_of::<SHFILEINFOW>() as u32;
    // SAFETY: `name` is null-terminated and `info` is a correctly sized SHFILEINFOW we own.
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(name.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&raw mut info),
            size,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    (ok != 0 && !info.hIcon.is_invalid()).then_some(Icon(info.hIcon))
}

fn icon_to_rgba(icon: HICON) -> Result<RgbaImage, Error> {
    let mut info = ICONINFO::default();
    // SAFETY: `icon` is a live icon we own; `info` receives two bitmaps, which the guards below delete.
    unsafe { GetIconInfo(icon, &raw mut info) }.map_err(|e| Error::win("GetIconInfo", &e))?;
    let mask = Bitmap(info.hbmMask);
    let color = Bitmap(info.hbmColor);
    if color.0.is_invalid() {
        // Monochrome icons (mask-only) don't occur in exes of this century.
        return Err(Error::invalid_input("GetIconInfo", "the icon is monochrome"));
    }

    let mut bm = BITMAP::default();
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    let bm_size = size_of::<BITMAP>() as i32;
    // SAFETY: `color.0` is a live bitmap and `bm` is a BITMAP of the size passed.
    let got = unsafe { GetObjectW(HGDIOBJ(color.0.0), bm_size, Some((&raw mut bm).cast::<c_void>())) };
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return Err(Error::last("GetObjectW"));
    }
    let (w, h) = (bm.bmWidth, bm.bmHeight);

    let dc = ScreenDc::get()?;
    let mut pixels = read_bgra(dc.0, color.0, w, h)?;
    let has_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
    if !has_alpha {
        // No alpha channel: transparency comes from the AND mask (white = transparent).
        let mask_px = read_bgra(dc.0, mask.0, w, h)?;
        for (px, m) in pixels.chunks_exact_mut(4).zip(mask_px.chunks_exact(4)) {
            px[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2); // BGRA -> RGBA
    }
    #[allow(clippy::cast_sign_loss)]
    Ok(RgbaImage { width: w as u32, height: h as u32, pixels })
}

/// The bitmap's pixels as 32-bit top-down BGRA.
fn read_bgra(dc: HDC, bitmap: HBITMAP, w: i32, h: i32) -> Result<Vec<u8>, Error> {
    #[allow(clippy::cast_sign_loss)]
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            #[allow(clippy::cast_possible_truncation)]
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0, // BI_RGB
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: `bitmap` isn't selected into any DC; `out` holds exactly `h` rows of `w` 32-bit pixels, matching the
    // header, so GetDIBits never writes past it.
    #[allow(clippy::cast_sign_loss)]
    let lines = unsafe {
        GetDIBits(dc, bitmap, 0, h as u32, Some(out.as_mut_ptr().cast::<c_void>()), &raw mut bmi, DIB_RGB_COLORS)
    };
    if lines != h {
        return Err(Error::last("GetDIBits"));
    }
    Ok(out)
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the icon was created for us by ExtractIconExW / SHGetFileInfoW and is destroyed once, here.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: GetIconInfo hands ownership of its bitmaps to the caller; each is deleted once, here.
            let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
        }
    }
}

struct ScreenDc(HDC);

impl ScreenDc {
    fn get() -> Result<Self, Error> {
        // SAFETY: no window: this is the screen DC, released in Drop.
        let dc = unsafe { GetDC(None) };
        if dc.is_invalid() { Err(Error::last("GetDC")) } else { Ok(Self(dc)) }
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: releases the screen DC obtained in `get`, once.
        unsafe { ReleaseDC(None, self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bb_tool_01_extracts_notepad_icon() {
        let image = extract_icon(Path::new(r"C:\Windows\System32\notepad.exe")).unwrap().unwrap();
        assert!(image.width >= 16 && image.height >= 16);
        assert_eq!(image.pixels.len(), image.width as usize * image.height as usize * 4);
        assert!(image.pixels.chunks_exact(4).any(|p| p[3] != 0), "some pixels are visible");
        assert!(image.pixels.chunks_exact(4).any(|p| p[3] == 0), "the corners are transparent");
    }

    #[test]
    fn bb_tool_01_missing_file_has_no_icon() {
        assert_eq!(extract_icon(Path::new(r"C:\definitely\not\here\tool.exe")).unwrap(), None);
    }
}
