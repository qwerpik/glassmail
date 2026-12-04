//! Keeps Android's status and navigation bars matched to the active look.

use std::cell::RefCell;

use leptos::{prelude::*, task::spawn_local};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::HtmlElement;

use crate::{api, mobile};

thread_local! {
    static LAST: RefCell<Option<(String, String, bool)>> = const { RefCell::new(None) };
}

/// Reads the active surface colours from `root` and tells Android which colour
/// sits behind each system bar and whether the bar icons should be dark.
pub fn sync(root: &HtmlElement, dark: bool) {
    let Ok(Some(computed)) = window().get_computed_style(root) else {
        return;
    };
    let surface = computed.get_property_value("--surface").unwrap_or_default().trim().to_string();
    let container = computed
        .get_property_value("--surface-container")
        .unwrap_or_default()
        .trim()
        .to_string();
    if surface.is_empty() && container.is_empty() {
        return;
    }
    // On phones (`width < 600px`), the list/reading pane fills the viewport from
    // top to bottom (`--surface`); wider layouts frame panes in `--surface-container`.
    let bar = if mobile::narrow() {
        if surface.is_empty() { container } else { surface }
    } else if container.is_empty() {
        surface
    } else {
        container
    };
    let next = (bar.clone(), bar, !dark);
    let unchanged = LAST.with(|last| {
        if last.borrow().as_ref() == Some(&next) {
            true
        } else {
            *last.borrow_mut() = Some(next.clone());
            false
        }
    });
    if unchanged {
        return;
    }
    spawn_local(api::set_system_bars(next.0, next.1, next.2));
}

/// Tracks a CSS media query reactively so theme or layout changes apply immediately.
pub fn media_signal(query: &str) -> RwSignal<bool> {
    let mql = window().match_media(query).ok().flatten();
    let signal = RwSignal::new(mql.as_ref().is_some_and(|m| m.matches()));
    if let Some(mql) = mql {
        let reader = mql.clone();
        let cb = Closure::<dyn Fn()>::new(move || {
            signal.set(reader.matches());
        });
        let _ = mql.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref());
        // Lives as long as the window: App is mounted once on body.
        cb.forget();
    }
    signal
}
