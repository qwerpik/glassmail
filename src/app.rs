use std::time::Duration;

use leptos::{ev, html, prelude::*, task::spawn_local};
use wasm_bindgen::{JsCast, prelude::Closure};
use web_sys::{Element, HtmlElement, HtmlIFrameElement, MouseEvent, ScrollIntoViewOptions, ScrollLogicalPosition};

use crate::api::{self, Desktop, Full, MailStatus, MarkRead, PicturePolicy, Settings, Summary, Theme};
use crate::keys::{self, Action};
use crate::onboarding::Onboarding;
use crate::settings::SettingsSheet;
use crate::{icons, search, tour};

/// How often to re-read the folders and pick up a changed desktop theme.
const REFRESH: Duration = Duration::from_secs(60);
/// Where v0.2 kept trusted picture senders; moved into config.toml on start.
const OLD_PICTURE_SENDERS: &str = "glassmail.pictures.senders";
/// "Mark as read after a few seconds".
const READ_DELAY: Duration = Duration::from_secs(3);
const TOAST_FOR: Duration = Duration::from_secs(6);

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
            r#"<style>html{{color-scheme:light only;background:transparent;color:#111}}body{{margin:0;padding:20px 28px 48px;font:15px/1.6 system-ui,sans-serif;overflow-wrap:anywhere}}img{{max-width:100%;height:auto}}a{{cursor:pointer}}</style>"#,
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
    let desktop = LocalResource::new(api::desktop);
    let setup = LocalResource::new(api::setup_state);
    let theme = RwSignal::new(Theme::Desktop);
    let dark = RwSignal::new(prefers_dark());
    // Set when setup finishes in this window, so the mail view takes over.
    let set_up = RwSignal::new(false);
    let tour = RwSignal::new(None::<usize>);
    let desktop_palette = Memo::new(move |_| desktop.get().and_then(Result::ok).is_some_and(|d| d.palette.is_some()));
    // Wait briefly for the desktop's look, so the window doesn't flash the fallback colours.
    let shown = RwSignal::new(false);
    set_timeout(
        move || {
            if !shown.get_untracked() {
                shown.set(true);
            }
        },
        Duration::from_millis(1500),
    );

    Effect::new(move |_| {
        if let Some(Ok(s)) = setup.get()
            && theme.get_untracked() != s.theme
        {
            theme.set(s.theme);
        }
    });
    Effect::new(move |_| {
        let d = desktop.get();
        // Setting a signal notifies even when the value is the same; that
        // would rebuild the setup screen on every look change.
        if d.is_some() && !shown.get_untracked() {
            shown.set(true);
        }
        dark.set(apply_look(d.and_then(Result::ok).as_ref(), theme.get()));
    });
    set_interval(move || desktop.refetch(), REFRESH);

    view! {
        <div class="gm-backdrop" aria-hidden="true">
            <div class="gm-backdrop__image"></div>
        </div>
        {move || match setup.get() {
            _ if !shown.get() => ().into_any(),
            None => ().into_any(),
            Some(Err(e)) => problem(e).into_any(),
            Some(Ok(api::SetupState { error: Some(e), .. })) => problem(e).into_any(),
            Some(Ok(s)) if !s.configured && !set_up.get() => view! {
                <Onboarding
                    detected=s.detected
                    theme
                    desktop_palette
                    on_done=move |_| {
                        set_up.set(true);
                        // After the mail window has laid out, so the tour can find its parts.
                        set_timeout(move || tour.set(Some(0)), Duration::from_millis(600));
                    }
                />
            }
            .into_any(),
            Some(Ok(_)) => view! { <Mail dark tour theme /> }.into_any(),
        }}
    }
}

fn problem(message: String) -> impl IntoView {
    view! {
        <div class="gm-onboard">
            <section class="gm-card gm-glass" role="alert">
                <h2>"glassmail can’t start"</h2>
                <p>{message}</p>
            </section>
        </div>
    }
}

/// A move that can be taken back.
#[derive(Clone, PartialEq)]
struct Moved {
    id: String,
    from: String,
    to: String,
}

#[derive(Clone, PartialEq)]
enum ToastAction {
    Undo(Moved),
    Reveal(String),
}

#[derive(Clone, PartialEq)]
struct Toast {
    serial: u64,
    text: String,
    action: Option<ToastAction>,
}

/// The mail window: folders, list, reading pane, and the sheets over them.
#[component]
fn Mail(dark: RwSignal<bool>, tour: RwSignal<Option<usize>>, theme: RwSignal<Theme>) -> impl IntoView {
    let folder = RwSignal::new(String::from("Inbox"));
    let selected = RwSignal::new(None::<String>);
    let query = RwSignal::new(String::new());
    let original_colors = RwSignal::new(false);
    let load_pictures = RwSignal::new(false);
    let updated = RwSignal::new(None::<String>);
    let status = RwSignal::new(None::<MailStatus>);
    let viewport = RwSignal::new(0u32);
    let settings = RwSignal::new(None::<Settings>);
    let settings_open = RwSignal::new(false);
    let picker = RwSignal::new(false);
    let confirm_empty = RwSignal::new(false);
    let toast = RwSignal::new(None::<Toast>);
    let toasts = StoredValue::new(0u64);
    let last_move = RwSignal::new(None::<Moved>);
    let search_box = NodeRef::<html::Input>::new();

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
    let refresh = move || {
        messages.refetch();
        folders.refetch();
    };

    spawn_local(async move {
        let Ok(mut s) = api::get_settings().await else { return };
        let old = old_picture_senders();
        let missing: Vec<String> = old.iter().filter(|a| !s.pictures.trusted.contains(a)).cloned().collect();
        for address in missing {
            if api::trust_sender(address.clone()).await.is_ok() {
                s.pictures.trusted.push(address);
            }
        }
        if !old.is_empty() {
            forget_old_picture_senders();
        }
        settings.set(Some(s));
    });
    let keymap = Memo::new(move |_| settings.with(|s| keys::keymap(&s.as_ref().map(|s| s.keys.clone()).unwrap_or_default())));
    let key = move |action: Action| keymap.with(|m| keys::show(&keys::key_of(m, action)));

    Effect::new(move |_| {
        if let Some(Ok(_)) = folders.get() {
            updated.set(Some(clock()));
        }
    });
    spawn_local(async move {
        if let Some(s) = api::mail_status().await {
            status.set(Some(s));
        }
    });
    api::on_mail_status(move |s| {
        if matches!(s, MailStatus::Done { .. }) {
            refresh();
        }
        status.set(Some(s));
    });
    api::on_mail_changed(refresh);

    let all = Memo::new(move |_| match messages.get() {
        Some((f, Ok(list))) if f == folder.get() => list,
        _ => Vec::new(),
    });
    let visible = Memo::new(move |_| query.with(|q| all.with(|list| search::filter(list, q))));
    let current = Memo::new(move |_| selected.get().and_then(|id| all.with(|l| l.iter().find(|m| m.id == id).cloned())));

    let show = move |text: String, action: Option<ToastAction>| {
        let serial = toasts.get_value() + 1;
        toasts.set_value(serial);
        toast.set(Some(Toast { serial, text, action }));
        set_timeout(
            move || {
                if toast.with_untracked(|t| t.as_ref().is_some_and(|t| t.serial == serial)) {
                    toast.set(None);
                }
            },
            TOAST_FOR,
        );
    };

    let change = move |id: String, add: &'static str, remove: &'static str| {
        let f = folder.get_untracked();
        spawn_local(async move {
            match api::set_flags(f, id, add, remove).await {
                Ok(()) => refresh(),
                Err(e) => show(e, None),
            }
        });
    };
    let dark_mail = move || settings.with_untracked(|s| s.as_ref().is_none_or(|s| s.look.dark_mail));
    // Opening marks a message read, now, after a few seconds or never, per Settings.
    let open = move |m: &Summary| {
        if selected.get_untracked().as_deref() != Some(m.id.as_str()) {
            original_colors.set(!dark_mail());
            load_pictures.set(false);
        }
        selected.set(Some(m.id.clone()));
        if !m.unread {
            return;
        }
        match settings.with_untracked(|s| s.as_ref().map_or(MarkRead::Open, |s| s.reading.mark_read)) {
            MarkRead::Open => change(m.id.clone(), "S", ""),
            MarkRead::Delay => {
                let id = m.id.clone();
                set_timeout(
                    move || {
                        if selected.get_untracked().as_deref() == Some(id.as_str()) {
                            change(id, "S", "");
                        }
                    },
                    READ_DELAY,
                );
            }
            MarkRead::Never => {}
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
        reveal_row(&list[next].id);
    };

    // Moves the open message, opens the one after it, and offers Undo.
    let move_current = move |to: String| {
        let Some(m) = current.get_untracked() else { return };
        let from = folder.get_untracked();
        if to == from {
            return;
        }
        let list = visible.get_untracked();
        let neighbour = list
            .iter()
            .position(|x| x.id == m.id)
            .and_then(|i| list.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))))
            .cloned();
        let moved = Moved { id: m.id.clone(), from: from.clone(), to: to.clone() };
        spawn_local(async move {
            match api::move_message(from, m.id, to.clone()).await {
                Ok(()) => {
                    match &neighbour {
                        Some(n) => open(n),
                        None => selected.set(None),
                    }
                    last_move.set(Some(moved.clone()));
                    show(moved_text(&to), Some(ToastAction::Undo(moved)));
                    refresh();
                }
                Err(e) => show(e, None),
            }
        });
    };
    let undo = move || {
        let Some(m) = last_move.get_untracked() else { return };
        last_move.set(None);
        toast.set(None);
        spawn_local(async move {
            match api::move_message(m.to.clone(), m.id.clone(), m.from.clone()).await {
                Ok(()) => {
                    if folder.get_untracked() == m.from {
                        selected.set(Some(m.id));
                    }
                    show("Moved back".into(), None);
                    refresh();
                }
                Err(e) => show(e, None),
            }
        });
    };
    let archive = move || move_current(if folder.get_untracked() == "Archive" { "Inbox" } else { "Archive" }.into());
    let trash = move || {
        if folder.get_untracked() == "Trash" {
            show("It’s already in Trash. Empty Trash deletes it for good.".into(), None);
        } else {
            move_current("Trash".into());
        }
    };
    let junk = move || move_current(if folder.get_untracked() == "Junk" { "Inbox" } else { "Junk" }.into());
    let run = move |action: Action| match action {
        Action::Next => step(1),
        Action::Previous => step(-1),
        Action::Search => {
            if let Some(input) = search_box.get() {
                let _ = input.focus();
            }
        }
        Action::Unread => toggle_unread(),
        Action::Flag => toggle_flag(),
        Action::Archive => archive(),
        Action::Delete => trash(),
        Action::Move => {
            if current.get_untracked().is_some() {
                picker.set(true);
            }
        }
        Action::Junk => junk(),
        Action::Undo => undo(),
        Action::CheckMail => spawn_local(api::check_mail()),
        Action::Settings => {
            if settings.with_untracked(Option::is_some) {
                settings_open.set(true);
            }
        }
        Action::Tour => tour.set(Some(0)),
    };

    let keys_listener = window_event_listener(ev::keydown, move |ev| {
        if ev.ctrl_key() || ev.alt_key() || ev.meta_key() || settings_open.get_untracked() {
            return;
        }
        if picker.get_untracked() || confirm_empty.get_untracked() {
            if ev.key() == "Escape" {
                ev.prevent_default();
                picker.set(false);
                confirm_empty.set(false);
            }
            return;
        }
        if let Some(at) = tour.get_untracked() {
            match ev.key().as_str() {
                "Escape" => tour.set(None),
                "ArrowRight" | "Enter" => tour.set((at + 1 < tour::len()).then_some(at + 1)),
                "ArrowLeft" => tour.set(Some(at.saturating_sub(1))),
                _ => return,
            }
            ev.prevent_default();
            return;
        }
        let key = ev.key();
        let typing = ev.target().and_then(|t| t.dyn_into::<HtmlElement>().ok()).is_some_and(|el| el.tag_name() == "INPUT");
        if typing {
            match key.as_str() {
                "Escape" => {
                    query.set(String::new());
                    if let Some(input) = search_box.get() {
                        let _ = input.blur();
                    }
                }
                "ArrowDown" => step(1),
                "ArrowUp" => step(-1),
                _ => return,
            }
            ev.prevent_default();
            return;
        }
        if let Some(action) = keymap.with_untracked(|m| keys::action_for(m, &key)) {
            ev.prevent_default();
            run(action);
        }
    });
    let resize_listener = window_event_listener(ev::resize, move |_| {
        viewport.update(|v| *v += 1);
        if let Some(frame) = document().query_selector(".gm-reader__frame").ok().flatten() {
            fit(&frame.unchecked_into());
        }
    });
    on_cleanup(move || {
        keys_listener.remove();
        resize_listener.remove();
    });
    set_interval(refresh, REFRESH);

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
    let foot = move || match status.get() {
        Some(MailStatus::Checking) => "Checking for mail…".into(),
        Some(MailStatus::Done { at, .. }) => format!("Updated {at}"),
        Some(MailStatus::Error { message }) => message,
        None => updated.get().map(|t| format!("Updated {t}")).unwrap_or_default(),
    };
    let emptiable = move || folder.with(|f| f == "Trash" || f == "Junk") && !all.with(Vec::is_empty);

    let open_attachment = move |index: usize| {
        let (Some(id), f) = (selected.get_untracked(), folder.get_untracked()) else { return };
        spawn_local(async move {
            if let Err(e) = api::open_attachment(f, id, index).await {
                show(e, None);
            }
        });
    };
    let save_attachment = move |index: usize| {
        let (Some(id), f) = (selected.get_untracked(), folder.get_untracked()) else { return };
        spawn_local(async move {
            match api::save_attachment(f, id, index).await {
                Ok(path) => {
                    let name = path.rsplit('/').next().unwrap_or_default().to_string();
                    show(format!("Saved {name} to Downloads"), Some(ToastAction::Reveal(path)));
                }
                Err(e) => show(e, None),
            }
        });
    };
    let open_link = move |url: String| {
        spawn_local(async move {
            if let Err(e) = api::open_link(url).await {
                show(e, None);
            }
        });
    };

    let reading = move |m: Full| {
        let unread = move || current.with(|c| c.as_ref().is_some_and(|m| m.unread));
        let flagged = move || current.with(|c| c.as_ref().is_some_and(|m| m.flagged));
        let sender = if m.from_name.is_empty() { m.from_addr.clone() } else { m.from_name.clone() };
        let sender_key = m.from_addr.to_lowercase();
        let policy = move || settings.with(|s| s.as_ref().map_or(PicturePolicy::Ask, |s| s.pictures.policy));
        let trusted = {
            let key = sender_key.clone();
            move || !key.is_empty() && settings.with(|s| s.as_ref().is_some_and(|s| s.pictures.trusted.contains(&key)))
        };
        let pictures = {
            let trusted = trusted.clone();
            move || match policy() {
                PicturePolicy::Always => true,
                PicturePolicy::Never => false,
                PicturePolicy::Ask => trusted() || load_pictures.get(),
            }
        };
        let remote = m.remote_images;
        let address = (!m.from_name.is_empty() && !m.from_addr.is_empty()).then_some(m.from_addr);
        let no_subject = m.subject.is_none();
        let encrypted = m.attachments.iter().any(|a| a.name.ends_with(".asc"));
        let has_html = m.html.is_some();
        let in_folder = move |name: &str| folder.with(|f| f == name);

        let body = match (m.html, m.text) {
            (Some(html), _) => {
                let pictures = pictures.clone();
                view! {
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
                                catch_links(&frame, open_link);
                            }
                        }
                    ></iframe>
                }
                .into_any()
            }
            (None, Some(text)) if !text.trim().is_empty() => {
                view! { <div class="gm-reader__text">{linkify(&text, open_link)}</div> }.into_any()
            }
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
                    data-tip=move || format!("{} ({})", if unread() { "Mark as read" } else { "Mark as unread" }, key(Action::Unread))
                    on:click=move |_| toggle_unread()
                >
                    {move || icon(if unread() { "mail-open" } else { "mail" })}
                </button>
                <button
                    aria-label="Flag"
                    aria-pressed=move || flagged().to_string()
                    data-tip=move || format!("{} ({})", if flagged() { "Remove flag" } else { "Flag" }, key(Action::Flag))
                    on:click=move |_| toggle_flag()
                >
                    {icon("flag")}
                </button>
                <span class="gm-actions__sep"></span>
                <button
                    aria-label=move || if in_folder("Archive") { "Move to Inbox" } else { "Archive" }
                    data-tip=move || format!("{} ({})", if in_folder("Archive") { "Move to Inbox" } else { "Archive" }, key(Action::Archive))
                    on:click=move |_| archive()
                >
                    {move || icon(if in_folder("Archive") { "inbox" } else { "archive" })}
                </button>
                <button aria-label="Move to Trash" data-tip=move || format!("Move to Trash ({})", key(Action::Delete)) on:click=move |_| trash()>
                    {icon("trash-2")}
                </button>
                <button aria-label="Move to a folder" data-tip=move || format!("Move to a folder ({})", key(Action::Move)) on:click=move |_| picker.set(true)>
                    {icon("folder-input")}
                </button>
                <button
                    aria-label=move || if in_folder("Junk") { "Not junk" } else { "Junk" }
                    data-tip=move || format!("{} ({})", if in_folder("Junk") { "Not junk" } else { "Junk" }, key(Action::Junk))
                    on:click=move |_| junk()
                >
                    {move || icon(if in_folder("Junk") { "inbox" } else { "octagon-alert" })}
                </button>
                {move || (has_html && dark.get()).then(|| view! {
                    <span class="gm-actions__sep"></span>
                    <button
                        aria-label=move || if original_colors.get() { "Match the dark look" } else { "Show original colours" }
                        data-tip=move || if original_colors.get() { "Match the dark look" } else { "Show original colours" }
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
                            .map(|a| {
                                let index = a.index;
                                let save_label = format!("Save {} to Downloads", a.name);
                                view! {
                                    <li>
                                        <button class="gm-attachment" data-tip="Open" on:click=move |_| open_attachment(index)>
                                            {icon("paperclip")}
                                            <span>{a.name}</span>
                                            <span class="gm-attachments__size">{size(a.size)}</span>
                                        </button>
                                        <button class="gm-attachment__save" aria-label=save_label data-tip="Save to Downloads" on:click=move |_| save_attachment(index)>
                                            {icon("download")}
                                        </button>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                })}
            </header>
            {move || (remote && policy() == PicturePolicy::Ask && !pictures()).then(|| {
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
                                    let address = key.clone();
                                    load_pictures.set(true);
                                    spawn_local(async move {
                                        match api::trust_sender(address.clone()).await {
                                            Ok(()) => settings.update(|s| {
                                                if let Some(s) = s.as_mut() {
                                                    s.pictures.trusted.push(address);
                                                }
                                            }),
                                            Err(e) => show(e, None),
                                        }
                                    });
                                }>{label}</button>
                            }
                        })}
                    </div>
                }
            })}
            {body}
        }
    };

    let empty_now = move || {
        let f = folder.get_untracked();
        confirm_empty.set(false);
        spawn_local(async move {
            match api::empty_folder(f.clone()).await {
                Ok(n) => {
                    selected.set(None);
                    show(format!("Deleted {} from {f} for good", count(n, "message")), None);
                    refresh();
                }
                Err(e) => show(e, None),
            }
        });
    };

    view! {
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
                <div class="gm-sidebar__tools">
                    <button
                        class="gm-sidebar__foot"
                        role="status"
                        data-tip=move || format!("Check for mail now ({})", key(Action::CheckMail))
                        on:click=move |_| spawn_local(api::check_mail())
                    >
                        {icon("refresh-cw")}
                        <span>{foot}</span>
                    </button>
                    <button
                        class="gm-sidebar__settings"
                        aria-label="Settings"
                        data-tip=move || format!("Settings ({})", key(Action::Settings))
                        on:click=move |_| run(Action::Settings)
                    >
                        {icon("settings")}
                    </button>
                </div>
            </nav>

            <main class="gm-content">
                <section class="gm-list-pane" aria-label="Messages">
                    <header class="gm-list-head">
                        <div class="gm-list-head__row">
                            <h1 class="gm-list-title">{move || folder.get()}</h1>
                            {move || emptiable().then(|| view! {
                                <button class="gm-btn gm-btn--small" on:click=move |_| confirm_empty.set(true)>
                                    {move || format!("Empty {}", folder.get())}
                                </button>
                            })}
                        </div>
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
                            <kbd>{move || key(Action::Search)}</kbd>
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
                        let Some(id) = selected.get() else { return empty_reader(keymap).into_any() };
                        match message.get() {
                            Some(Ok(Some(full))) if full.id == id => reading(full).into_any(),
                            Some(Err(e)) => view! { <p class="gm-empty">{e}</p> }.into_any(),
                            _ => ().into_any(),
                        }
                    }}
                </article>
            </main>
        </div>

        {move || picker.get().then(|| {
            let names = folders.get().and_then(Result::ok).unwrap_or_default().into_iter().map(|f| f.name).collect();
            folder_picker(names, folder.get_untracked(), picker, move_current)
        })}
        {move || confirm_empty.get().then(|| {
            let f = folder.get_untracked();
            let n = all.with_untracked(Vec::len);
            view! {
                <div class="gm-sheet-backdrop" on:click=move |_| confirm_empty.set(false)></div>
                <section class="gm-confirm gm-card gm-glass" role="alertdialog" aria-modal="true" aria-label=format!("Empty {f}")>
                    <h2>{format!("Empty {f}?")}</h2>
                    <p>{format!("{} will be deleted for good. This can’t be undone.", count(n, "message"))}</p>
                    <div class="gm-card__actions">
                        <button class="gm-btn" on:click=move |_| confirm_empty.set(false)>"Cancel"</button>
                        <button class="gm-btn gm-btn--danger" on:click=move |_| empty_now()>"Delete for good"</button>
                    </div>
                </section>
            }
        })}
        {move || settings_open.get().then(|| view! { <SettingsSheet saved=settings open=settings_open theme tour /> })}
        {move || toast.get().map(|t| view! {
            <div class="gm-toast gm-glass" role="status">
                <span>{t.text}</span>
                {t.action.map(|a| match a {
                    ToastAction::Undo(_) => view! {
                        <button on:click=move |_| undo()>{move || format!("Undo ({})", key(Action::Undo))}</button>
                    }
                    .into_any(),
                    ToastAction::Reveal(path) => view! {
                        <button on:click=move |_| {
                            let path = path.clone();
                            spawn_local(async move {
                                let _ = api::reveal(path).await;
                            });
                        }>"Show"</button>
                    }
                    .into_any(),
                })}
            </div>
        })}
        {move || tour.get().map(|at| tour::view(at, tour, viewport))}
    }
}

/// Picks a folder to move the open message to; typing a new name makes one.
fn folder_picker(
    names: Vec<String>,
    from: String,
    open: RwSignal<bool>,
    move_to: impl Fn(String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let filter = RwSignal::new(String::new());
    let input = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if let Some(i) = input.get() {
            let _ = i.focus();
        }
    });
    let options = Memo::new(move |_| {
        let q = filter.get().trim().to_lowercase();
        let mut out: Vec<(String, bool)> = names
            .iter()
            .filter(|n| **n != from && (q.is_empty() || n.to_lowercase().contains(&q)))
            .map(|n| (n.clone(), false))
            .collect();
        let typed = filter.get().trim().to_string();
        if !typed.is_empty() && !names.iter().any(|n| n.eq_ignore_ascii_case(&typed)) {
            out.push((typed, true));
        }
        out
    });
    let pick = move |name: String| {
        open.set(false);
        move_to(name);
    };
    view! {
        <div class="gm-sheet-backdrop" on:click=move |_| open.set(false)></div>
        <section class="gm-picker gm-card gm-glass" role="dialog" aria-modal="true" aria-label="Move to a folder">
            <h2>"Move to"</h2>
            <label class="gm-field">
                <span>"Folder"</span>
                <input
                    node_ref=input
                    placeholder="Type to find or make a folder"
                    prop:value=move || filter.get()
                    on:input=move |ev| filter.set(event_target_value(&ev))
                    on:keydown=move |ev| {
                        if ev.key() == "Enter"
                            && let Some((name, _)) = options.with_untracked(|o| o.first().cloned())
                        {
                            ev.prevent_default();
                            pick(name);
                        }
                    }
                />
            </label>
            <ul class="gm-list-plain gm-picker__list">
                {move || options
                    .get()
                    .into_iter()
                    .map(|(name, new)| {
                        let label = if new { format!("New folder “{name}”") } else { name.clone() };
                        view! {
                            <li>
                                <button class="gm-folder" on:click=move |_| pick(name.clone())>
                                    {icon(if new { "folder" } else { folder_icon(&label) })}
                                    <span class="gm-folder__name">{label}</span>
                                </button>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        </section>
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

fn empty_reader(keymap: Memo<Vec<(Action, String)>>) -> impl IntoView {
    let key = move |a: Action| keymap.with(|m| keys::show(&keys::key_of(m, a)));
    view! {
        <div class="gm-reader__empty">
            <p>"Pick a message to read it."</p>
            <p>
                <kbd>{key(Action::Next)}</kbd>" and "<kbd>{key(Action::Previous)}</kbd>" move, "
                <kbd>{key(Action::Archive)}</kbd>" archives, "<kbd>{key(Action::Delete)}</kbd>" moves to Trash, "
                <kbd>{key(Action::Settings)}</kbd>" opens Settings."
            </p>
        </div>
    }
}

/// The toast after a move: "Archived", "Moved to Trash"…
fn moved_text(to: &str) -> String {
    match to {
        "Archive" => "Archived".into(),
        to => format!("Moved to {to}"),
    }
}

/// Links in a mail frame open in the browser instead of inside the frame.
/// The frame shares our origin (no scripts run in it), so its document is
/// reachable; its elements come from another realm, hence the unchecked casts.
fn catch_links(frame: &HtmlIFrameElement, open: impl Fn(String) + Copy + 'static) {
    let Some(doc) = frame.content_document() else { return };
    let handler = Closure::<dyn Fn(MouseEvent)>::new(move |e: MouseEvent| {
        let Some(target) = e.target() else { return };
        if !js_sys::Reflect::has(&target, &"closest".into()).unwrap_or(false) {
            return;
        }
        let link = target.unchecked_into::<Element>().closest("a[href]").ok().flatten();
        if let Some(href) = link.and_then(|a| a.get_attribute("href")) {
            e.prevent_default();
            open(href.trim().to_string());
        }
    });
    let _ = doc.add_event_listener_with_callback("click", handler.as_ref().unchecked_ref());
    // Lives as long as the frame's document.
    handler.forget();
}

/// Plain text with its web addresses made into links.
fn linkify(text: &str, open: impl Fn(String) + Copy + 'static) -> impl IntoView {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(start) = ["https://", "http://"].iter().filter_map(|p| rest.find(p)).min() {
        let (before, from) = rest.split_at(start);
        let end = from.find(|c: char| c.is_whitespace() || "<>\"'".contains(c)).unwrap_or(from.len());
        let url = from[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
        parts.push(view! { <span>{before.to_string()}</span> }.into_any());
        let href = url.to_string();
        parts.push(
            view! {
                <a href=href.clone() on:click=move |ev| {
                    ev.prevent_default();
                    open(href.clone());
                }>{url.to_string()}</a>
            }
            .into_any(),
        );
        rest = &from[url.len()..];
    }
    parts.push(view! { <span>{rest.to_string()}</span> }.into_any());
    parts
}

fn old_picture_senders() -> Vec<String> {
    window()
        .local_storage()
        .ok()
        .flatten()
        .and_then(|s| s.get_item(OLD_PICTURE_SENDERS).ok().flatten())
        .map(|v| v.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

fn forget_old_picture_senders() {
    if let Some(storage) = window().local_storage().ok().flatten() {
        let _ = storage.remove_item(OLD_PICTURE_SENDERS);
    }
}

/// Puts the desktop's corners, gaps, font and wallpaper on the page, and its
/// colours unless a fixed light or dark look was chosen. Returns whether the
/// page is dark.
fn apply_look(d: Option<&Desktop>, theme: Theme) -> bool {
    let Some(root) = document().document_element().and_then(|e| e.dyn_into::<HtmlElement>().ok()) else {
        return prefers_dark();
    };
    let style = HtmlElement::style(&root);
    let set = |name: &str, value: &str| {
        let _ = style.set_property(name, value);
    };
    if let Some(d) = d {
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
    }
    let palette = d.and_then(|d| d.palette.as_ref());
    let colours = palette.into_iter().flatten().filter(|(k, _)| *k != "mode");
    let var = |token: &str| format!("--{}", token.replace('_', "-"));
    match (theme, palette) {
        (Theme::Desktop, Some(p)) => {
            for (token, value) in colours {
                set(&var(token), value);
            }
            let dark = p.get("mode").is_none_or(|m| m != "light");
            let _ = root.set_attribute("data-theme", if dark { "dark" } else { "light" });
            dark
        }
        (fixed, _) => {
            for (token, _) in colours {
                let _ = style.remove_property(&var(token));
            }
            match fixed {
                Theme::Light => {
                    let _ = root.set_attribute("data-theme", "light");
                    false
                }
                Theme::Dark => {
                    let _ = root.set_attribute("data-theme", "dark");
                    true
                }
                Theme::Desktop => {
                    let _ = root.remove_attribute("data-theme");
                    prefers_dark()
                }
            }
        }
    }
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

fn reveal_row(id: &str) {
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

fn count(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}
