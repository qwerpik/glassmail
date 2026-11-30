//! Phone panes use same-document history so Android Back keeps its usual behaviour.

use leptos::{ev, prelude::*};
use wasm_bindgen::JsValue;

#[derive(Clone, Copy, PartialEq)]
pub enum Pane {
    List,
    Folders,
    Message,
}

const COMPOSE: &str = "glassmail-compose";

#[derive(Clone, Copy)]
pub struct Navigation {
    pane: RwSignal<Pane>,
    pub compose_back: RwSignal<u32>,
}

impl Navigation {
    pub fn new(composing: impl Fn() -> bool + 'static) -> Self {
        let nav = Self {
            pane: RwSignal::new(Pane::List),
            compose_back: RwSignal::new(0),
        };
        let listener = window_event_listener(ev::popstate, move |event| {
            let state = event.state().as_string();
            match state.as_deref() {
                Some(COMPOSE) => return,
                Some("glassmail-folders") => nav.pane.set(Pane::Folders),
                Some("glassmail-message") => nav.pane.set(Pane::Message),
                _ => nav.pane.set(Pane::List),
            }
            if composing() {
                nav.compose_back.update(|count| *count += 1);
            }
        });
        on_cleanup(move || listener.remove());
        nav
    }

    pub fn is(self, pane: Pane) -> bool {
        self.pane.get() == pane
    }

    pub fn open(self, pane: Pane) {
        if !narrow() || self.pane.get_untracked() == pane {
            return;
        }
        self.pane.set(pane);
        let state = match pane {
            Pane::List => JsValue::NULL,
            Pane::Folders => JsValue::from_str("glassmail-folders"),
            Pane::Message => JsValue::from_str("glassmail-message"),
        };
        if let Ok(history) = window().history() {
            let _ = history.push_state_with_url(&state, "", None);
        }
    }

    pub fn back(self, from: Pane) {
        if self.pane.get_untracked() != from {
            return;
        }
        self.pane.set(Pane::List);
        if let Ok(history) = window().history() {
            let _ = history.back();
        }
    }

    pub fn start_compose(self) {
        if !narrow() {
            return;
        }
        if let Ok(history) = window().history() {
            let state = JsValue::from_str(COMPOSE);
            if self.pane.get_untracked() == Pane::Folders {
                self.pane.set(Pane::List);
                let _ = history.replace_state_with_url(&state, "", None);
            } else {
                let _ = history.push_state_with_url(&state, "", None);
            }
        }
    }

    pub fn finish_compose(self) {
        if let Ok(history) = window().history()
            && history
                .state()
                .ok()
                .and_then(|state| state.as_string())
                .as_deref()
                == Some(COMPOSE)
        {
            let _ = history.back();
        }
    }
}

pub fn narrow() -> bool {
    window()
        .match_media("(width < 600px)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches())
}
