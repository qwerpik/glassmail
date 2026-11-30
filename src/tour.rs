//! The guided tour: lights up one part of the window at a time and says what
//! it does and which keys work there. Runs after setup; `?` starts it again.

use leptos::prelude::*;

use crate::i18n::{t, tf};

/// A piece of tour text: words, or a key shown as `<kbd>`.
enum Bit {
    T(&'static str),
    K(&'static str),
}
use Bit::{K, T};

struct Stop {
    /// What to light up; None centres the card.
    target: Option<&'static str>,
    title: &'static str,
    body: &'static [Bit],
}

const STOPS: &[Stop] = &[
    Stop {
        target: Some(".gm-sidebar"),
        title: "Your folders",
        body: &[T("The number next to a folder is its unread mail. New mail is checked every few minutes; click the time at the bottom to check now.")],
    },
    Stop {
        target: Some(".gm-search"),
        title: "Search",
        body: &[T("Press "), K("/"), T(" and type. The start of a word is enough and accents don’t matter: “zolw” finds “żółw”. "), K("Esc"), T(" clears it.")],
    },
    Stop {
        target: Some(".gm-list"),
        title: "Your mail",
        body: &[K("j"), T(" and "), K("k"), T(", or the arrow keys, move through the list. Opening a message marks it read.")],
    },
    Stop {
        target: Some(".gm-reader"),
        title: "Reading",
        body: &[
            K("u"),
            T(" marks a message unread and "),
            K("s"),
            T(" flags it. Pictures from the internet stay blocked until you allow them, so senders can’t see when you open their mail."),
        ],
    },
    Stop {
        target: Some(".gm-compose-button"),
        title: "Writing",
        body: &[
            K("c"),
            T(" writes a new message, "),
            K("r"),
            T(" replies, "),
            K("a"),
            T(" replies to all and "),
            K("f"),
            T(" forwards. What you write is kept in Drafts as you type, and Ctrl+Enter sends it. Drop files on the window to attach them."),
        ],
    },
    Stop { target: None, title: "That’s the tour", body: &[T("Press "), K("?"), T(" any time to see it again.")] },
];

pub fn len() -> usize {
    STOPS.len()
}

/// The overlay for stop `at`; `tour` is None when the tour is closed.
/// `viewport` changes on resize so the spotlight follows the layout.
pub fn view(at: usize, tour: RwSignal<Option<usize>>, viewport: RwSignal<u32>) -> impl IntoView {
    let stop = &STOPS[at.min(STOPS.len() - 1)];
    viewport.track();
    let rect = stop
        .target
        .and_then(|sel| document().query_selector(sel).ok().flatten())
        .map(|el| el.get_bounding_client_rect());
    let width = window().inner_width().ok().and_then(|w| w.as_f64()).unwrap_or(1280.0);
    let height = window().inner_height().ok().and_then(|h| h.as_f64()).unwrap_or(800.0);
    const CARD: f64 = 320.0;
    const GAP: f64 = 16.0;

    let (spot, card) = match &rect {
        Some(r) => {
            let spot = format!("left:{}px;top:{}px;width:{}px;height:{}px", r.left(), r.top(), r.width(), r.height());
            // Beside the target where it fits, otherwise over its top-left corner.
            let left = if r.right() + GAP + CARD < width {
                r.right() + GAP
            } else if r.left() - GAP - CARD > 0.0 {
                r.left() - GAP - CARD
            } else {
                r.left() + GAP
            };
            let top = r.top().max(GAP).min(height - 240.0);
            (Some(spot), format!("left:{left}px;top:{top}px"))
        }
        None => (None, "left:50%;top:50%;transform:translate(-50%,-50%)".to_string()),
    };
    let last = at + 1 >= STOPS.len();
    let body = stop
        .body
        .iter()
        .map(|b| match b {
            T(text) => view! { <span>{t(text)}</span> }.into_any(),
            K(key) => view! { <kbd>{*key}</kbd> }.into_any(),
        })
        .collect_view();

    view! {
        <div class="gm-tour" role="dialog" aria-label=t("Tour") aria-modal="true">
            {match spot {
                Some(style) => view! { <div class="gm-tour__spot" style=style></div> }.into_any(),
                None => view! { <div class="gm-tour__shade"></div> }.into_any(),
            }}
            <section class="gm-tour__card" style=card>
                <h3>{t(stop.title)}</h3>
                <p>{body}</p>
                <div class="gm-tour__nav">
                    <span class="gm-tour__count">{tf("{} of {}", &[&(at + 1), &STOPS.len()])}</span>
                    <span>
                        {(!last).then(|| view! { <button class="gm-btn" on:click=move |_| tour.set(None)>{t("Skip")}</button> })}
                        {(at > 0).then(|| view! { <button class="gm-btn" on:click=move |_| tour.set(Some(at - 1))>{t("Back")}</button> })}
                        <button
                            class="gm-btn gm-btn--primary"
                            on:click=move |_| tour.set(if last { None } else { Some(at + 1) })
                        >
                            {if last { t("Done") } else { t("Next") }}
                        </button>
                    </span>
                </div>
            </section>
        </div>
    }
}
