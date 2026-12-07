//! Keyboard shortcuts while a page (or popup) has focus, via WebView2 accelerator events.
//! Mirrored in src/shortcuts.ts for when the chrome UI has focus.

use crate::state::Action;

/// Maps a key chord (Windows virtual-key code) to a browser action.
pub fn shortcut(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<Action> {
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
        (0x4C, false) => Action::FocusOmnibox,
        (0x57, false) => Action::CloseTab { id: None },
        (0x53, false) => Action::ToggleSidebar,
        (0x44, false) => Action::TogglePin { id: None },
        (0x44, true) => Action::ToggleEssential { id: None },
        (0x4F, false) => Action::OpenPdf,
        (0x4F, true) => Action::SpacesOverview,
        (0x4A, false) => Action::DownloadsPage,
        (0xBC, false) => Action::OpenSettings,
        (0x43, true) => Action::CopyUrl,
        (0x53, true) => Action::Screenshot { mode: "region".into() },
        (0xDC, false) => Action::SplitView,
        (0xDC, true) => Action::SwapSplit { id: None },
        (0x4E, false) => Action::NewWindow,
        (0x31..=0x38, false) => Action::SelectIndex { index: (vk - 0x31) as usize },
        (0x39, false) => Action::SelectLast,
        (0x31..=0x39, true) => Action::SwitchSpaceIndex { index: (vk - 0x31) as usize },
        _ => return None,
    })
}

pub fn is_blocked_edge_chord(vk: u32, ctrl: bool, shift: bool, alt: bool) -> bool {
    if shortcut(vk, ctrl, shift, alt).is_some() {
        return false;
    }
    matches!(
        (vk, ctrl, shift, alt),
        (0x48, true, false, false)
            | (0x2E, true, true, false)
            | (0x42, true, true, false)
            | (0x45, true, true, false)
            | (0x59, true, true, false)
            | (0x46, false, false, true)
            | (0x45, false, false, true)
            | (0x70, false, false, false)
            | (0x41, true, true, false)
            | (0x4D, true, true, false)
            | (0x55, true, true, false)
            | (0x76, false, false, false)
            | (0x4B, true, true, false)
            | (0xBB | 0x6B | 0xBD | 0x6D, true, _, false)
    )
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
    fn edge_chords_are_blocked_without_hiding_mirage_or_devtools_shortcuts() {
        for (vk, ctrl, shift, alt) in [
            (0x48, true, false, false),
            (0x2E, true, true, false),
            (0x42, true, true, false),
            (0x45, true, true, false),
            (0x59, true, true, false),
            (0x46, false, false, true),
            (0x45, false, false, true),
            (0x70, false, false, false),
            (0x41, true, true, false),
            (0x4D, true, true, false),
            (0x55, true, true, false),
            (0x76, false, false, false),
            (0x4B, true, true, false),
            (0xBB, true, true, false),
            (0x6B, true, false, false),
            (0xBD, true, false, false),
            (0x6D, true, false, false),
        ] {
            assert!(is_blocked_edge_chord(vk, ctrl, shift, alt), "{vk:#x}");
        }
        assert!(!is_blocked_edge_chord(0x4F, true, true, false));
        assert!(!is_blocked_edge_chord(0x7B, false, false, false));
        assert!(!is_blocked_edge_chord(0x49, true, true, false));
    }
}
