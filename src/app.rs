use std::time::Duration;

use leptos::{ev, html, prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlIFrameElement, ScrollIntoViewOptions, ScrollLogicalPosition};

use crate::api::{self, Desktop, Full, Summary};
use crate::{icons, search};

/// How often to pick up new mail and a changed desktop theme.
const REFRESH: Duration = Duration::from_secs(60);
/// Senders whose pictures load without asking, one address per line.
const PICTURE_SENDERS: &str = "glassmail.pictures.senders";

/// Head of every HTML mail frame: no scripts (sandbox), links can't navigate
/// the frame, and nothing comes from the network (CSP) except pictures once
/// the reader allows them.
fn frame_head(pictures: bool) -> String {
    let img = if pictures { "data: https: http:" } else { "data:" };
    format!(
        concat!(
            r#"<meta charset="utf-8">"#,
            // Mail always renders its light version; dark mode is our inversion,
            // so a message with its own dark styles isn't flipped back to light.
            r#"<meta name="color-scheme" content="light only">"#,
            r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src {img}; style-src 'unsafe-inline'; font-src data:">"#,
            r#"<base target="_blank">"#,
            r#"<style>html{{color-scheme:light only;background:transparent;color:#111}}body{{margin:0;padding:20px 28px 48px;font:15px/1.6 system-ui,sans-serif;overflow-wrap:anywhere}}img{{max-width:100%;height:auto}}</style>"#,
        ),
        img = img
    )
}
/// Dark theme: invert the message, then invert pictures back, so text and
/// backgrounds follow the theme while photos and logos keep their colours.
const FRAME_DARK: &str = r#"<style>html{filter:invert(.9) hue-rotate(180deg)}img,picture,video,svg{filter:invert(1) hue-rotate(180deg)}</style>"#;

fn icon(name: &'static str) -> impl IntoView {
    view! { <span class="gm-ico" inner_html=icons::svg(name)></span> }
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

#[component]
pub fn App() -> impl IntoView {
    let folder = RwSignal::new(String::from("Inbox"));
    let selected = RwSignal::new(None::<String>);
    let query = RwSignal::new(String::new());
    let original_colors = RwSignal::new(false);
    let load_pictures = RwSignal::new(false);
    let dark = RwSignal::new(prefers_dark());
    let updated = RwSignal::new(None::<String>);
    let notice = RwSignal::new(None::<String>);
    let search_box = NodeRef::<html::Input>::new();

    let desktop = LocalResource::new(api::desktop);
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

    Effect::new(move |_| {
        if let Some(Ok(d)) = desktop.get() {
            dark.set(apply_desktop(&d).unwrap_or_else(prefers_dark));
        }
    });
    Effect::new(move |_| {
        if let Some(Ok(_)) = folders.get() {
            updated.set(Some(clock()));
        }
    });

    let all = Memo::new(move |_| match messages.get() {
        Some((f, Ok(list))) if f == folder.get() => list,
        _ => Vec::new(),
    });
    let visible = Memo::new(move |_| query.with(|q| all.with(|list| search::filter(list, q))));
    let current = Memo::new(move |_| selected.get().and_then(|id| all.with(|l| l.iter().find(|m| m.id == id).cloned())));

    let change = move |id: String, add: &'static str, remove: &'static str| {
        let f = folder.get_untracked();
        spawn_local(async move {
            match api::set_flags(f, id, add, remove).await {
                Ok(()) => {
                    notice.set(None);
                    messages.refetch();
                    folders.refetch();
                }
                Err(e) => notice.set(Some(e)),
            }
        });
    };
    // Opening a message is what marks it read; nothing is opened on its own.
    let open = move |m: &Summary| {
        if selected.get_untracked().as_deref() != Some(m.id.as_str()) {
            original_colors.set(false);
            load_pictures.set(false);
        }
        selected.set(Some(m.id.clone()));
        if m.unread {
            change(m.id.clone(), "S", "");
        }
    };
    let toggle_unread = move || {
        if let Some(m) = current.get_untracked() {
            if m.unread { change(m.id, "S", "") } else { change(m.id, "", "S") }
        }
    };
    let toggle_flag = move || {
        if let Some(m) = current.get_untracked() {
            if m.flagged { change(m.id, "", "F") } else { change(m.id, "F", "") }
        }
    };
    let step = move |by: isize| {
        let list = visible.get_untracked();
        if list.is_empty() {
            return;
        }
        let at = selected.get_untracked().and_then(|id| list.iter().position(|m| m.id == id));
        let next = at.map_or(0, |i| (i as isize + by).clamp(0, list.len() as isize - 1) as usize);
        open(&list[next]);
        reveal(&list[next].id);
    };

    window_event_listener(ev::keydown, move |ev| {
        if ev.ctrl_key() || ev.alt_key() || ev.meta_key() {
            return;
        }
        let typing = ev.target().and_then(|t| t.dyn_into::<HtmlElement>().ok()).is_some_and(|el| el.tag_name() == "INPUT");
        match (typing, ev.key().as_str()) {
            (true, "Escape") => {
                query.set(String::new());
                if let Some(input) = search_box.get() {
                    let _ = input.blur();
                }
            }
            (_, "ArrowDown") | (false, "j") => {
                ev.prevent_default();
                step(1);
            }
            (_, "ArrowUp") | (false, "k") => {
                ev.prevent_default();
                step(-1);
            }
            (false, "/") => {
                ev.prevent_default();
                if let Some(input) = search_box.get() {
                    let _ = input.focus();
                }
            }
            (false, "u") => toggle_unread(),
            (false, "s") => toggle_flag(),
            _ => {}
        }
    });
    window_event_listener(ev::resize, move |_| {
        if let Some(frame) = document().query_selector(".gm-reader__frame").ok().flatten() {
            fit(&frame.unchecked_into());
        }
    });
    set_interval(
        move || {
            desktop.refetch();
            folders.refetch();
            messages.refetch();
        },
        REFRESH,
    );

    let subtitle = move || {
        if !query.with(|q| q.trim().is_empty()) {
            return match visible.with(Vec::len) {
                1 => "1 result".to_string(),
                n => format!("{n} results"),
            };
        }
        let (total, unread) = all.with(|l| (l.len(), l.iter().filter(|m| m.unread).count()));
        match unread {
            0 => format!("{total} messages"),
            n => format!("{n} unread of {total}"),
        }
    };

    view! {
        <div class="gm-backdrop" aria-hidden="true">
            <div class="gm-backdrop__image"></div>
        </div>
        <div class="gm-window">
            <nav class="gm-sidebar gm-glass" aria-label="Folders">
                {move || match folders.get() {
                    None => ().into_any(),
                    Some(Err(e)) => view! { <p class="gm-sidebar__foot">{e}</p> }.into_any(),
                    Some(Ok(list)) => list
                        .into_iter()
                        .map(|f| {
                            let name = f.name.clone();
                            let here = Memo::new(move |_| folder.with(|c| *c == name));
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
                                <button class="gm-folder" aria-current=move || here.get().then_some("page") on:click=pick>
                                    {icon(folder_icon(&f.name))}
                                    <span class="gm-folder__name">{f.name}</span>
                                    {(f.unread > 0).then(|| view! { <span class="gm-folder__count">{f.unread}</span> })}
                                </button>
                            }
                        })
                        .collect_view()
                        .into_any(),
                }}
                <p class="gm-sidebar__foot" role="status">
                    {move || notice.get().or_else(|| updated.get().map(|t| format!("Updated {t}")))}
                </p>
            </nav>

            <main class="gm-content">
                <section class="gm-list-pane" aria-label="Messages">
                    <header class="gm-list-head">
                        <h1 class="gm-list-title">{move || folder.get()}</h1>
                        <p class="gm-list-sub">{subtitle}</p>
                        <label class="gm-search">
                            {icon("search")}
                            <input
                                node_ref=search_box
                                type="search"
                                placeholder="Search"
                                aria-label="Search this folder"
                                prop:value=move || query.get()
                                on:input=move |ev| query.set(event_target_value(&ev))
                            />
                            <kbd>"/"</kbd>
                        </label>
                    </header>
                    <div class="gm-list" role="listbox" aria-label="Messages">
                        {move || match messages.get() {
                            None => view! { <p class="gm-empty">"Loading…"</p> }.into_any(),
                            Some((_, Err(e))) => view! { <p class="gm-empty">{e}</p> }.into_any(),
                            Some(_) if visible.with(Vec::is_empty) => {
                                let text = if query.with(|q| q.trim().is_empty()) {
                                    "This folder is empty.".to_string()
                                } else {
                                    format!("Nothing matches “{}”.", query.get_untracked().trim())
                                };
                                view! { <p class="gm-empty">{text}</p> }.into_any()
                            }
                            Some(_) => view! {
                                <For
                                    each=move || visible.get()
                                    key=|m| (m.id.clone(), m.unread, m.flagged)
                                    children=move |m| row(m, selected, open)
                                />
                            }
                            .into_any(),
                        }}
                    </div>
                </section>

                <article class="gm-reader" aria-label="Message">
                    {move || {
                        let Some(id) = selected.get() else { return empty_reader().into_any() };
                        match message.get() {
                            Some(Ok(Some(full))) if full.id == id => {
                                reading(full, current, dark, original_colors, load_pictures, toggle_unread, toggle_flag)
                                    .into_any()
                            }
                            Some(Err(e)) => view! { <p class="gm-empty">{e}</p> }.into_any(),
                            _ => ().into_any(),
                        }
                    }}
                </article>
            </main>
        </div>
    }
}

fn row(m: Summary, selected: RwSignal<Option<String>>, open: impl Fn(&Summary) + Copy + 'static) -> impl IntoView {
    let id = m.id.clone();
    let is_selected = move || selected.with(|s| s.as_deref() == Some(id.as_str())).to_string();
    let no_subject = m.subject.is_none();
    let summary = m.clone();
    view! {
        <div
            class="gm-row"
            class=("is-unread", m.unread)
            role="option"
            aria-selected=is_selected
            id=format!("row-{}", m.id)
            on:click=move |_| open(&summary)
        >
            <span class="gm-row__from">{m.from}</span>
            <span class="gm-row__date">
                {m.flagged.then(|| view! { <span class="gm-row__flag" title="Flagged">{icon("flag")}</span> })}
                {m.date}
            </span>
            <span class="gm-row__subject" class=("is-empty", no_subject)>
                {m.subject.unwrap_or_else(|| "No subject".into())}
            </span>
            <span class="gm-row__snippet">{m.snippet}</span>
        </div>
    }
}

fn reading(
    m: Full,
    current: Memo<Option<Summary>>,
    dark: RwSignal<bool>,
    original_colors: RwSignal<bool>,
    load_pictures: RwSignal<bool>,
    toggle_unread: impl Fn() + Copy + 'static,
    toggle_flag: impl Fn() + Copy + 'static,
) -> impl IntoView {
    let unread = move || current.with(|c| c.as_ref().is_some_and(|m| m.unread));
    let flagged = move || current.with(|c| c.as_ref().is_some_and(|m| m.flagged));
    let sender = if m.from_name.is_empty() { m.from_addr.clone() } else { m.from_name.clone() };
    let sender_key = m.from_addr.to_lowercase();
    let trusted = !sender_key.is_empty() && picture_senders().contains(&sender_key);
    let pictures = move || trusted || load_pictures.get();
    let remote = m.remote_images;
    let address = (!m.from_name.is_empty() && !m.from_addr.is_empty()).then_some(m.from_addr);
    let no_subject = m.subject.is_none();
    let encrypted = m.attachments.iter().any(|a| a.name.ends_with(".asc"));
    let has_html = m.html.is_some();

    let body = match (m.html, m.text) {
        (Some(html), _) => view! {
            <iframe
                class="gm-reader__frame"
                sandbox="allow-same-origin"
                title="Message body"
                srcdoc=move || {
                    let adapt = if dark.get() && !original_colors.get() { FRAME_DARK } else { "" };
                    format!("{}{adapt}{html}", frame_head(pictures()))
                }
                on:load=move |ev| {
                    if let Some(frame) = ev.target().and_then(|t| t.dyn_into::<HtmlIFrameElement>().ok()) {
                        fit(&frame);
                    }
                }
            ></iframe>
        }
        .into_any(),
        (None, Some(text)) if !text.trim().is_empty() => view! { <div class="gm-reader__text">{text}</div> }.into_any(),
        _ if encrypted => view! {
            <p class="gm-reader__none">"This message is encrypted with OpenPGP. glassmail can’t open encrypted mail yet."</p>
        }
        .into_any(),
        _ => view! { <p class="gm-reader__none">"This message has no text."</p> }.into_any(),
    };

    view! {
        <div class="gm-actions gm-glass" role="toolbar" aria-label="Message actions">
            <button
                aria-label=move || if unread() { "Mark as read" } else { "Mark as unread" }
                data-tip=move || if unread() { "Mark as read (u)" } else { "Mark as unread (u)" }
                on:click=move |_| toggle_unread()
            >
                {move || icon(if unread() { "mail-open" } else { "mail" })}
            </button>
            <button
                aria-label="Flag"
                aria-pressed=move || flagged().to_string()
                data-tip=move || if flagged() { "Remove flag (s)" } else { "Flag (s)" }
                on:click=move |_| toggle_flag()
            >
                {icon("flag")}
            </button>
            {move || (has_html && dark.get()).then(|| view! {
                <button
                    aria-label=move || if original_colors.get() { "Match the dark theme" } else { "Show original colors" }
                    data-tip=move || if original_colors.get() { "Match the dark theme" } else { "Show original colors" }
                    on:click=move |_| original_colors.update(|o| *o = !*o)
                >
                    {move || icon(if original_colors.get() { "moon" } else { "sun" })}
                </button>
            })}
        </div>
        <header class="gm-reader__head">
            <h2 class="gm-reader__subject" class=("is-empty", no_subject)>
                {m.subject.unwrap_or_else(|| "No subject".into())}
            </h2>
            <p class="gm-reader__meta">
                <span class="gm-reader__from">{sender}</span>
                {address.map(|a| view! { <span>{a}</span> })}
                {(!m.to.is_empty()).then(|| view! { <span>"to "{m.to}</span> })}
                <time class="gm-reader__date">{m.date}</time>
            </p>
            {(!m.attachments.is_empty()).then(|| view! {
                <ul class="gm-attachments" aria-label="Attachments">
                    {m.attachments
                        .into_iter()
                        .map(|a| view! {
                            <li>
                                {icon("paperclip")}
                                <span>{a.name}</span>
                                <span class="gm-attachments__size">{size(a.size)}</span>
                            </li>
                        })
                        .collect_view()}
                </ul>
            })}
        </header>
        {move || (remote && !pictures()).then(|| {
            let key = sender_key.clone();
            view! {
                <div class="gm-pictures" role="status">
                    {icon("image-off")}
                    <p>"Pictures from the internet are blocked, so the sender can’t tell when you open this."</p>
                    <button on:click=move |_| load_pictures.set(true)>"Load pictures"</button>
                    {(!key.is_empty()).then(|| {
                        let label = format!("Always for {key}");
                        view! {
                            <button on:click=move |_| {
                                allow_pictures_from(&key);
                                load_pictures.set(true);
                            }>{label}</button>
                        }
                    })}
                </div>
            }
        })}
        {body}
    }
}

fn picture_senders() -> Vec<String> {
    window()
        .local_storage()
        .ok()
        .flatten()
        .and_then(|s| s.get_item(PICTURE_SENDERS).ok().flatten())
        .map(|v| v.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

fn allow_pictures_from(address: &str) {
    let mut senders = picture_senders();
    if !senders.iter().any(|s| s == address) {
        senders.push(address.to_string());
    }
    if let Some(storage) = window().local_storage().ok().flatten() {
        let _ = storage.set_item(PICTURE_SENDERS, &senders.join("\n"));
    }
}

fn empty_reader() -> impl IntoView {
    view! {
        <div class="gm-reader__empty">
            <p>"Pick a message to read it."</p>
            <p>
                <kbd>"j"</kbd>" and "<kbd>"k"</kbd>" move through the list, "
                <kbd>"u"</kbd>" marks unread, "<kbd>"s"</kbd>" flags, "<kbd>"/"</kbd>" searches."
            </p>
        </div>
    }
}

/// Puts the desktop's corners, gaps, font, colours and wallpaper on the page.
/// Returns whether the theme is dark, or None when there is no theme.
fn apply_desktop(d: &Desktop) -> Option<bool> {
    let root = document().document_element()?.dyn_into::<HtmlElement>().ok()?;
    let style = root.style();
    let set = |name: &str, value: &str| {
        let _ = style.set_property(name, value);
    };
    if let Some(r) = d.rounding {
        set("--wm-radius", &format!("{r}px"));
    }
    if let Some(g) = d.gap {
        set("--gap", &format!("{g}px"));
    }
    if let Some(font) = &d.font {
        set("--font-desktop", &format!("\"{font}\", var(--font-sans)"));
    }
    if let Some(url) = &d.wallpaper {
        set("--wallpaper", &format!("url(\"{url}\")"));
    }
    let palette = d.palette.as_ref()?;
    for (token, value) in palette.iter().filter(|(k, _)| *k != "mode") {
        set(&format!("--{}", token.replace('_', "-")), value);
    }
    let dark = palette.get("mode").is_none_or(|m| m != "light");
    let _ = root.set_attribute("data-theme", if dark { "dark" } else { "light" });
    Some(dark)
}

fn prefers_dark() -> bool {
    window().match_media("(prefers-color-scheme: dark)").ok().flatten().is_some_and(|m| m.matches())
}

/// Grows the mail frame to its content, so the whole reading pane scrolls as
/// one and the action bar floats over the message.
fn fit(frame: &HtmlIFrameElement) {
    let Some(doc) = frame.content_document().and_then(|d| d.document_element()) else { return };
    let style = HtmlElement::style(frame);
    let _ = style.set_property("height", "1px");
    let _ = style.set_property("height", &format!("{}px", doc.scroll_height()));
}

fn reveal(id: &str) {
    if let Some(row) = document().get_element_by_id(&format!("row-{id}")) {
        let opts = ScrollIntoViewOptions::new();
        opts.set_block(ScrollLogicalPosition::Nearest);
        row.scroll_into_view_with_scroll_into_view_options(&opts);
    }
}

fn clock() -> String {
    let now = js_sys::Date::new_0();
    format!("{:02}:{:02}", now.get_hours(), now.get_minutes())
}

fn size(bytes: usize) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} B"),
    }
}
