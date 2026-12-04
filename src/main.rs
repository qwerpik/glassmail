mod account_setup;
mod api;
mod app;
mod bars;
mod compose;
mod i18n;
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
    i18n::init();
    mount_to_body(App)
}
