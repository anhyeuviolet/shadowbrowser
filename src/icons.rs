//! Windows file icons and type names, looked up once per extension on a background thread.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::PCWSTR;

/// Key for the generic folder icon. No extension can contain a backslash.
pub const FOLDER: &str = "\\";

pub struct Loaded {
    key: String,
    type_name: String,
    image: Option<egui::ColorImage>,
}

#[derive(Default, Clone)]
pub struct Icon {
    pub texture: Option<egui::TextureHandle>,
    pub type_name: String,
}

pub struct Icons {
    map: HashMap<String, Option<Icon>>,
    ask: Sender<String>,
    answers: Receiver<Loaded>,
}

impl Icons {
    pub fn new(ctx: &egui::Context) -> Self {
        let (ask, questions) = channel::<String>();
        let (tx, answers) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // SAFETY: called once at the start of this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            for key in questions {
                if tx.send(load(key)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { map: HashMap::new(), ask, answers }
    }

    /// Picks up finished lookups. Call once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(l) = self.answers.try_recv() {
            let texture = l.image.map(|i| {
                ctx.load_texture(format!("icon-{}", l.key), i, egui::TextureOptions::LINEAR)
            });
            self.map.insert(l.key, Some(Icon { texture, type_name: l.type_name }));
        }
    }

    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        self.map.values().any(Option::is_none)
    }

    /// Returns the icon, or `None` while it is still being looked up.
    pub fn get(&mut self, key: &str) -> Option<&Icon> {
        if !self.map.contains_key(key) {
            self.map.insert(key.to_owned(), None);
            let _ = self.ask.send(key.to_owned());
        }
        self.map.get(key).and_then(Option::as_ref)
    }
}

fn load(key: String) -> Loaded {
    let (name, attrs) = if key == FOLDER {
        ("folder".to_owned(), FILE_ATTRIBUTE_DIRECTORY)
    } else if key.is_empty() {
        ("file".to_owned(), FILE_ATTRIBUTE_NORMAL)
    } else {
        (format!("file.{key}"), FILE_ATTRIBUTE_NORMAL)
    };
    let (type_name, image) = query(&name, attrs);
    Loaded { key, type_name, image }
}

fn query(name: &str, attrs: FILE_FLAGS_AND_ATTRIBUTES) -> (String, Option<egui::ColorImage>) {
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut info = SHFILEINFOW::default();
    // SAFETY: `w` is NUL terminated, `info` is valid and its real size is passed.
    // USEFILEATTRIBUTES makes the shell go by name only, without touching any file.
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            attrs,
            Some(&raw mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON | SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if ok == 0 {
        return (String::new(), None);
    }
    let raw = info.szTypeName;
    let n = raw.iter().position(|c| *c == 0).unwrap_or(raw.len());
    let type_name = String::from_utf16_lossy(&raw[..n]);
    if info.hIcon.is_invalid() {
        return (type_name, None);
    }
    let image = to_image(info.hIcon);
    // SAFETY: the shell gave us ownership of this icon.
    let _ = unsafe { DestroyIcon(info.hIcon) };
    (type_name, image)
}

struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: created by GetIconInfo, owned by us.
            let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
        }
    }
}

fn to_image(icon: HICON) -> Option<egui::ColorImage> {
    let mut ii = ICONINFO::default();
    // SAFETY: `icon` is valid, `ii` is writable.
    unsafe { GetIconInfo(icon, &raw mut ii) }.ok()?;
    let (color, mask) = (Bitmap(ii.hbmColor), Bitmap(ii.hbmMask));
    if color.0.is_invalid() {
        return None; // monochrome icon: fall back to our own glyph
    }
    let mut bm = BITMAP::default();
    // SAFETY: `bm` is writable and its real size is passed.
    let n = unsafe {
        GetObjectW(HGDIOBJ(color.0.0), size_of::<BITMAP>() as i32, Some((&raw mut bm).cast()))
    };
    if n == 0 || !(1..=256).contains(&bm.bmWidth) || !(1..=256).contains(&bm.bmHeight) {
        return None;
    }
    let (w, h) = (bm.bmWidth as usize, bm.bmHeight as usize);
    let mut px = read_bits(color.0, w, h)?;
    if px.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        // Old icon without alpha: the mask tells which pixels are transparent.
        let m = read_bits(mask.0, w, h)?;
        for (p, m) in px.as_chunks_mut::<4>().0.iter_mut().zip(m.as_chunks::<4>().0) {
            p[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2); // BGRA -> RGBA
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &px))
}

fn read_bits(bmp: HBITMAP, w: usize, h: usize) -> Option<Vec<u8>> {
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut px = vec![0u8; w * h * 4];
    // SAFETY: `px` holds exactly w*h 32-bit pixels as described by `bi`; the DC is released.
    let lines = unsafe {
        let dc = GetDC(None);
        let n = GetDIBits(
            dc,
            bmp,
            0,
            h as u32,
            Some(px.as_mut_ptr().cast()),
            &raw mut bi,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        n
    };
    (lines as usize == h).then_some(px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_gives_icon_and_type() {
        let l = load("txt".into());
        assert!(!l.type_name.is_empty());
        let img = l.image.expect("icon");
        assert!(img.pixels().iter().any(|p| p.a() > 0));
        assert!(load(FOLDER.into()).image.is_some());
        let _ = load("no-such-ext-xyz".into());
    }
}
