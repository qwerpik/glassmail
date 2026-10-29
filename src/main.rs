mod api;
mod app;
mod icons;
mod onboarding;
mod search;
mod tour;

use app::App;
use leptos::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App)
}
