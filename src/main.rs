mod api;
mod app;
mod compose;
mod icons;
mod keys;
mod mobile;
mod onboarding;
mod search;
mod settings;
mod suggest;
mod tour;

use app::App;
use leptos::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App)
}
