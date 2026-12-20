use super::{run_unborrowed, Host, Target};
use crate::state::{Action, Effect, Nav, State, TabId, WindowId};
use serde_json::json;
use std::collections::HashSet;
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

pub(super) enum Request {
    Window,
    Restart,
    Dispatch(Action, bool),
}

#[derive(Default, PartialEq)]
struct Loss {
    documents: HashSet<TabId>,
    downloads: HashSet<u64>,
}

pub(super) struct Pending {
    token: u64,
    request: Request,
    loss: Loss,
    active: Option<TabId>,
}

fn affected_documents(state: &State, dirty: &HashSet<TabId>, action: &Action) -> HashSet<TabId> {
    // Preview the reducer so split, pinned and background tabs follow the real close semantics.
    state.clone().reduce(action.clone()).into_iter().filter_map(|effect| match effect {
        Effect::Close(id) | Effect::Navigate(id, _) | Effect::Nav(id, Nav::Back | Nav::Forward | Nav::Reload)
            if dirty.contains(&id) => Some(id),
        _ => None,
    }).collect()
}

impl Host {
    fn potential_loss(&self, w: WindowId, request: &Request) -> Loss {
        let all = match request {
            Request::Window => self.wins.len() == 1,
            Request::Restart | Request::Dispatch(Action::Quit, _) => true,
            Request::Dispatch(action, _) => {
                return Loss { documents: affected_documents(&self.state, &self.dirty_pdfs, action), ..Loss::default() };
            }
        };
        let private_tab = |id| self.is_private_window(w) && self.state.tab(id).is_some_and(|t| t.space == self.state.space_of(w));
        let documents = self.dirty_pdfs.iter().copied().filter(|id| all || private_tab(*id)).collect();
        let downloads = self.downloads.iter().filter(|d| !d.state.terminal() && (
            all || private_tab(d.tab) || self.parked_views.get(&d.tab).is_some_and(|view| view.win == w)
        )).map(|d| d.id).collect();
        Loss { documents, downloads }
    }

    pub(super) fn warn_before_close(&mut self, w: WindowId, request: Request) -> bool {
        let loss = self.potential_loss(w, &request);
        if loss == Loss::default() { return false; }
        let (title, confirm) = match request {
            Request::Restart => ("Restart to update?", "Restart anyway"),
            Request::Window if self.wins.len() > 1 => ("Close this window?", "Close window"),
            Request::Window | Request::Dispatch(Action::Quit, _) => ("Exit Mirage?", "Exit Mirage"),
            _ => ("Discard unsaved PDF changes?", "Discard changes"),
        };
        self.close_seq += 1;
        let token = self.close_seq;
        let message = json!({"kind":"closeWarning","token":token,"title":title,"confirm":confirm,
            "documents":loss.documents.len(),"downloads":loss.downloads.len()});
        let active = self.state.active_in(self.state.space_of(w));
        let Some(win) = self.win_mut(w) else { return false };
        win.pending_close = Some(Pending { token, request, loss, active });
        self.close_popup(w);
        self.focus(w, Target::Ui);
        self.send_to(w, message);
        true
    }

    pub(super) fn answer_close(&mut self, w: WindowId, token: u64, confirmed: bool) {
        let Some(win) = self.win_mut(w) else { return };
        if !win.pending_close.as_ref().is_some_and(|p| p.token == token) { return; }
        let Some(p) = win.pending_close.take() else { return };
        let moved = matches!(p.request, Request::Dispatch(ref a, _) if !matches!(a, Action::Quit))
            && p.active != self.state.active_in(self.state.space_of(w));
        if !confirmed || moved {
            if let Some(tab) = self.visible_tab(w) { self.focus(w, Target::Tab(tab)); }
            return;
        }
        let now = self.potential_loss(w, &p.request);
        if !now.documents.is_subset(&p.loss.documents) || !now.downloads.is_subset(&p.loss.downloads) {
            self.warn_before_close(w, p.request);
            return;
        }
        match p.request {
            Request::Restart => self.restart_for_app_update(),
            Request::Window if self.wins.len() == 1 => self.quit(),
            Request::Window => {
                if let Some(hwnd) = self.close_window(w) {
                    run_unborrowed(move || unsafe { let _ = DestroyWindow(hwnd); });
                }
            }
            Request::Dispatch(action, typed) => self.dispatch_confirmed(action, typed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_protects_dirty_tabs_without_changing_the_session() {
        let mut state = State::default();
        state.reduce(Action::NewTab { url: Some("https://mirage.pdf/pdf.html?src=a".into()) });
        let id = state.active().unwrap();
        let dirty = HashSet::from([id]);
        assert_eq!(affected_documents(&state, &dirty, &Action::CloseTab { id: None }), dirty);
        assert_eq!(affected_documents(&state, &dirty, &Action::Reload), dirty);
        assert!(affected_documents(&state, &dirty, &Action::ClearToday).is_empty());
        assert!(affected_documents(&state, &dirty, &Action::Stop).is_empty());
        assert_eq!(state.active(), Some(id));
        state.reduce(Action::NewTab { url: Some("https://example.com/".into()) });
        assert_eq!(affected_documents(&state, &dirty, &Action::ClearToday), dirty);
    }
}
