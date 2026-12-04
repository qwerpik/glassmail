use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use leptos::{ev, html, prelude::*, task::spawn_local};
use wasm_bindgen::{JsCast, prelude::Closure};
use web_sys::{Element, HtmlElement, HtmlIFrameElement, MouseEvent};

use crate::api::{self, Desktop, Draft, Full, MailStatus, MarkRead, PicturePolicy, Settings, Summary, Theme};
use crate::compose::Compose;
use crate::i18n::{self, t, tf};
use crate::keys::{self, Action};
use crate::mobile::{self, Navigation, Pane};
use crate::onboarding::Onboarding;
use crate::settings::SettingsSheet;
use crate::{bars, icons, search, tour};

/// How often to re-read the folders and pick up a changed desktop theme.
const REFRESH: Duration = Duration::from_secs(60);
/// Where v0.2 kept trusted picture senders; moved into config.toml on start.
const OLD_PICTURE_SENDERS: &str = "origami.pictures.senders";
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
            r#"<style>html{{color-scheme:light only;background:transparent;color:#111}}body{{margin:0;padding:16px 16px 32px;font:15px/1.6 system-ui,sans-serif;overflow-wrap:anywhere}}img{{max-width:100%;height:auto}}a{{cursor:pointer}}</style>"#,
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

/// A folder's icon in outline, and filled for when it's the current folder.
fn nav_icon(name: &'static str) -> impl IntoView {
    view! {
        <span class="gm-ico gm-ico--line" inner_html=icons::svg(name)></span>
        <span class="gm-ico gm-ico--fill" inner_html=icons::filled(name)></span>
    }
}

/// The shapes an avatar can take (`--shape-*` in tokens.css).
const SHAPES: [&str; 9] = ["circle", "cookie-4", "cookie-6", "cookie-7", "cookie-9", "cookie-12", "clover-4", "sunny", "pentagon"];
/// How many hues there are (`--hue-0` …).
const HUES: u32 = 8;

/// FNV-1a, then mixed, so short names still spread over every hue and shape.
fn name_hash(name: &str) -> u32 {
    let h = name.trim().to_lowercase().bytes().fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x01000193));
    (h ^ (h >> 16)).wrapping_mul(0x045d9f3b)
}

/// A sender's own hue: their avatar's, and the open message's cover.
pub fn tone(name: &str) -> u32 {
    (name_hash(name) >> 29) % HUES
}

/// A sender's initial in a shape and colour of their own, the same every time.
pub fn avatar(name: &str) -> impl IntoView + use<> {
    let shape = SHAPES[(name_hash(name) >> 12) as usize % SHAPES.len()];
    let initial = name.trim().chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    view! {
        <span class="gm-avatar" aria-hidden="true" data-shape=shape data-tone=tone(name)>
            {initial}
        </span>
    }
}

/// Each folder's colour in the rail: Inbox blue, Drafts amber, Sent green,
/// Archive orange, Trash rose, Junk pink, the rest violet.
fn folder_hue(name: &str) -> u32 {
    match name {
        "Inbox" => 0,
        "Drafts" => 1,
        "Sent" => 2,
        "Archive" => 3,
        "Trash" => 4,
        "Junk" => 5,
        _ => 6,
    }
}

/// One avatar per account above the folders, with its Inbox's unread count;
/// a click or Ctrl+1 … Ctrl+9 shows that account. The + adds another.
fn account_switcher(
    list: Vec<api::Mailbox>,
    here: Memo<String>,
    switch_to: impl Fn(String) + Copy + 'static,
    add: impl Fn() + Copy + 'static,
    keymap: Memo<Vec<(Action, String)>>,
) -> impl IntoView {
    let next = move || keys::show(&keymap.with(|m| keys::key_of(m, Action::NextAccount)));
    view! {
        <div class="gm-switcher">
            <div class="gm-switcher__row" role="tablist" aria-label=t("Accounts")>
                {
                    let unread: usize = list.iter().flat_map(|b| b.folders.iter()).filter(|f| f.name == "Inbox").map(|f| f.unread).sum();
                    let on = move || here.with(|h| h == ALL);
                    view! {
                        <button
                            class="gm-switcher__account gm-switcher__all"
                            role="tab"
                            aria-selected=move || on().to_string()
                            aria-label=tf("{}, {} unread", &[&account_name(ALL), &unread])
                            data-tip=format!("{} (Ctrl+0)", account_name(ALL))
                            on:click=move |_| switch_to(ALL.to_string())
                        >
                            <span class="gm-switcher__stack" aria-hidden="true">{icon("inbox")}</span>
                            {(unread > 0).then(|| view! { <span class="gm-switcher__count">{if unread > 99 { "99+".to_string() } else { unread.to_string() }}</span> })}
                        </button>
                    }
                }
                {list
                    .into_iter()
                    .enumerate()
                    .map(|(i, b)| {
                        let address = b.account.clone();
                        let unread = b.folders.iter().find(|f| f.name == "Inbox").map_or(0, |f| f.unread);
                        let on = {
                            let address = address.clone();
                            move || here.with(|h| *h == address)
                        };
                        let tip = {
                            let address = address.clone();
                            move || if i < 9 { format!("{address} (Ctrl+{})", i + 1) } else { address.clone() }
                        };
                        let label = if unread > 0 { tf("{}, {} unread", &[&address, &unread]) } else { address.clone() };
                        view! {
                            <button
                                class="gm-switcher__account"
                                role="tab"
                                aria-selected=move || on().to_string()
                                aria-label=label
                                data-tip=tip
                                on:click={
                                    let address = address.clone();
                                    move |_| switch_to(address.clone())
                                }
                            >
                                {avatar(&address)}
                                {(unread > 0).then(|| view! { <span class="gm-switcher__count">{if unread > 99 { "99+".to_string() } else { unread.to_string() }}</span> })}
                            </button>
                        }
                    })
                    .collect_view()}
                <button class="gm-switcher__account gm-switcher__add" aria-label=t("Add an account") data-tip=t("Add an account") on:click=move |_| add()>
                    {icon("add")}
                </button>
            </div>
            <p class="gm-sidebar__account" data-tip=move || tf("Next account ({})", &[&next()])>{move || account_name(&here.get())}</p>
        </div>
    }
}

/// An account as shown: its address, or "All inboxes" for every account.
fn account_name(account: &str) -> String {
    if account == ALL { t("All inboxes").to_string() } else { account.to_string() }
}

/// Every account's folders as one list (for the unified view): Inbox,
/// Drafts and the rest in the order they first appear, unread counts added up.
fn every_account(list: Vec<api::Mailbox>) -> api::Mailbox {
    let mut folders: Vec<api::Folder> = Vec::new();
    for f in list.into_iter().flat_map(|b| b.folders) {
        match folders.iter_mut().find(|g| g.name == f.name) {
            Some(g) => {
                g.total += f.total;
                g.unread += f.unread;
            }
            None => folders.push(f),
        }
    }
    api::Mailbox { account: ALL.to_string(), folders, error: None }
}

fn greeting() -> &'static str {
    match js_sys::Date::new_0().get_hours() {
        5..=11 => t("Good morning"),
        12..=17 => t("Good afternoon"),
        _ => t("Good evening"),
    }
}

fn folder_icon(name: &str) -> &'static str {
    match name {
        "Inbox" => "inbox",
        "Sent" => "send",
        "Drafts" => "draft",
        "Junk" => "report",
        "Trash" => "delete",
        "Archive" => "archive",
        _ => "folder",
    }
}

#[component]
pub fn App() -> impl IntoView {
    let desktop = LocalResource::new(api::desktop);
    let setup = LocalResource::new(api::setup_state);
    let theme = RwSignal::new(Theme::Desktop);
    let system_dark = bars::media_signal("(prefers-color-scheme: dark)");
    let narrow = bars::media_signal("(width < 600px)");
    let dark = RwSignal::new(system_dark.get_untracked());
    // Set when setup finishes in this window, so the mail view takes over.
    let set_up = RwSignal::new(false);
    let tour = RwSignal::new(None::<usize>);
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
        let _ = narrow.get();
        dark.set(apply_look(d.and_then(Result::ok).as_ref(), theme.get(), system_dark.get()));
    });
    set_interval(move || desktop.refetch(), REFRESH);

    view! {
        {move || match setup.get() {
            _ if !shown.get() => ().into_any(),
            None => ().into_any(),
            Some(Err(e)) => problem(e).into_any(),
            Some(Ok(api::SetupState { error: Some(e), .. })) => problem(e).into_any(),
            Some(Ok(s)) if !s.configured && !set_up.get() => view! {
                <Onboarding
                    detected=s.detected
                    theme
                    on_done=move |_| {
                        set_up.set(true);
                        // After the mail window has laid out, so the tour can find its parts.
                        if !mobile::narrow() {
                            set_timeout(move || tour.set(Some(0)), Duration::from_millis(600));
                        }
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
            <section class="gm-card" role="alert">
                <h2>{t("Origami can’t start")}</h2>
                <p>{message}</p>
            </section>
        </div>
    }
}

/// Where the list is: an account (empty: the one Maildir there is) and a folder.
#[derive(Clone, PartialEq, Default)]
struct Place {
    account: String,
    folder: String,
}

/// Messages moved together, so they can go back together.
#[derive(Clone, PartialEq)]
struct Moved {
    ids: Vec<String>,
    from: Place,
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

/// The open message: a file key is only unique within one folder of one account.
#[derive(Clone, PartialEq, Debug)]
struct Sel {
    account: String,
    folder: String,
    id: String,
}

impl Sel {
    fn of(m: &Summary) -> Sel {
        Sel { account: m.account.clone(), folder: m.folder.clone(), id: m.id.clone() }
    }

    /// The list row's HTML id (aria-activedescendant points at it).
    fn dom_id(&self) -> String {
        let raw = format!("row-{}-{}-{}", self.account, self.folder, self.id);
        raw.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect()
    }
}

/// A list row: one message, or a conversation shown by its newest message.
#[derive(Clone, PartialEq)]
struct Row {
    lead: Summary,
    /// The row's messages in this folder, newest first.
    ids: Vec<String>,
    unread: bool,
    flagged: bool,
}

/// Height of a list row with its gap (`.gm-row` in material.css); only rows in view are drawn.
const ROW: i32 = 104;
/// The place's account for every account at once (the unified Inbox).
const ALL: &str = "*";
/// Rows drawn above and below the visible ones, so fast scrolling stays filled.
const OVERSCAN: i32 = 6;
/// The index is asked once typing pauses this long.
const SEARCH_DELAY: Duration = Duration::from_millis(150);

/// What the messages in the reading pane share.
#[derive(Clone, Copy)]
struct Reader {
    place: RwSignal<Place>,
    dark: RwSignal<bool>,
    original_colors: RwSignal<bool>,
    settings: RwSignal<Option<Settings>>,
    /// Messages whose pictures were allowed this once.
    allowed: RwSignal<Vec<String>>,
    /// Whether an open message has HTML (the colours switch only works there).
    has_html: RwSignal<bool>,
    tell: Callback<(String, Option<ToastAction>)>,
}

/// The mail window: folders, list, reading pane, and the sheets over them.
#[component]
fn Mail(dark: RwSignal<bool>, tour: RwSignal<Option<usize>>, theme: RwSignal<Theme>) -> impl IntoView {
    let place = RwSignal::new(Place { account: String::new(), folder: "Inbox".into() });
    let selected = RwSignal::new(None::<Sel>);
    let query = RwSignal::new(String::new());
    // The index's answer, with the place and words it was asked for.
    let found = RwSignal::new(None::<(Place, String, Vec<Summary>)>);
    let generation = RwSignal::new(0u32);
    let original_colors = RwSignal::new(false);
    let allowed = RwSignal::new(Vec::<String>::new());
    let has_html = RwSignal::new(false);
    let expanded = RwSignal::new(HashSet::<String>::new());
    // Unread when opened: they start open in the conversation.
    let fresh = RwSignal::new(Vec::<String>::new());
    let updated = RwSignal::new(None::<String>);
    let status = RwSignal::new(None::<MailStatus>);
    let viewport = RwSignal::new(0u32);
    let settings = RwSignal::new(None::<Settings>);
    let settings_open = RwSignal::new(false);
    let settings_add = RwSignal::new(false);
    let picker = RwSignal::new(false);
    // Empty Trash or Junk, asked about: the folder of the account it was asked for, and how many.
    let confirm_empty = RwSignal::new(None::<(Place, usize)>);
    let compose = RwSignal::new(None::<Draft>);
    let phone = Navigation::new(move || compose.with_untracked(Option::is_some));
    let folder_menu = NodeRef::<html::Button>::new();
    let close_folders = NodeRef::<html::Button>::new();
    let dropped = RwSignal::new(Vec::<String>::new());
    let toast = RwSignal::new(None::<Toast>);
    let toasts = StoredValue::new(0u64);
    let last_move = RwSignal::new(None::<Moved>);
    let search_box = NodeRef::<html::Input>::new();
    let list_box = NodeRef::<html::Div>::new();
    let scroll = RwSignal::new(0i32);
    let list_height = RwSignal::new(800i32);

    let mailboxes = LocalResource::new(api::list_folders);
    // Tagged with its place, so a list still loading never shows under the next
    // folder's name. Loaded by hand: as a resource keyed on `place` it didn't
    // reload when the folder changed.
    let messages = RwSignal::new(None::<(Place, Result<Vec<Summary>, String>)>);
    let loads = StoredValue::new(0u64);
    let load = move || {
        let p = place.get_untracked();
        let n = loads.get_value() + 1;
        loads.set_value(n);
        spawn_local(async move {
            let list = api::list_messages(p.account.clone(), p.folder.clone()).await;
            // A newer load wins over an older one that answers late.
            if loads.get_value() == n {
                messages.set(Some((p, list)));
            }
        });
    };
    load();
    let refresh = move || {
        load();
        mailboxes.refetch();
        generation.update(|g| *g += 1);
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
        // config.toml decides the language; the stored copy only speeds up the first frame.
        if i18n::apply(s.look.language) {
            let _ = window().location().reload();
            return;
        }
        settings.set(Some(s));
    });
    let keymap = Memo::new(move |_| settings.with(|s| keys::keymap(&s.as_ref().map(|s| s.keys.clone()).unwrap_or_default())));
    let key = move |action: Action| keymap.with(|m| keys::show(&keys::key_of(m, action)));
    let conversations = move || settings.with(|s| s.as_ref().is_none_or(|s| s.reading.conversations));
    let accounts = Memo::new(move |_| settings.with(|s| s.as_ref().map(|s| s.accounts.iter().map(|a| a.address.clone()).collect::<Vec<_>>()).unwrap_or_default()));

    Effect::new(move |_| {
        if let Some(Ok(list)) = mailboxes.get() {
            updated.set(Some(clock()));
            // Start in (or fall back to) the first account's Inbox.
            if !place.with_untracked(|p| (p.account == ALL && list.len() > 1) || list.iter().any(|b| b.account == p.account))
                && let Some(first) = list.first()
            {
                place.set(Place { account: first.account.clone(), folder: "Inbox".into() });
                load();
            }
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
        Some((p, Ok(list))) if p == place.get() => list,
        _ => Vec::new(),
    });
    let rows = Memo::new(move |_| {
        let q = query.get();
        if !q.trim().is_empty() {
            // The index's answer once it's in; until then, the quick one from the list.
            let list = match found.get() {
                Some((at, asked, list)) if asked == q && place.with(|p| *p == at) => list,
                _ => all.with(|l| search::filter(l, &q)),
            };
            return list.into_iter().map(single).collect::<Vec<_>>();
        }
        all.with(|list| if conversations() { group(list) } else { list.iter().cloned().map(single).collect() })
    });
    // The open row; a message a search leaves out stays open too.
    let current = Memo::new(move |_| {
        let sel = selected.get()?;
        rows.with(|r| r.iter().find(|row| row.has(&sel)).cloned())
            .or_else(|| all.with(|l| l.iter().find(|m| Sel::of(m) == sel).cloned().map(single)))
    });
    let talk = LocalResource::new(move || {
        let sel = selected.get();
        generation.track();
        async move {
            match sel {
                // Tagged with the selection it answers, so a late answer never stands in for the next one.
                Some(sel) => api::conversation(sel.account.clone(), sel.folder.clone(), sel.id.clone()).await.map(|list| Some((sel, list))),
                None => Ok(None),
            }
        }
    });

    Effect::new(move |_| {
        let q = query.get();
        let p = place.get();
        generation.track();
        if q.trim().is_empty() {
            found.set(None);
            return;
        }
        set_timeout(
            move || {
                if query.get_untracked() != q {
                    return;
                }
                spawn_local(async move {
                    if let Ok(list) = api::search(p.account.clone(), p.folder.clone(), q.clone()).await
                        && query.get_untracked() == q
                        && place.get_untracked() == p
                    {
                        found.set(Some((p, q, list)));
                    }
                });
            },
            SEARCH_DELAY,
        );
    });
    // A newly opened conversation starts with its newest, the opened and the unread messages open.
    Effect::new(move |seen: Option<Option<Sel>>| {
        let Some(Ok(Some((sel, list)))) = talk.get() else { return seen.flatten() };
        if seen.flatten().as_ref() != Some(&sel) {
            let newest = list.last().map(card_key);
            let fresh = fresh.get_untracked();
            expanded.set(
                list.iter()
                    .filter(|m| {
                        Some(card_key(m)) == newest
                            || (m.account == sel.account && m.folder == sel.folder && (m.id == sel.id || fresh.contains(&m.id)))
                    })
                    .map(card_key)
                    .collect(),
            );
        }
        Some(sel)
    });

    // Messages from the backend come in English; known ones show in the interface's language.
    let show = move |text: String, action: Option<ToastAction>| {
        let text = i18n::said(&text);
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
    let tell = Callback::new(move |(text, action): (String, Option<ToastAction>)| show(text, action));
    let reader = Reader { place, dark, original_colors, settings, allowed, has_html, tell };

    // Flags on messages of one folder of one account: the message's own, so the unified Inbox works.
    let change = move |(account, folder): (String, String), ids: Vec<String>, add: &'static str, remove: &'static str| {
        spawn_local(async move {
            for id in ids {
                if let Err(e) = api::set_flags(account.clone(), folder.clone(), id, add, remove).await {
                    show(e, None);
                    break;
                }
            }
            refresh();
        });
    };
    let ids_where = move |row: &Row, test: fn(&Summary) -> bool| {
        // A search result from another folder is one message, not in `all`.
        if place.with_untracked(|p| p.folder != row.lead.folder) {
            return if test(&row.lead) { row.ids.clone() } else { Vec::new() };
        }
        all.with_untracked(|l| {
            l.iter()
                .filter(|m| test(m) && m.account == row.lead.account && m.folder == row.lead.folder && row.ids.contains(&m.id))
                .map(|m| m.id.clone())
                .collect::<Vec<_>>()
        })
    };
    let dark_mail = move || settings.with_untracked(|s| s.as_ref().is_none_or(|s| s.look.dark_mail));
    // Opening marks a row read, now, after a few seconds or never, per Settings.
    let open = move |row: &Row| {
        let sel = Sel::of(&row.lead);
        if selected.get_untracked().as_ref() != Some(&sel) {
            original_colors.set(!dark_mail());
            has_html.set(false);
            fresh.set(ids_where(row, |m| m.unread));
        }
        selected.set(Some(sel.clone()));
        phone.open(Pane::Message);
        if !row.unread {
            return;
        }
        let ids = ids_where(row, |m| m.unread);
        let folder = (row.lead.account.clone(), row.lead.folder.clone());
        match settings.with_untracked(|s| s.as_ref().map_or(MarkRead::Open, |s| s.reading.mark_read)) {
            MarkRead::Open => change(folder, ids, "S", ""),
            MarkRead::Delay => {
                set_timeout(
                    move || {
                        if selected.get_untracked().as_ref() == Some(&sel) {
                            change(folder, ids, "S", "");
                        }
                    },
                    READ_DELAY,
                );
            }
            MarkRead::Never => {}
        }
    };
    let toggle_unread = move || {
        let Some(row) = current.get_untracked() else { return };
        let folder = (row.lead.account.clone(), row.lead.folder.clone());
        if row.unread { change(folder, ids_where(&row, |m| m.unread), "S", "") } else { change(folder, vec![row.lead.id], "", "S") }
    };
    let toggle_flag = move || {
        let Some(row) = current.get_untracked() else { return };
        let folder = (row.lead.account.clone(), row.lead.folder.clone());
        if row.flagged { change(folder, ids_where(&row, |m| m.flagged), "", "F") } else { change(folder, vec![row.lead.id], "F", "") }
    };
    // Keeps row `i` in view when the keyboard moves to it.
    let reveal = move |i: usize| {
        let Some(el) = list_box.get_untracked() else { return };
        let (top, height, at) = (i as i32 * ROW, el.client_height(), el.scroll_top());
        if top < at {
            el.set_scroll_top(top);
        } else if top + ROW > at + height {
            el.set_scroll_top(top + ROW - height);
        }
    };
    let step = move |by: isize| {
        let list = rows.get_untracked();
        if list.is_empty() {
            return;
        }
        let at = selected.get_untracked().and_then(|sel| list.iter().position(|r| r.has(&sel)));
        let next = at.map_or(0, |i| (i as isize + by).clamp(0, list.len() as isize - 1) as usize);
        open(&list[next]);
        reveal(next);
    };

    // Moves the open row, opens the one after it, and offers Undo.
    let move_current = move |to: String| {
        let Some(row) = current.get_untracked() else { return };
        let from = Place { account: row.lead.account.clone(), folder: row.lead.folder.clone() };
        if to == from.folder {
            return;
        }
        let list = rows.get_untracked();
        let neighbour = list
            .iter()
            .position(|r| Sel::of(&r.lead) == Sel::of(&row.lead))
            .and_then(|i| list.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| list.get(j))))
            .cloned();
        spawn_local(async move {
            match api::move_messages(from.account.clone(), from.folder.clone(), row.ids, to.clone()).await {
                // The keys they have in `to` now (a clash there gets a fresh one), for Undo.
                Ok(landed) => {
                    let moved = Moved { ids: landed, from: from.clone(), to: to.clone() };
                    match &neighbour {
                        Some(n) => open(n),
                        None => {
                            selected.set(None);
                            phone.back(Pane::Message);
                        }
                    }
                    let text = moved_text(&to, moved.ids.len());
                    last_move.set(Some(moved.clone()));
                    show(text, Some(ToastAction::Undo(moved)));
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
            match api::move_messages(m.from.account.clone(), m.to.clone(), m.ids.clone(), m.from.folder.clone()).await {
                Ok(back) => {
                    if place.get_untracked() == m.from {
                        selected.set(back.first().map(|id| Sel { account: m.from.account.clone(), folder: m.from.folder.clone(), id: id.clone() }));
                    }
                    show(t("Moved back").into(), None);
                    refresh();
                }
                Err(e) => show(e, None),
            }
        });
    };
    // The open message's folder (a search in all folders can reach others), else the one shown.
    let in_folder = move |name: &str| current.with_untracked(|c| c.as_ref().map(|r| r.lead.folder == name)).unwrap_or_else(|| place.with_untracked(|p| p.folder == name));
    let archive = move || move_current(if in_folder("Archive") { "Inbox" } else { "Archive" }.into());
    let trash = move || {
        if in_folder("Trash") {
            show(t("It’s already in Trash. Empty Trash deletes it for good.").into(), None);
        } else {
            move_current("Trash".into());
        }
    };
    let junk = move || move_current(if in_folder("Junk") { "Inbox" } else { "Junk" }.into());

    let start = move |draft: Result<Draft, String>| match draft {
        Ok(d) => {
            phone.start_compose();
            compose.set(Some(d));
        }
        Err(e) => show(e, None),
    };
    // In Drafts the open draft carries on; anywhere else a new message starts.
    let write = move || {
        if compose.with_untracked(Option::is_some) {
            return;
        }
        let p = place.get_untracked();
        match current.get_untracked().filter(|r| r.lead.folder == "Drafts") {
            Some(row) => spawn_local(async move { start(api::resume_draft(row.lead.account, row.lead.id).await) }),
            None => spawn_local(async move { start(api::new_draft(p.account).await) }),
        }
    };
    // Answers the conversation's newest message, wherever it is (Sent too).
    let answer = move |mode: &'static str| {
        let Some(row) = current.get_untracked() else { return };
        if compose.with_untracked(Option::is_some) || in_folder("Drafts") {
            return;
        }
        // Only the conversation loaded for this very row: a reply right after
        // switching rows must not pick up the previous conversation's newest message.
        let newest = match talk.get_untracked() {
            Some(Ok(Some((sel, list)))) if conversations() && row.has(&sel) => list.last().cloned(),
            _ => None,
        };
        let (folder, id) = newest.map_or((row.lead.folder.clone(), row.lead.id.clone()), |m| (m.folder, m.id));
        let account = row.lead.account.clone();
        spawn_local(async move { start(api::answer(account, folder, id, mode).await) });
    };
    let compose_closed = Callback::new(move |said: Option<String>| {
        compose.set(None);
        phone.finish_compose();
        if let Some(text) = said {
            show(text, None);
        }
        refresh();
    });
    api::on_files_dropped(move |paths| {
        if compose.with_untracked(Option::is_some) {
            dropped.set(paths);
            return;
        }
        let p = place.get_untracked();
        spawn_local(async move {
            match api::new_draft(p.account).await {
                Ok(mut d) => {
                    d.attachments = paths;
                    phone.start_compose();
                    compose.set(Some(d));
                }
                Err(e) => show(e, None),
            }
        });
    });

    let pick = move |account: String, name: String| {
        phone.back(Pane::Folders);
        // A question about the folder shown can't outlive it.
        confirm_empty.set(None);
        picker.set(false);
        if place.with_untracked(|p| p.account == account && p.folder == name) {
            return;
        }
        selected.set(None);
        query.set(String::new());
        place.set(Place { account, folder: name });
        load();
        if let Some(el) = list_box.get_untracked() {
            el.set_scroll_top(0);
        }
    };
    // Each account opens on the folder it was left in, Inbox the first time.
    let left_in = StoredValue::new(HashMap::<String, String>::new());
    let switch_to = move |account: String| {
        let here = place.get_untracked();
        if here.account == account {
            return;
        }
        left_in.update_value(|m| {
            m.insert(here.account.clone(), here.folder.clone());
        });
        let remembered = left_in.with_value(|m| m.get(&account).cloned());
        let exists = |name: &str| {
            mailboxes.get_untracked().and_then(Result::ok).is_some_and(|list| {
                list.iter().any(|b| b.account == account && b.folders.iter().any(|f| f.name == name))
            })
        };
        let folder = remembered.filter(|f| exists(f)).unwrap_or_else(|| "Inbox".into());
        pick(account, folder);
    };
    // The accounts in the rail, in order, and the one shown now.
    let rail_accounts = Memo::new(move |_| {
        mailboxes.with(|m| m.as_ref().and_then(|r| r.as_ref().ok()).map(|l| l.iter().map(|b| b.account.clone()).collect::<Vec<_>>()).unwrap_or_default())
    });
    let shown_accounts = move || rail_accounts.get_untracked();
    let this_account = Memo::new(move |_| place.with(|p| p.account.clone()));
    let several = Memo::new(move |_| rail_accounts.with(|l| l.len() > 1));
    // The next account in the rail, round to the first after the last.
    let step_account = move |by: i32| {
        let mut list = shown_accounts();
        if list.len() < 2 {
            return;
        }
        list.insert(0, ALL.to_string());
        let at = place.with_untracked(|p| list.iter().position(|a| *a == p.account)).unwrap_or(0) as i32;
        let n = list.len() as i32;
        switch_to(list[((at + by) % n + n) as usize % list.len()].clone());
    };
    let run = move |action: Action| match action {
        Action::Next => step(1),
        Action::Previous => step(-1),
        Action::Search => {
            if let Some(input) = search_box.get() {
                let _ = input.focus();
            }
        }
        Action::Compose => write(),
        Action::Reply => answer("reply"),
        Action::ReplyAll => answer("all"),
        Action::Forward => answer("forward"),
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
                settings_add.set(false);
                settings_open.set(true);
            }
        }
        Action::Tour => tour.set(Some(0)),
        Action::NextAccount => step_account(1),
    };

    let keys_listener = window_event_listener(ev::keydown, move |ev| {
        // Ctrl+1 … Ctrl+9: straight to that account, even from the search box.
        if ev.ctrl_key()
            && !ev.alt_key()
            && !ev.meta_key()
            && !settings_open.get_untracked()
            && compose.with_untracked(Option::is_none)
            && !picker.get_untracked()
            && confirm_empty.with_untracked(Option::is_none)
            && let Some(n) = ev.key().parse::<usize>().ok().filter(|n| (0..=9).contains(n))
        {
            let account = if n == 0 { several.get_untracked().then(|| ALL.to_string()) } else { shown_accounts().get(n - 1).cloned() };
            if let Some(account) = account {
                ev.prevent_default();
                switch_to(account);
            }
            return;
        }
        if ev.ctrl_key() || ev.alt_key() || ev.meta_key() || settings_open.get_untracked() || compose.with_untracked(Option::is_some) {
            return;
        }
        if ev.key() == "Escape" && mobile::narrow() && phone.is(Pane::Folders) {
            ev.prevent_default();
            phone.back(Pane::Folders);
            return;
        }
        if picker.get_untracked() || confirm_empty.with_untracked(Option::is_some) {
            if ev.key() == "Escape" {
                ev.prevent_default();
                picker.set(false);
                confirm_empty.set(None);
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
        let typing = ev
            .target()
            .and_then(|t| t.dyn_into::<HtmlElement>().ok())
            .is_some_and(|el| matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"));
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
    let measure = move || {
        if let Some(el) = list_box.get_untracked() {
            list_height.set(el.client_height());
        }
    };
    Effect::new(move |_| {
        if !phone.is(Pane::Message) && list_box.get().is_some() {
            request_animation_frame(measure);
        }
    });
    Effect::new(move |previous: Option<bool>| {
        let open = phone.is(Pane::Folders);
        if previous.is_some_and(|was| was != open) && mobile::narrow() {
            request_animation_frame(move || {
                if let Some(button) = if open { close_folders.get_untracked() } else { folder_menu.get_untracked() } {
                    let _ = button.focus();
                }
            });
        }
        open
    });
    let resize_listener = window_event_listener(ev::resize, move |_| {
        viewport.update(|v| *v += 1);
        measure();
        if let Ok(frames) = document().query_selector_all(".gm-reader__frame") {
            for i in 0..frames.length() {
                if let Some(frame) = frames.item(i) {
                    fit(&frame.unchecked_into());
                }
            }
        }
    });
    on_cleanup(move || {
        keys_listener.remove();
        resize_listener.remove();
    });
    set_interval(refresh, REFRESH);

    let subtitle = move || {
        if !query.with(|q| q.trim().is_empty()) {
            return count(rows.with(Vec::len), "result");
        }
        let (total, unread) = all.with(|l| (l.len(), l.iter().filter(|m| m.unread).count()));
        match unread {
            0 => count(total, "message"),
            n => tf("{} unread of {}", &[&n, &total]),
        }
    };
    let foot = move || match status.get() {
        Some(MailStatus::Checking) => t("Checking for mail…").into(),
        Some(MailStatus::Done { at, .. }) => tf("Updated {}", &[&at]),
        Some(MailStatus::Error { message }) => i18n::said(&message),
        None => updated.get().map(|at| tf("Updated {}", &[&at])).unwrap_or_default(),
    };
    let emptiable = move || place.with(|p| p.account != ALL && (p.folder == "Trash" || p.folder == "Junk")) && !all.with(Vec::is_empty);
    // The visible slice of the list, with each row's place in the whole list.
    let window = Memo::new(move |_| {
        let (top, height, n) = (scroll.get(), list_height.get(), rows.with(Vec::len) as i32);
        let first = (top / ROW - OVERSCAN).clamp(0, n);
        let last = ((top + height) / ROW + 1 + OVERSCAN).clamp(first, n);
        rows.with(|r| (first..last).map(|i| (i as usize, r[i as usize].clone())).collect::<Vec<_>>())
    });

    // The floating toolbar under the open message, with Reply beside it.
    let toolbar = move || {
        let here = move |name: &str| current.with(|c| c.as_ref().map(|r| r.lead.folder == name)).unwrap_or_else(|| place.with(|p| p.folder == name));
        let unread = move || current.with(|c| c.as_ref().is_some_and(|r| r.unread));
        let flagged = move || current.with(|c| c.as_ref().is_some_and(|r| r.flagged));
        view! {
            <div class="gm-dock">
                <div class="gm-actions" role="toolbar" aria-label=t("Message actions")>
                    {move || (!here("Drafts")).then(|| view! {
                        <button aria-label=t("Reply to all") data-tip=move || tf("Reply to all ({})", &[&key(Action::ReplyAll)]) on:click=move |_| answer("all")>
                            {icon("reply_all")}
                        </button>
                        <button aria-label=t("Forward") data-tip=move || tf("Forward ({})", &[&key(Action::Forward)]) on:click=move |_| answer("forward")>
                            {icon("forward")}
                        </button>
                        <span class="gm-actions__sep"></span>
                    })}
                    <button
                        aria-label=move || if unread() { t("Mark as read") } else { t("Mark as unread") }
                        data-tip=move || format!("{} ({})", if unread() { t("Mark as read") } else { t("Mark as unread") }, key(Action::Unread))
                        on:click=move |_| toggle_unread()
                    >
                        {move || icon(if unread() { "mark_email_read" } else { "mark_email_unread" })}
                    </button>
                    <button
                        aria-label=t("Flag")
                        aria-pressed=move || flagged().to_string()
                        data-tip=move || format!("{} ({})", if flagged() { t("Remove flag") } else { t("Flag") }, key(Action::Flag))
                        on:click=move |_| toggle_flag()
                    >
                        <span class="gm-ico" inner_html=move || if flagged() { icons::filled("flag") } else { icons::svg("flag") }></span>
                    </button>
                    <span class="gm-actions__sep"></span>
                    <button
                        aria-label=move || if here("Archive") { t("Move to Inbox") } else { t("Archive") }
                        data-tip=move || format!("{} ({})", if here("Archive") { t("Move to Inbox") } else { t("Archive") }, key(Action::Archive))
                        on:click=move |_| archive()
                    >
                        {move || icon(if here("Archive") { "inbox" } else { "archive" })}
                    </button>
                    <button aria-label=t("Move to Trash") data-tip=move || format!("{} ({})", t("Move to Trash"), key(Action::Delete)) on:click=move |_| trash()>
                        {icon("delete")}
                    </button>
                    <button aria-label=t("Move to a folder") data-tip=move || format!("{} ({})", t("Move to a folder"), key(Action::Move)) on:click=move |_| picker.set(true)>
                        {icon("drive_file_move")}
                    </button>
                    <button
                        aria-label=move || if here("Junk") { t("Not junk") } else { t("Junk") }
                        data-tip=move || format!("{} ({})", if here("Junk") { t("Not junk") } else { t("Junk") }, key(Action::Junk))
                        on:click=move |_| junk()
                    >
                        {move || icon(if here("Junk") { "inbox" } else { "report" })}
                    </button>
                    {move || (has_html.get() && dark.get()).then(|| view! {
                        <span class="gm-actions__sep"></span>
                        <button
                            aria-label=move || if original_colors.get() { t("Match the dark look") } else { t("Show original colours") }
                            data-tip=move || if original_colors.get() { t("Match the dark look") } else { t("Show original colours") }
                            on:click=move |_| original_colors.update(|o| *o = !*o)
                        >
                            {move || icon(if original_colors.get() { "dark_mode" } else { "light_mode" })}
                        </button>
                    })}
                </div>
                {move || if here("Drafts") {
                    view! {
                        <button class="gm-fab" aria-label=t("Carry on writing") data-tip=move || tf("Carry on writing ({})", &[&key(Action::Compose)]) on:click=move |_| write()>
                            {icon("edit")}
                        </button>
                    }
                    .into_any()
                } else {
                    view! {
                        <button class="gm-fab" aria-label=t("Reply") data-tip=move || tf("Reply ({})", &[&key(Action::Reply)]) on:click=move |_| answer("reply")>
                            {icon("reply")}
                        </button>
                    }
                    .into_any()
                }}
            </div>
        }
    };
    let reading = Memo::new(move |_| current.with(Option::is_some));

    // The open row as cards: the whole conversation once it's loaded, else the one message.
    let cards = move || {
        let Some(row) = current.get() else { return Vec::new() };
        match talk.get() {
            Some(Ok(Some((sel, list)))) if row.has(&sel) && conversations() && list.len() > 1 => list,
            Some(Ok(Some((sel, list)))) if row.has(&sel) => list.into_iter().filter(|m| Sel::of(m) == sel).collect(),
            _ => vec![row.lead],
        }
    };
    let single = Signal::derive(move || cards().len() <= 1);

    // Empties exactly the folder the dialog asked about, whatever is shown now.
    let empty_now = move || {
        let Some((p, _)) = confirm_empty.get_untracked() else { return };
        confirm_empty.set(None);
        if p.account == ALL {
            return;
        }
        spawn_local(async move {
            match api::empty_folder(p.account, p.folder.clone()).await {
                Ok(n) => {
                    selected.set(None);
                    show(tf("Deleted {} from {} for good", &[&count(n, "message"), &i18n::folder(&p.folder)]), None);
                    refresh();
                }
                Err(e) => show(e, None),
            }
        });
    };
    let drawer_modal = move || {
        viewport.track();
        phone.is(Pane::Folders) && mobile::narrow()
    };

    view! {
        <div class="gm-window"
            class:is-phone-reading=move || phone.is(Pane::Message)
            class:is-phone-drawer=move || phone.is(Pane::Folders)
            class:is-phone-composing=move || compose.with(Option::is_some)
        >
            <div class="gm-phone-only gm-phone-scrim" aria-hidden="true" on:click=move |_| phone.back(Pane::Folders)></div>
            <nav class="gm-sidebar" id="gm-folders" aria-label=t("Folders")
                role=move || drawer_modal().then_some("dialog")
                aria-modal=move || drawer_modal().then_some("true")
            >
                <button class="gm-icon-btn gm-phone-only gm-phone-drawer-close" node_ref=close_folders
                    aria-label=t("Close folders") on:click=move |_| phone.back(Pane::Folders)>{icon("close")}</button>
                {move || (!accounts.with(Vec::is_empty)).then(|| view! {
                    <button class="gm-fab gm-fab--extended gm-compose-button" aria-label=t("New message") data-tip=move || tf("New message ({})", &[&key(Action::Compose)]) on:click=move |_| write()>
                        {icon("edit")}
                        <span class="gm-fab__label">{t("New message")}</span>
                    </button>
                })}
                {move || several.get().then(|| {
                    let list = mailboxes.get().and_then(Result::ok).unwrap_or_default();
                    account_switcher(list, this_account, switch_to, move || {
                        if settings.with_untracked(Option::is_some) {
                            settings_add.set(true);
                            settings_open.set(true);
                        }
                    }, keymap)
                })}
                <div class="gm-sidebar__folders">
                {move || match mailboxes.get() {
                    None => ().into_any(),
                    Some(Err(e)) => view! { <p class="gm-sidebar__foot">{e}</p> }.into_any(),
                    Some(Ok(list)) => {
                        let here = this_account.get();
                        let shown = if here == ALL { Some(every_account(list)) } else { list.into_iter().find(|b| b.account == here) };
                        view! {
                            {shown.map(|b| {
                                let account = b.account.clone();
                                view! {
                                    {b.error.map(|e| view! { <p class="gm-sidebar__foot">{i18n::said(&e)}</p> })}
                                    {b.folders
                                        .into_iter()
                                        .map(|f| {
                                            let (account, name) = (account.clone(), f.name.clone());
                                            let hue = folder_hue(&f.name);
                                            let label = if f.unread > 0 { tf("{}, {} unread", &[&f.name, &f.unread]) } else { f.name.clone() };
                                            let here = Memo::new({
                                                let (account, name) = (account.clone(), name.clone());
                                                move |_| place.with(|p| p.account == account && p.folder == name)
                                            });
                                            view! {
                                                <button
                                                    class="gm-folder"
                                                    data-hue=hue
                                                    aria-label=label
                                                    aria-current=move || here.get().then_some("page")
                                                    on:click=move |_| pick(account.clone(), name.clone())
                                                >
                                                    <span class="gm-folder__icon">{nav_icon(folder_icon(&f.name))}</span>
                                                    <span class="gm-folder__name">{i18n::folder(&f.name)}</span>
                                                    {(f.unread > 0).then(|| view! { <span class="gm-folder__count">{f.unread}</span> })}
                                                </button>
                                            }
                                        })
                                        .collect_view()}
                                }
                            })}
                        }
                        .into_any()
                    }
                }}
                </div>
                <div class="gm-sidebar__tools">
                    <button
                        class="gm-sidebar__foot"
                        role="status"
                        data-tip=move || tf("Check for mail now ({})", &[&key(Action::CheckMail)])
                        on:click=move |_| spawn_local(api::check_mail())
                    >
                        {move || if matches!(status.get(), Some(MailStatus::Checking)) {
                            view! { <span class="gm-loader" aria-hidden="true"></span> }.into_any()
                        } else {
                            icon("refresh").into_any()
                        }}
                        <span>{foot}</span>
                    </button>
                    <button
                        class="gm-icon-btn"
                        aria-label=t("Settings")
                        data-tip=move || tf("Settings ({})", &[&key(Action::Settings)])
                        on:click=move |_| run(Action::Settings)
                    >
                        {icon("settings")}
                    </button>
                </div>
            </nav>

            <main class="gm-content" inert=move || drawer_modal().then_some("")>
                <section class="gm-list-pane" aria-label=t("Messages")>
                    <header class="gm-list-head">
                        {move || several.get().then(|| view! {
                            <p class="gm-list-account" data-tone=move || tone(&this_account.get())>{move || account_name(&this_account.get())}</p>
                        })}
                        {move || place.with(|p| p.folder == "Inbox").then(|| view! { <p class="gm-greeting">{greeting()}</p> })}
                        <div class="gm-list-head__row">
                            <button class="gm-icon-btn gm-phone-only" node_ref=folder_menu
                                aria-label=t("Open folders") aria-controls="gm-folders" aria-expanded=move || phone.is(Pane::Folders).to_string()
                                on:click=move |_| phone.open(Pane::Folders)>{icon("menu")}</button>
                            <h1 class="gm-list-title">{move || place.with(|p| i18n::folder(&p.folder))}</h1>
                            {move || emptiable().then(|| view! {
                                <button class="gm-btn gm-btn--tonal gm-btn--small" on:click=move |_| confirm_empty.set(Some((place.get_untracked(), all.with_untracked(Vec::len))))>
                                    {move || tf("Empty {}", &[&place.with(|p| i18n::folder(&p.folder))])}
                                </button>
                            })}
                        </div>
                        <p class="gm-list-sub">{subtitle}</p>
                        {move || matches!(status.get(), Some(MailStatus::Checking)).then(|| view! { <div class="gm-wave" role="progressbar" aria-label=t("Checking for mail")></div> })}
                        <label class="gm-search">
                            {icon("search")}
                            <input
                                node_ref=search_box
                                type="search"
                                placeholder=t("Search")
                                aria-label=t("Search this folder; from:, has:attachment, after: and before: narrow it down, in:all looks in every folder")
                                title="from:anna  to:  subject:  has:attachment  is:unread  is:flagged  after:2026-10  before:2026-10-15  in:all  in:sent"
                                prop:value=move || query.get()
                                on:input=move |ev| query.set(event_target_value(&ev))
                            />
                            <kbd>{move || key(Action::Search)}</kbd>
                        </label>
                        <div class="gm-chips" role="group" aria-label=t("Show only")>
                            {[(search::FLAGS[0], t("Unread"), "mark_email_unread", 0), (search::FLAGS[1], t("Flagged"), "flag", 1), (search::FLAGS[2], t("Attachments"), "attach_file", 6), ("in:all", t("All folders"), "folder", 3)]
                                .into_iter()
                                .map(|(flag, label, glyph, hue)| {
                                    let on = move || query.with(|q| q.split_whitespace().any(|t| t.eq_ignore_ascii_case(flag)));
                                    view! {
                                        <button
                                            class="gm-chip"
                                            data-hue=hue
                                            aria-pressed=move || on().to_string()
                                            on:click=move |_| {
                                                let was = on();
                                                query.update(|q| {
                                                    let mut words: Vec<&str> = q.split_whitespace().filter(|t| !t.eq_ignore_ascii_case(flag)).collect();
                                                    if !was {
                                                        words.push(flag);
                                                    }
                                                    *q = words.join(" ");
                                                });
                                            }
                                        >
                                            {icon(glyph)}
                                            {label}
                                        </button>
                                    }
                                })
                                .collect_view()}
                        </div>
                    </header>
                    <div
                        class="gm-list"
                        node_ref=list_box
                        role="listbox"
                        tabindex="0"
                        aria-label=move || tf("Messages in {}", &[&place.with(|p| p.folder.clone())])
                        aria-activedescendant=move || selected.get().map(|s| s.dom_id())
                        on:scroll=move |_| {
                        if let Some(el) = list_box.get_untracked() {
                            scroll.set(el.scroll_top());
                        }
                    }>
                        {move || match messages.get() {
                            None => view! { <p class="gm-empty"><span class="gm-loader gm-loader--large" aria-hidden="true"></span>{t("Loading…")}</p> }.into_any(),
                            Some((_, Err(e))) => view! { <p class="gm-empty">{i18n::said(&e)}</p> }.into_any(),
                            Some(_) if rows.with(Vec::is_empty) => {
                                let text = if query.with(|q| q.trim().is_empty()) {
                                    t("This folder is empty").to_string()
                                } else {
                                    tf("Nothing matches “{}”", &[&query.get_untracked().trim()])
                                };
                                view! { <p class="gm-empty">{text}</p> }.into_any()
                            }
                            Some(_) => view! {
                                <div class="gm-list__space" style:height=move || format!("{}px", rows.with(Vec::len) as i32 * ROW)>
                                    <For
                                        each=move || window.get()
                                        key=|(i, r)| (*i, r.lead.id.clone(), r.unread, r.flagged, r.ids.len())
                                        children=move |(i, r)| row(i, r, selected, open, place.get_untracked())
                                    />
                                </div>
                            }
                            .into_any(),
                        }}
                    </div>
                    {move || (!accounts.with(Vec::is_empty)).then(|| view! {
                        <button class="gm-fab gm-phone-only gm-phone-compose" aria-label=t("New message") on:click=move |_| write()>{icon("edit")}</button>
                    })}
                </section>

                <div class="gm-pane">
                    <div class="gm-phone-only gm-phone-reader-bar">
                        <button class="gm-icon-btn" aria-label=t("Back to messages") on:click=move |_| phone.back(Pane::Message)>{icon("arrow_back")}</button>
                    </div>
                    <article class="gm-reader" aria-label=t("Message")>
                        {move || {
                            if selected.get().is_none() {
                                return empty_reader(keymap).into_any();
                            }
                            let Some(row) = current.get() else { return ().into_any() };
                            let subject = row.lead.subject.clone();
                            let no_subject = subject.is_none();
                            let sender = row.lead.from.clone();
                            view! {
                                <header class="gm-reader__head" data-tone=tone(&sender)>
                                    <h2 class="gm-reader__subject" class=("is-empty", no_subject)>
                                        {subject.unwrap_or_else(|| t("No subject").into())}
                                    </h2>
                                    {move || (!single.get()).then(|| view! {
                                        <p class="gm-reader__count">{move || count(cards().len(), "message")}</p>
                                    })}
                                </header>
                                <For
                                    each=cards
                                    key=card_key
                                    children=move |m| card(reader, m, single, expanded)
                                />
                            }
                            .into_any()
                        }}
                    </article>
                    {move || reading.get().then(toolbar)}
                    {move || compose.get().map(|d| view! {
                        <Compose start=d accounts=accounts.get_untracked() dropped back=phone.compose_back on_close=compose_closed />
                    })}
                </div>
            </main>
        </div>

        {move || picker.get().then(|| {
            let p = place.get_untracked();
            let account = current.get_untracked().map_or(p.account.clone(), |r| r.lead.account);
            let names = mailboxes
                .get()
                .and_then(Result::ok)
                .and_then(|list| list.into_iter().find(|b| b.account == account))
                .map(|b| b.folders.into_iter().map(|f| f.name).collect())
                .unwrap_or_default();
            let from = current.get_untracked().map_or(p.folder, |r| r.lead.folder);
            folder_picker(names, from, picker, move_current)
        })}
        {move || confirm_empty.get().map(|(asked, n)| {
            let f = asked.folder.clone();
            let whose = several.get_untracked().then(|| asked.account.clone());
            // Focus starts on the safe choice.
            let cancel = NodeRef::<html::Button>::new();
            Effect::new(move |_| {
                if let Some(b) = cancel.get() {
                    let _ = b.focus();
                }
            });
            view! {
                <div class="gm-sheet-backdrop" on:click=move |_| confirm_empty.set(None)></div>
                <section class="gm-confirm gm-card" role="alertdialog" aria-modal="true" aria-label=tf("Empty {}", &[&i18n::folder(&f)])>
                    <h2>{tf("Empty {}?", &[&i18n::folder(&f)])}</h2>
                    {whose.map(|a| view! { <p class="gm-list-account" data-tone=tone(&a)>{a.clone()}</p> })}
                    <p>{tf("{} will be deleted for good. This can’t be undone.", &[&count(n, "message")])}</p>
                    <div class="gm-card__actions">
                        <button class="gm-btn" node_ref=cancel on:click=move |_| confirm_empty.set(None)>{t("Cancel")}</button>
                        <button class="gm-btn gm-btn--danger" on:click=move |_| empty_now()>{t("Delete for good")}</button>
                    </div>
                </section>
            }
        })}
        {move || settings_open.get().then(|| view! { <SettingsSheet saved=settings open=settings_open theme tour start_add=settings_add.get_untracked() /> })}
        {move || toast.get().map(|t| view! {
            <div class="gm-toast" role="status">
                <span>{t.text}</span>
                {t.action.map(|a| match a {
                    ToastAction::Undo(_) => view! {
                        <button on:click=move |_| undo()>{move || tf("Undo ({})", &[&key(Action::Undo)])}</button>
                    }
                    .into_any(),
                    ToastAction::Reveal(path) => view! {
                        <button on:click=move |_| {
                            let path = path.clone();
                            spawn_local(async move {
                                let _ = api::reveal(path).await;
                            });
                        }>{i18n::t("Show")}</button>
                    }
                    .into_any(),
                })}
            </div>
        })}
        {move || tour.get().map(|at| tour::view(at, tour, viewport))}
    }
}

impl Row {
    /// Whether the open message is one of this row's.
    fn has(&self, s: &Sel) -> bool {
        self.lead.account == s.account && self.lead.folder == s.folder && self.ids.contains(&s.id)
    }
}

fn single(m: Summary) -> Row {
    Row { ids: vec![m.id.clone()], unread: m.unread, flagged: m.flagged, lead: m }
}

/// One row per conversation, in the order of each one's newest message.
fn group(list: &[Summary]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for m in list {
        match at.get(m.thread.as_str()) {
            Some(&i) => {
                let row = &mut rows[i];
                row.ids.push(m.id.clone());
                row.unread |= m.unread;
                row.flagged |= m.flagged;
            }
            None => {
                at.insert(&m.thread, rows.len());
                rows.push(single(m.clone()));
            }
        }
    }
    rows
}

fn card_key(m: &Summary) -> String {
    format!("{}/{}/{}", m.account, m.folder, m.id)
}

/// One message of the open conversation: its sender line, and when open its
/// people, attachments and body.
fn card(r: Reader, m: Summary, single: Signal<bool>, expanded: RwSignal<HashSet<String>>) -> impl IntoView {
    let key = card_key(&m);
    let is_open = Memo::new({
        let key = key.clone();
        move |_| single.get() || expanded.with(|e| e.contains(&key))
    });
    let toggle = move |_| {
        if !single.get_untracked() {
            let key = key.clone();
            expanded.update(|e| {
                if !e.remove(&key) {
                    e.insert(key);
                }
            });
        }
    };
    let account = m.account.clone();
    let full = LocalResource::new({
        let (account, folder, id) = (account.clone(), m.folder.clone(), m.id.clone());
        move || {
            let (account, folder, id, open) = (account.clone(), folder.clone(), id.clone(), is_open.get());
            async move { if open { Some(api::get_message(account, folder, id).await) } else { None } }
        }
    });
    let elsewhere = r.place.with_untracked(|p| p.folder != m.folder).then(|| m.folder.clone());
    let snippet = m.snippet.clone();
    let folder = m.folder.clone();
    view! {
        <section class="gm-msg" class=("is-open", move || is_open.get())>
            <button class="gm-msg__head" disabled=move || single.get() on:click=toggle>
                {avatar(&m.from)}
                <span class="gm-msg__from">{m.from}</span>
                {elsewhere.map(|f| view! { <span class="gm-msg__folder">{i18n::folder(&f)}</span> })}
                {move || (!is_open.get()).then(|| view! { <span class="gm-msg__snippet">{snippet.clone()}</span> })}
                <time class="gm-msg__date">{i18n::date(&m.date)}</time>
            </button>
            {move || match full.get() {
                Some(Some(Ok(f))) if is_open.get() => message(r, f, account.clone(), folder.clone()).into_any(),
                Some(Some(Err(e))) => view! { <p class="gm-reader__none">{e}</p> }.into_any(),
                _ => ().into_any(),
            }}
        </section>
    }
}

/// An open message: who it's between, its attachments, the pictures bar and the body.
fn message(r: Reader, m: Full, account: String, folder: String) -> impl IntoView {
    let id = m.id.clone();
    let sender_key = m.from_addr.to_lowercase();
    let policy = move || r.settings.with(|s| s.as_ref().map_or(PicturePolicy::Ask, |s| s.pictures.policy));
    let trusted = {
        let key = sender_key.clone();
        move || !key.is_empty() && r.settings.with(|s| s.as_ref().is_some_and(|s| s.pictures.trusted.contains(&key)))
    };
    let once = {
        let id = id.clone();
        move || r.allowed.with(|a| a.contains(&id))
    };
    let pictures = {
        let (trusted, once) = (trusted.clone(), once.clone());
        move || match policy() {
            PicturePolicy::Always => true,
            PicturePolicy::Never => false,
            PicturePolicy::Ask => trusted() || once(),
        }
    };
    let remote = m.remote_images;
    let address = (!m.from_name.is_empty() && !m.from_addr.is_empty()).then_some(m.from_addr.clone());
    // Encrypted to a key that isn't here (OpenPGP); one that is opened already.
    let encrypted = m.seal.locked;
    let seal = m.seal.clone();
    let tell = move |text: String| r.tell.run((text, None));
    let open_link = move |url: String| {
        spawn_local(async move {
            if let Err(e) = api::open_link(url).await {
                tell(e);
            }
        });
    };
    let where_ = (account, folder, id.clone());
    let open_attachment = {
        let (a, f, id) = where_.clone();
        move |index: usize| {
            let (a, f, id) = (a.clone(), f.clone(), id.clone());
            spawn_local(async move {
                if let Err(e) = api::open_attachment(a, f, id, index).await {
                    tell(e);
                }
            });
        }
    };
    let save_attachment = {
        let (a, f, id) = where_;
        move |index: usize| {
            let (a, f, id) = (a.clone(), f.clone(), id.clone());
            spawn_local(async move {
                match api::save_attachment(a, f, id, index).await {
                    Ok(Some(saved)) => match saved.download_path {
                        Some(path) => r.tell.run((tf("Saved {} to Downloads", &[&saved.name]), Some(ToastAction::Reveal(path)))),
                        None => tell(tf("Saved {} to Downloads", &[&saved.name])),
                    },
                    Ok(None) => {}
                    Err(e) => tell(e),
                }
            });
        }
    };

    let body = match (m.html, m.text) {
        (Some(html), _) => {
            r.has_html.set(true);
            let pictures = pictures.clone();
            view! {
                <iframe
                    class="gm-reader__frame"
                    class=("is-dark", move || r.dark.get() && !r.original_colors.get())
                    sandbox="allow-same-origin"
                    title=t("Message body")
                    srcdoc=move || {
                        let adapt = if r.dark.get() && !r.original_colors.get() { FRAME_DARK } else { "" };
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
        (None, Some(text)) if !text.trim().is_empty() => view! { <div class="gm-reader__text">{linkify(&text, open_link)}</div> }.into_any(),
        _ if encrypted => view! {
            <p class="gm-reader__none">{t("This message is encrypted to a key that isn’t on this device. Import your key in Settings, Encryption.")}</p>
        }
        .into_any(),
        _ => view! { <p class="gm-reader__none">{t("This message has no text")}</p> }.into_any(),
    };

    view! {
        <div class="gm-msg__meta">
            {address.map(|a| view! { <span>{a}</span> })}
            {(!m.to.is_empty()).then(|| view! { <span>{t("to ")}{m.to}</span> })}
            {(!m.cc.is_empty()).then(|| view! { <span>{t("cc ")}{m.cc}</span> })}
            {seal_chips(&seal)}
            <time class="gm-reader__date">{i18n::date(&m.date)}</time>
        </div>
        {(!m.attachments.is_empty()).then(|| view! {
            <ul class="gm-attachments" aria-label=t("Attachments")>
                {m.attachments
                    .into_iter()
                    .map(|a| {
                        let index = a.index;
                        let save_label = tf("Save {} to Downloads", &[&a.name]);
                        let (open_attachment, save_attachment) = (open_attachment.clone(), save_attachment.clone());
                        view! {
                            <li>
                                <button class="gm-attachment" data-tip=t("Open") on:click=move |_| open_attachment(index)>
                                    {icon("attach_file")}
                                    <span>{a.name}</span>
                                    <span class="gm-attachments__size">{size(a.size)}</span>
                                </button>
                                <button class="gm-attachment__save" aria-label=save_label data-tip=t("Save attachment") on:click=move |_| save_attachment(index)>
                                    {icon("download")}
                                </button>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        })}
        {move || (remote && policy() == PicturePolicy::Ask && !pictures()).then(|| {
            let key = sender_key.clone();
            let id = id.clone();
            view! {
                <div class="gm-pictures" role="status">
                    {icon("hide_image")}
                    <p>{t("Pictures from the internet are blocked, so the sender can’t tell when you open this.")}</p>
                    <button on:click=move |_| r.allowed.update(|a| a.push(id.clone()))>{t("Load pictures")}</button>
                    {(!key.is_empty()).then(|| {
                        let label = tf("Always for {}", &[&key]);
                        view! {
                            <button on:click=move |_| {
                                let address = key.clone();
                                spawn_local(async move {
                                    match api::trust_sender(address.clone()).await {
                                        Ok(()) => r.settings.update(|s| {
                                            if let Some(s) = s.as_mut() {
                                                s.pictures.trusted.push(address);
                                            }
                                        }),
                                        Err(e) => tell(e),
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
        <section class="gm-picker gm-card" role="dialog" aria-modal="true" aria-label=t("Move to a folder")>
            <h2>{t("Move to")}</h2>
            <label class="gm-field">
                <span>{t("Folder")}</span>
                <input
                    node_ref=input
                    placeholder=t("Type to find or make a folder")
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
                        let label = if new { tf("New folder “{}”", &[&name]) } else { i18n::folder(&name) };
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

fn row(i: usize, r: Row, selected: RwSignal<Option<Sel>>, open: impl Fn(&Row) + Copy + 'static, shown: Place) -> impl IntoView {
    // Found by a search in all folders: say where it is.
    let elsewhere = (r.lead.folder != shown.folder).then(|| r.lead.folder.clone());
    // In the unified Inbox: whose it is.
    let whose = (shown.account == ALL).then(|| r.lead.account.split('@').next().unwrap_or_default().to_string());
    let whose_tone = tone(&r.lead.account);
    let dom_id = Sel::of(&r.lead).dom_id();
    let is_selected = {
        let r = r.clone();
        move || selected.with(|s| s.as_ref().is_some_and(|s| r.has(s))).to_string()
    };
    let m = r.lead.clone();
    let no_subject = m.subject.is_none();
    let n = r.ids.len();
    let label = count(n, "message");
    let (unread, flagged) = (r.unread, r.flagged);
    view! {
        <div
            class="gm-row"
            class=("is-unread", unread)
            role="option"
            aria-selected=is_selected
            id=dom_id
            style:top=format!("{}px", i as i32 * ROW)
            on:click=move |_| open(&r)
        >
            {avatar(&m.from)}
            <span class="gm-sr">{[unread.then_some(t("Unread")), flagged.then_some(t("Flagged")), m.attachment.then_some(t("With attachments")), elsewhere.as_deref().map(|_| t("In another folder"))].into_iter().flatten().collect::<Vec<_>>().join(", ")}</span>
            <span class="gm-row__from">
                <span class="gm-row__name">{m.from}</span>
                {(n > 1).then(|| view! { <span class="gm-row__count" title=label>{n}</span> })}
            </span>
            <span class="gm-row__date">
                {whose.map(|a| view! { <span class="gm-row__folder" data-tone=whose_tone>{a}</span> })}
                {elsewhere.map(|f| view! { <span class="gm-row__folder" data-hue=folder_hue(&f)>{f.clone()}</span> })}
                {m.attachment.then(|| view! { <span class="gm-row__mark" title=t("Has attachments")>{icon("attach_file")}</span> })}
                {flagged.then(|| view! { <span class="gm-row__flag" title=t("Flagged")><span class="gm-ico" inner_html=icons::filled("flag")></span></span> })}
                {i18n::date(&m.date)}
            </span>
            <span class="gm-row__subject" class=("is-empty", no_subject)>
                {m.subject.unwrap_or_else(|| t("No subject").into())}
            </span>
            <span class="gm-row__snippet">{if m.snippet == "\u{1}encrypted" { t("Encrypted message").to_string() } else { m.snippet }}</span>
        </div>
    }
}

/// "Encrypted" and the signature's verdict, next to who a message is from.
fn seal_chips(seal: &api::Seal) -> impl IntoView + use<> {
    let signature = match seal.signature.as_str() {
        "valid" => Some(("is-valid", t("Signature checked"), t("Signed with the key Origami knows for this sender"))),
        "invalid" => Some(("is-invalid", t("Signature doesn’t match"), t("The message changed after it was signed, or someone else signed it"))),
        "unknown" => Some(("", t("Signed"), t("Signed, but the sender’s key isn’t known here yet, or uses an outdated method"))),
        _ => None,
    };
    view! {
        {seal.encrypted.then(|| view! { <span class="gm-seal is-encrypted" data-tip=t("Only you and the people it was sent to can read this")>{t("Encrypted")}</span> })}
        {signature.map(|(class, label, tip)| view! { <span class=format!("gm-seal {class}") data-tip=tip>{label}</span> })}
    }
}

fn empty_reader(keymap: Memo<Vec<(Action, String)>>) -> impl IntoView {
    let key = move |a: Action| keymap.with(|m| keys::show(&keys::key_of(m, a)));
    view! {
        <div class="gm-reader__empty">
            <div class="gm-shapes" aria-hidden="true"><span></span><span></span><span></span><span></span><span></span></div>
            <p class="gm-reader__lead">{t("Pick a message to read it")}</p>
            <p>
                <kbd>{key(Action::Next)}</kbd>{t(" and ")}<kbd>{key(Action::Previous)}</kbd>{t(" move, ")}
                <kbd>{key(Action::Compose)}</kbd>{t(" writes, ")}<kbd>{key(Action::Reply)}</kbd>{t(" replies, ")}
                <kbd>{key(Action::Archive)}</kbd>{t(" archives, ")}<kbd>{key(Action::Settings)}</kbd>{t(" opens Settings.")}
            </p>
        </div>
    }
}

/// The toast after a move: "Archived", "Moved 3 messages to Trash"…
fn moved_text(to: &str, n: usize) -> String {
    match (to, n) {
        ("Archive", 1) => t("Archived").into(),
        ("Archive", n) => tf("Archived {}", &[&count(n, "message")]),
        (to, 1) => tf("Moved to {}", &[&i18n::folder(to)]),
        (to, n) => tf("Moved {} to {}", &[&count(n, "message"), &i18n::folder(to)]),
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

/// Puts the desktop theme's Material colours on the page, light or dark as
/// the theme (or the system) is unless a fixed look was chosen. Returns whether
/// the page is dark. Without the desktop's answer tokens.css's colours stay.
fn apply_look(d: Option<&Desktop>, theme: Theme, system_dark: bool) -> bool {
    let dark = match theme {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::Desktop => d.and_then(|d| d.mode.as_deref()).map_or(system_dark, |m| m != "light"),
    };
    let Some(root) = document().document_element().and_then(|e| e.dyn_into::<HtmlElement>().ok()) else {
        return dark;
    };
    let _ = root.set_attribute("data-theme", if dark { "dark" } else { "light" });
    if let Some(d) = d {
        let style = HtmlElement::style(&root);
        for (role, value) in if dark { &d.dark } else { &d.light } {
            let _ = style.set_property(&format!("--{}", role.replace('_', "-")), value);
        }
    }
    bars::sync(&root, dark);
    dark
}

/// Grows a mail frame to its content, so the whole reading pane scrolls as
/// one under the action bar.
fn fit(frame: &HtmlIFrameElement) {
    let Some(doc) = frame.content_document().and_then(|d| d.document_element()) else { return };
    let style = HtmlElement::style(frame);
    let _ = style.set_property("height", "1px");
    let _ = style.set_property("height", &format!("{}px", doc.scroll_height()));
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
    i18n::count(n, word)
}
