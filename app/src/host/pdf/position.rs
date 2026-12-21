use serde_json::{json, Value};
use windows::core::{HSTRING, PWSTR};

use super::{take, unwrap_src, Host, PDF_ORIGIN};
use crate::history::pdf::{document_key, Position};
use crate::state::{is_agent_profile, State, TabId};

/// Derive both keys from the sending editor, never from page-provided fields.
fn context(state: &State, id: TabId, source: &str) -> Option<(String, [u8; 32])> {
    let tab = state.tab(id)?;
    let space = state.space(tab.space)?;
    let profile = state.tab_profile(tab);
    if space.is_private() || space.is_agent() || is_agent_profile(&profile) || tab.url != source {
        return None;
    }
    if let Some(window) = state.window_of_tab(id) {
        let visible = state.space(state.space_of(window))?;
        if visible.is_private() || visible.is_agent() || visible.profile != profile {
            return None;
        }
    }
    let editor = url::Url::parse(source).ok()?;
    if editor.origin().ascii_serialization() != PDF_ORIGIN || editor.path() != "/pdf.html" {
        return None;
    }
    Some((profile.unwrap_or_default(), document_key(&unwrap_src(source)?)?))
}

impl Host {
    pub(super) fn pdf_position(&self, tab: TabId, source: &str, msg: &Value) {
        let Some((profile, document)) = context(&self.state, tab, source) else { return };
        if msg["mirage"] == "pdf-position" {
            if let Ok(position) = serde_json::from_value::<Position>(msg["position"].clone()) {
                self.history.save_pdf_position(profile, document, position);
            }
            return;
        }

        // A navigation or profile switch may finish while the history worker reads.
        let source = source.to_owned();
        let expected = (profile.clone(), document);
        self.history.load_pdf_position(profile, document, Box::new(move |host, position| {
            if context(&host.state, tab, &source).as_ref() != Some(&expected) {
                return;
            }
            let Some(view) = host.views.get(&tab) else { return };
            let mut current = PWSTR::null();
            unsafe {
                if view.core.Source(&mut current).is_ok() && take(current) == source {
                    let reply = json!({ "mirage": "pdf-resume", "position": position });
                    let _ = view.core.PostWebMessageAsJson(&HSTRING::from(reply.to_string()));
                }
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Action, AgentSpace};

    #[test]
    fn editor_context_rejects_stale_private_and_agent_tabs() {
        let mut state = State::default();
        let url = super::super::editor_url("file:///C:/notes.pdf");
        state.reduce(Action::NewTab { url: Some(url.clone()) });
        let id = state.active().unwrap();
        assert_eq!(context(&state, id, &url).unwrap().0, "");
        assert!(context(&state, id, &super::super::editor_url("file:///C:/other.pdf")).is_none());
        state.spaces[0].profile = Some("work".into());
        assert_eq!(context(&state, id, &url).unwrap().0, "work");
        state.spaces[0].private = true;
        assert!(context(&state, id, &url).is_none());
        state.spaces[0].private = false;
        state.spaces[0].agent = Some(AgentSpace::default());
        assert!(context(&state, id, &url).is_none());
        state.spaces[0].agent = None;
        state.spaces[0].profile = Some("agent-example".into());
        assert!(context(&state, id, &url).is_none());
    }
}
