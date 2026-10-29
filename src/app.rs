use std::time::Duration;

use leptos::{ev::KeyboardEvent, prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;
use web_sys::{ScrollIntoViewOptions, ScrollLogicalPosition};

use crate::api::{self, Full, Summary};
use crate::icons;

/// How often to pick up mail that Evolution has fetched in the meantime.
const REFRESH: Duration = Duration::from_secs(60);
/// Actions that change the mailbox arrive with sending; v0.1 only reads.
const NOT_YET: &str = "Coming in the next version";
/// Head of every HTML mail frame: no scripts (sandbox), no remote loads (CSP),
/// links can't navigate the frame, paper-white like the sender designed it.
const FRAME_HEAD: &str = concat!(
    r#"<meta charset="utf-8">"#,
    r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:">"#,
    r#"<base target="_blank">"#,
    r#"<style>html{background:#fff;color:#0c1714}body{margin:0;padding:16px 20px;font:15px/1.6 system-ui,sans-serif;overflow-wrap:anywhere}img{max-width:100%;height:auto}</style>"#,
);

fn icon(name: &'static str) -> impl IntoView {
    view! { <span class="gm-ico" inner_html=icons::svg(name)></span> }
}

fn small_icon(name: &'static str) -> impl IntoView {
    view! { <span class="gm-ico gm-ico--sm" inner_html=icons::svg(name)></span> }
}

fn folder_icon(name: &str) -> &'static str {
    match name {
        "Inbox" => "inbox",
        "Sent" => "send",
        "Drafts" => "file-pen",
        "Junk" => "octagon-alert",
        "Trash" => "trash-2",
        "Archive" => "archive",
        _ => "folder",
    }
}

fn empty(icon_name: &'static str, text: String) -> impl IntoView {
    view! {
        <div class="empty">
            {icon(icon_name)}
            <p class="callout">{text}</p>
        </div>
    }
}

#[component]
pub fn App() -> impl IntoView {
    let folder = RwSignal::new(String::from("Inbox"));
    let selected = RwSignal::new(None::<String>);
    let query = RwSignal::new(String::new());

    let folders = LocalResource::new(api::list_folders);
    // Tagged with its folder, so a list still loading never shows under the next folder's name.
    let messages = LocalResource::new(move || {
        let f = folder.get();
        async move { (f.clone(), api::list_messages(f).await) }
    });
    let message = LocalResource::new(move || {
        let (f, id) = (folder.get_untracked(), selected.get());
        async move {
            match id {
                Some(id) => api::get_message(f, id).await.map(Some),
                None => Ok(None),
            }
        }
    });

    let visible = Memo::new(move |_| {
        let q = query.get().to_lowercase();
        let current = folder.get();
        match messages.get() {
            Some((f, Ok(list))) if f == current => list
                .into_iter()
                .filter(|m| {
                    q.is_empty()
                        || [m.from.as_str(), m.subject.as_deref().unwrap_or_default(), m.snippet.as_str()]
                            .iter()
                            .any(|s| s.to_lowercase().contains(&q))
                })
                .collect::<Vec<Summary>>(),
            _ => Vec::new(),
        }
    });

    // Open the newest message when a folder loads with nothing selected.
    Effect::new(move |_| {
        let first = visible.with(|list| list.first().map(|m| m.id.clone()));
        if selected.get_untracked().is_none() && first.is_some() {
            selected.set(first);
        }
    });

    set_interval(
        move || {
            folders.refetch();
            messages.refetch();
        },
        REFRESH,
    );

    let move_selection = move |ev: KeyboardEvent| {
        let step: isize = match ev.key().as_str() {
            "ArrowDown" | "j" => 1,
            "ArrowUp" | "k" => -1,
            _ => return,
        };
        ev.prevent_default();
        let list = visible.get_untracked();
        if list.is_empty() {
            return;
        }
        let current = selected.get_untracked().and_then(|id| list.iter().position(|m| m.id == id));
        let next = current.map_or(0, |i| (i as isize + step).clamp(0, list.len() as isize - 1) as usize);
        let id = list[next].id.clone();
        if let Some(row) = document().get_element_by_id(&format!("row-{id}")) {
            let opts = ScrollIntoViewOptions::new();
            opts.set_block(ScrollLogicalPosition::Nearest);
            row.scroll_into_view_with_scroll_into_view_options(&opts);
            let _ = row.unchecked_into::<web_sys::HtmlElement>().focus();
        }
        selected.set(Some(id));
    };

    let pane_meta = move || {
        let (shown, unread) = visible.with(|l| (l.len(), l.iter().filter(|m| m.unread).count()));
        if !query.with(String::is_empty) {
            format!("{shown} found")
        } else if unread > 0 {
            format!("{unread} unread")
        } else {
            format!("{shown} messages")
        }
    };

    view! {
        <div class="gm-window gm-glass gm-glass--thin gm-glass--float app">
            <header class="gm-window__bar" data-tauri-drag-region="">
                <button class="gm-btn gm-btn--accent headline" disabled title=NOT_YET>
                    {icon("square-pen")}"Compose"
                </button>
                <div class="gm-toolbar gm-glass gm-glass--float" role="toolbar" aria-label="Message">
                    <button class="gm-iconbtn" aria-label="Reply" title=NOT_YET disabled>{icon("reply")}</button>
                    <button class="gm-iconbtn" aria-label="Forward" title=NOT_YET disabled>{icon("forward")}</button>
                    <span class="gm-toolbar__sep"></span>
                    <button class="gm-iconbtn" aria-label="Flag" title=NOT_YET disabled>{icon("flag")}</button>
                    <button class="gm-iconbtn" aria-label="Archive" title=NOT_YET disabled>{icon("archive")}</button>
                    <button class="gm-iconbtn" aria-label="Delete" title=NOT_YET disabled>{icon("trash-2")}</button>
                </div>
                <label class="gm-search gm-glass callout">
                    {small_icon("search")}
                    <input
                        type="search"
                        placeholder="Search mail"
                        aria-label="Search mail"
                        prop:value=move || query.get()
                        on:input=move |ev| query.set(event_target_value(&ev))
                        on:keydown=move |ev: KeyboardEvent| {
                            if ev.key() == "Escape" {
                                query.set(String::new());
                            }
                        }
                    />
                </label>
                <button class="gm-iconbtn" aria-label="Close" on:click=move |_| spawn_local(api::close_window())>
                    {icon("x")}
                </button>
            </header>

            <nav class="gm-sidebar gm-glass gm-glass--thick" aria-label="Mailboxes">
                <div class="gm-sidebar__label eyebrow">"Mailboxes"</div>
                {move || match folders.get() {
                    None => ().into_any(),
                    Some(Err(e)) => view! { <p class="sidebar-note caption">{e}</p> }.into_any(),
                    Some(Ok(list)) => list
                        .into_iter()
                        .map(|f| {
                            let name = f.name.clone();
                            let active = Memo::new(move |_| folder.with(|cur| *cur == name));
                            let pick = {
                                let name = f.name.clone();
                                move |_| {
                                    if folder.get_untracked() != name {
                                        selected.set(None);
                                        query.set(String::new());
                                        folder.set(name.clone());
                                    }
                                }
                            };
                            view! {
                                <button
                                    class="gm-folder"
                                    class=("is-active", active)
                                    aria-current=move || active.get().then_some("page")
                                    on:click=pick
                                >
                                    {icon(folder_icon(&f.name))}
                                    <span class="gm-folder__name headline">{f.name}</span>
                                    {(f.unread > 0).then(|| view! { <span class="gm-folder__count caption">{f.unread}</span> })}
                                </button>
                            }
                        })
                        .collect_view()
                        .into_any(),
                }}
            </nav>

            <section class="gm-pane gm-glass gm-glass--thick list-pane" aria-label="Messages">
                <div class="gm-pane__head">
                    <h2 class="display">{move || folder.get()}</h2>
                    <span class="gm-pane__meta caption">{pane_meta}</span>
                </div>
                <div class="gm-list scroll" on:keydown=move_selection>
                    {move || match messages.get() {
                        None => empty("inbox", "Loading…".into()).into_any(),
                        Some((_, Err(e))) => empty("octagon-alert", e).into_any(),
                        Some(_) if visible.with(Vec::is_empty) => {
                            let text = if query.with(String::is_empty) { "No messages" } else { "No matches" };
                            empty("mail-open", text.into()).into_any()
                        }
                        Some(_) => view! {
                            <For each=move || visible.get() key=|m| m.id.clone() children=move |m| row(m, selected) />
                        }
                        .into_any(),
                    }}
                </div>
            </section>

            <article class="gm-reader gm-glass gm-glass--thick" aria-label="Message">
                {move || {
                    let Some(id) = selected.get() else {
                        return empty("mail-open", "No message selected".into()).into_any();
                    };
                    match message.get() {
                        Some(Ok(Some(full))) if full.id == id => reading(full).into_any(),
                        Some(Err(e)) => empty("octagon-alert", e).into_any(),
                        _ => view! { <div class="empty"></div> }.into_any(),
                    }
                }}
            </article>
        </div>
    }
}

fn row(m: Summary, selected: RwSignal<Option<String>>) -> impl IntoView {
    let id = m.id.clone();
    let is_selected = move || selected.with(|s| s.as_deref() == Some(id.as_str()));
    let open = {
        let id = m.id.clone();
        move |_| selected.set(Some(id.clone()))
    };
    let no_subject = m.subject.is_none();
    view! {
        <div
            class="gm-row"
            class=("is-unread", m.unread)
            class=("is-selected", is_selected)
            id=format!("row-{}", m.id)
            tabindex="0"
            on:click=open
        >
            <span class="gm-row__from headline">{m.from}</span>
            <span class="gm-row__date caption">
                {m.flagged.then(|| view! { <span class="gm-row__flag" title="Flagged">{small_icon("flag")}</span> })}
                {m.date}
            </span>
            <span class="gm-row__subject callout" class=("muted", no_subject)>
                {m.subject.unwrap_or_else(|| "(no subject)".into())}
            </span>
            <span class="gm-row__snippet callout">{m.snippet}</span>
        </div>
    }
}

fn reading(m: Full) -> impl IntoView {
    let shown_name = if m.from_name.is_empty() { m.from_addr.clone() } else { m.from_name.clone() };
    let addr = (!m.from_name.is_empty() && !m.from_addr.is_empty()).then(|| format!("<{}>", m.from_addr));
    let no_subject = m.subject.is_none();
    let body = match (m.html, m.text) {
        (Some(html), _) => view! {
            <div class="gm-reader__body mail-html">
                <iframe class="mail-frame" sandbox="" title="Message body" srcdoc=format!("{FRAME_HEAD}{html}")></iframe>
            </div>
        }
        .into_any(),
        (None, Some(text)) if !text.trim().is_empty() => {
            view! { <div class="gm-reader__body body mail-text">{text}</div> }.into_any()
        }
        _ => view! { <div class="gm-reader__body body muted">"This message has no readable text."</div> }.into_any(),
    };
    view! {
        <header class="gm-reader__head">
            <h1 class="gm-reader__subject title" class=("muted", no_subject)>
                {m.subject.unwrap_or_else(|| "(no subject)".into())}
            </h1>
            <span class="gm-avatar headline" aria-hidden="true">{initials(&shown_name)}</span>
            <span class="gm-reader__from headline">
                {shown_name}" "<span class="gm-reader__addr callout">{addr}</span>
            </span>
            <span class="gm-reader__date caption">{m.date}</span>
            <span class="gm-reader__addr callout to">{(!m.to.is_empty()).then(|| format!("To: {}", m.to))}</span>
        </header>
        {(!m.attachments.is_empty()).then(|| view! {
            <div class="attachments">
                {m.attachments
                    .into_iter()
                    .map(|a| view! { <span class="chip caption">{small_icon("paperclip")}{a.name}" · "{size(a.size)}</span> })
                    .collect_view()}
            </div>
        })}
        {body}
    }
}

/// Two letters for the avatar: "Marta Kowalska" → "MK", "info@shop.pl" → "I".
fn initials(name: &str) -> String {
    let letters: String = name
        .split(|c: char| c.is_whitespace() || c == '@' || c == '.')
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(if name.contains('@') { 1 } else { 2 })
        .flat_map(char::to_uppercase)
        .collect();
    if letters.is_empty() { "?".into() } else { letters }
}

fn size(bytes: usize) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} B"),
    }
}
