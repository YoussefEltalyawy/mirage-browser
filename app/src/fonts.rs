use std::collections::BTreeSet;
use std::sync::OnceLock;

use windows::Win32::Foundation::LPARAM;
use windows::Win32::Graphics::Gdi::{
    EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, FONTENUMPROCW, LOGFONTW, TEXTMETRICW,
};

static FONTS: OnceLock<Vec<String>> = OnceLock::new();

unsafe extern "system" fn enum_font(font: *const LOGFONTW, _metrics: *const TEXTMETRICW, _font_type: u32, lparam: LPARAM) -> i32 {
    if font.is_null() || lparam.0 == 0 {
        return 1;
    }
    let face = unsafe { &(*font).lfFaceName };
    let end = face.iter().position(|ch| *ch == 0).unwrap_or(face.len());
    if end == 0 {
        return 1;
    }
    let name = String::from_utf16_lossy(&face[..end]);
    // Vertical East Asian variants are listed with a leading @ but are not separate user choices.
    if !name.starts_with('@') {
        let fonts = unsafe { &mut *(lparam.0 as *mut BTreeSet<String>) };
        fonts.insert(name);
    }
    1
}

fn enumerate_fonts() -> Vec<String> {
    let mut fonts = BTreeSet::new();
    unsafe {
        let hdc = GetDC(None);
        if hdc.is_invalid() {
            return Vec::new();
        }
        let query = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
        let callback: FONTENUMPROCW = Some(enum_font);
        EnumFontFamiliesExW(hdc, &query, callback, LPARAM(&mut fonts as *mut _ as isize), 0);
        ReleaseDC(None, hdc);
    }
    fonts.into_iter().collect()
}

/// Installed font family names, sorted alphabetically and cached for the process.
pub fn installed_fonts() -> &'static [String] {
    FONTS.get_or_init(enumerate_fonts)
}
