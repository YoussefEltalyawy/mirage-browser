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
    if !ctrl || alt {
        return None;
    }
    Some(match (vk, shift) {
        (0x09, false) => Action::NextTab,
        (0x09, true) => Action::PrevTab,
        (0x54, false) => Action::NewTab { url: None },
        (0x54, true) => Action::ReopenClosed,
        (0x4B, false) => Action::CommandBar,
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
}
