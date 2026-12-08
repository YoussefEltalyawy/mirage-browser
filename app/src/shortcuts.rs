//! Keyboard shortcuts while a page (or popup) has focus, via WebView2 accelerator events.
//! Mirrored in src/shortcuts.ts for when the chrome UI has focus.

use crate::state::Action;

/// Maps a key chord (Windows virtual-key code) to a browser action.
pub fn shortcut(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<Action> {
    if vk == 0x7A && !ctrl && !shift && !alt {
        return Some(Action::ToggleFullscreen);
    }
    // F5 and Ctrl+R must be intercepted so an error page reload retries the
    // failed URL through the host instead of WebView2 re-rendering itself.
    if vk == 0x74 && !ctrl && !shift && !alt {
        return Some(Action::Reload);
    }
    if vk == 0x52 && ctrl && !shift && !alt {
        return Some(Action::Reload);
    }
    if vk == 0x72 && !ctrl && !alt {
        return Some(if shift { Action::FindPrev } else { Action::FindNext });
    }
    if alt && !ctrl && !shift {
        match vk {
            0x25 => return Some(Action::Back),
            0x27 => return Some(Action::Forward),
            _ => {}
        }
    }
    match vk {
        0xA6 => return Some(Action::Back),
        0xA7 => return Some(Action::Forward),
        _ => {}
    }
    if !ctrl || alt {
        return None;
    }
    Some(match (vk, shift) {
        (0x09, false) => Action::NextTab,
        (0x09, true) => Action::PrevTab,
        (0x54, false) => Action::NewTab { url: None },
        (0x54, true) => Action::ReopenClosed,
        (0x4B, false) => Action::CommandBar,
        (0x46, false) => Action::Find,
        (0x47, false) => Action::FindNext,
        (0x47, true) => Action::FindPrev,
        (0x50, false) => Action::Print,
        (0xBB, _) | (0x6B, false) => Action::ZoomIn,
        (0xBD, false) | (0x6D, false) => Action::ZoomOut,
        (0x30, false) | (0x60, false) => Action::ZoomReset,
        (0x4C, false) => Action::FocusOmnibox,
        (0x57, false) => Action::CloseTab { id: None },
        (0x53, false) => Action::ToggleSidebar,
        (0x44, false) => Action::TogglePin { id: None },
        (0x44, true) => Action::ToggleEssential { id: None },
        (0x4F, false) => Action::OpenPdf,
        (0x4F, true) => Action::SpacesOverview,
        (0x4A, false) => Action::DownloadsPage,
        (0x48, false) => Action::OpenInternal { url: "mirage://history".into() },
        (0xBC, false) => Action::OpenSettings,
        (0x43, true) => Action::CopyUrl,
        (0x53, true) => Action::Screenshot { mode: "region".into() },
        (0xDC, false) => Action::SplitView,
        (0xDC, true) => Action::SwapSplit { id: None },
        (0x4E, false) => Action::NewWindow,
        (0x4E, true) => Action::NewPrivateWindow,
        (0x31..=0x38, false) => Action::SelectIndex { index: (vk - 0x31) as usize },
        (0x39, false) => Action::SelectLast,
        (0x31..=0x39, true) => Action::SwitchSpaceIndex { index: (vk - 0x31) as usize },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords() {
        assert!(matches!(shortcut(0x54, true, true, false), Some(Action::ReopenClosed)));
        assert!(matches!(shortcut(0x32, true, true, false), Some(Action::SwitchSpaceIndex { index: 1 })));
        assert!(shortcut(0x54, true, false, true).is_none());
        assert!(shortcut(0x54, false, false, false).is_none());
    }

    #[test]
    fn find_and_print_chords() {
        assert!(matches!(shortcut(0x46, true, false, false), Some(Action::Find)));
        assert!(matches!(shortcut(0x47, true, false, false), Some(Action::FindNext)));
        assert!(matches!(shortcut(0x47, true, true, false), Some(Action::FindPrev)));
        assert!(matches!(shortcut(0x72, false, false, false), Some(Action::FindNext)));
        assert!(matches!(shortcut(0x72, false, true, false), Some(Action::FindPrev)));
        assert!(matches!(shortcut(0x50, true, false, false), Some(Action::Print)));
    }

    #[test]
    fn navigation_and_fullscreen_chords() {
        assert!(matches!(shortcut(0x25, false, false, true), Some(Action::Back)));
        assert!(matches!(shortcut(0x27, false, false, true), Some(Action::Forward)));
        assert!(matches!(shortcut(0xA6, false, false, false), Some(Action::Back)));
        assert!(matches!(shortcut(0xA7, false, false, false), Some(Action::Forward)));
        assert!(matches!(shortcut(0x7A, false, false, false), Some(Action::ToggleFullscreen)));
        assert!(shortcut(0x25, false, false, false).is_none());
        assert!(shortcut(0x27, false, true, true).is_none());
        assert!(shortcut(0x7A, true, false, false).is_none());
    }

    #[test]
    fn zoom_chords() {
        assert!(matches!(shortcut(0xBB, true, false, false), Some(Action::ZoomIn)));
        assert!(matches!(shortcut(0xBB, true, true, false), Some(Action::ZoomIn)));
        assert!(matches!(shortcut(0x6B, true, false, false), Some(Action::ZoomIn)));
        assert!(matches!(shortcut(0xBD, true, false, false), Some(Action::ZoomOut)));
        assert!(matches!(shortcut(0x6D, true, false, false), Some(Action::ZoomOut)));
        assert!(matches!(shortcut(0x30, true, false, false), Some(Action::ZoomReset)));
        assert!(matches!(shortcut(0x60, true, false, false), Some(Action::ZoomReset)));
    }

    #[test]
    fn history_chord_opens_history_page() {
        assert!(matches!(shortcut(0x48, true, false, false), Some(Action::OpenInternal { url }) if url == "mirage://history"));
    }

    #[test]
    fn private_window_chord() {
        assert!(matches!(shortcut(0x4E, true, true, false), Some(Action::NewPrivateWindow)));
        assert!(matches!(shortcut(0x4E, true, false, false), Some(Action::NewWindow)));
    }
}
