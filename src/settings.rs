//! The Settings sheet: accounts, look, reading, writing, pictures and
//! keyboard shortcuts. Changes are a draft until Save; the look previews live.

use std::collections::HashMap;

use leptos::{ev, prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;

use crate::account_setup::{AccountSetup, ConnectedAccount, SetupProblem, default_port, guess_host};
use crate::api::{self, Account, Language, MarkRead, PicturePolicy, Protocol, Security, Settings, SetupFailure, Theme};
use crate::i18n::{t, tf};
use crate::keys::{self, Action};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Account,
    Look,
    Reading,
    Writing,
    Pictures,
    Encryption,
    Keys,
}

const TABS: &[(Tab, &str)] = &[
    (Tab::Account, "Accounts"),
    (Tab::Look, "Look"),
    (Tab::Reading, "Reading"),
    (Tab::Writing, "Writing"),
    (Tab::Pictures, "Pictures"),
    (Tab::Encryption, "Encryption"),
    (Tab::Keys, "Keys"),
];

fn visible_tabs(advanced: bool) -> impl Iterator<Item = (Tab, &'static str)> {
    TABS.iter().copied().filter(move |(tab, _)| {
        advanced || matches!(tab, Tab::Account | Tab::Look | Tab::Writing | Tab::Encryption)
    })
}

#[component]
pub fn SettingsSheet(
    saved: RwSignal<Option<Settings>>,
    open: RwSignal<bool>,
    theme: RwSignal<Theme>,
    tour: RwSignal<Option<usize>>,
    start_add: bool,
) -> impl IntoView {
    let Some(start) = saved.get_untracked() else { return ().into_any() };
    let draft = RwSignal::new(start);
    let advanced = Memo::new(move |_| draft.with(|d| d.look.advanced));
    let adding = RwSignal::new(start_add);
    let checking = RwSignal::new(false);
    // Passwords typed, by account address.
    let passwords = RwSignal::new(HashMap::<String, String>::new());
    // The account the Accounts tab shows.
    let which = RwSignal::new(0usize);
    let tab = RwSignal::new(Tab::Account);
    let probe = RwSignal::new(None::<Result<String, String>>);
    let error = RwSignal::new(None::<String>);
    let saving = RwSignal::new(false);
    let capturing = RwSignal::new(None::<Action>);

    // The look previews as it's picked; Cancel puts the saved one back.
    Effect::new(move |_| theme.set(draft.with(|d| d.look.theme)));
    let cancel = move || {
        if saving.get_untracked() || checking.get_untracked() {
            return;
        }
        theme.set(saved.with_untracked(|s| s.as_ref().map(|s| s.look.theme).unwrap_or_default()));
        open.set(false);
    };
    let save = move || {
        if saving.get_untracked() || adding.get_untracked() || checking.get_untracked() {
            return;
        }
        saving.set(true);
        error.set(None);
        let settings = draft.get_untracked();
        let language = settings.look.language;
        let typed = passwords.get_untracked();
        spawn_local(async move {
            match api::save_settings(settings, typed).await {
                Ok(()) => {
                    // A new language draws the window again, in it.
                    if crate::i18n::apply(language) {
                        let _ = window().location().reload();
                        return;
                    }
                    // The backend fills in new accounts' mail folders.
                    saved.set(api::get_settings().await.ok());
                    saving.set(false);
                    open.set(false);
                }
                Err(e) => {
                    error.set(Some(crate::i18n::said(&e)));
                    saving.set(false);
                }
            }
        });
    };

    let stop_add = Callback::new(move |()| {
        if start_add && draft.with_untracked(|d| d.accounts.iter().all(|a| a.id.is_some())) {
            cancel();
        } else {
            adding.set(false);
            error.set(None);
        }
    });
    let begin_add = move || {
        capturing.set(None);
        error.set(None);
        adding.set(true);
    };
    let add_account = Callback::new(move |(account, password): ConnectedAccount| {
        if draft.with_untracked(|d| d.accounts.iter().any(|a| a.address.eq_ignore_ascii_case(&account.address))) {
            error.set(Some(t("That account is already here.").into()));
            return;
        }
        passwords.update(|p| { p.insert(account.address.clone(), password); });
        let index = draft.with_untracked(|d| d.accounts.len());
        draft.update(|d| d.accounts.push(account));
        which.set(index);
        tab.set(Tab::Account);
        error.set(None);
        adding.set(false);
    });

    let keys = window_event_listener(ev::keydown, move |e| {
        if adding.get_untracked() {
            if e.key() == "Escape" && !checking.get_untracked() {
                e.prevent_default();
                stop_add.run(());
            }
            return;
        }
        if saving.get_untracked() || checking.get_untracked() {
            return;
        }
        if let Some(action) = capturing.get_untracked() {
            e.prevent_default();
            let key = e.key();
            capturing.set(None);
            if key != "Escape" && !keys::RESERVED.contains(&key.as_str()) {
                draft.update(|d| {
                    if key == action.default_key() {
                        d.keys.remove(action.id());
                    } else {
                        d.keys.insert(action.id().to_string(), key);
                    }
                });
            }
            return;
        }
        let in_field = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
            .is_some_and(|el| matches!(el.tag_name().as_str(), "INPUT" | "SELECT" | "TEXTAREA"));
        let tabs: Vec<_> = visible_tabs(advanced.get_untracked()).collect();
        let at = tabs.iter().position(|(t, _)| *t == tab.get_untracked()).unwrap_or(0);
        match e.key().as_str() {
            "Escape" => cancel(),
            "Enter" if e.ctrl_key() => save(),
            // Arrow keys move between tabs, as in any tab list.
            "ArrowRight" if !in_field => tab.set(tabs[(at + 1) % tabs.len()].0),
            "ArrowLeft" if !in_field => tab.set(tabs[(at + tabs.len() - 1) % tabs.len()].0),
            _ => return,
        }
        e.prevent_default();
    });
    on_cleanup(move || keys.remove());

    let account = move || {
        if draft.with_untracked(|d| d.accounts.is_empty()) {
            return view! {
                <p>{t("glassmail reads this Maildir and doesn’t fetch mail itself:")}</p>
                <label class="gm-field">
                    <span>{t("Maildir folder")}</span>
                    <input prop:value=move || draft.with(|d| d.maildir.clone().unwrap_or_default())
                        on:input=move |ev| draft.update(|d| d.maildir = Some(event_target_value(&ev))) />
                </label>
                <button class="gm-link" on:click=move |_| begin_add()>{t("Add another account")}</button>
            }
            .into_any();
        }
        let at = move || which.get().min(draft.with(|d| d.accounts.len().saturating_sub(1)));
        let field = move |f: fn(&Account) -> String| move || draft.with(|d| d.accounts.get(at()).map(f).unwrap_or_default());
        let set = move |f: fn(&mut Account, String)| {
            move |ev: ev::Event| {
                let value = event_target_value(&ev);
                let i = at();
                draft.update(|d| {
                    if let Some(a) = d.accounts.get_mut(i) {
                        f(a, value)
                    }
                });
                probe.set(None);
            }
        };
        let address = move || field(|a| a.address.clone())();
        let pop = move || draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.protocol == Protocol::Pop3));
        let check = move |_| {
            let Some(account) = draft.with_untracked(|d| d.accounts.get(at()).cloned()) else { return };
            let typed = passwords.with_untracked(|p| p.get(&account.address).cloned()).filter(|p| !p.is_empty());
            probe.set(Some(Ok(t("Connecting…").into())));
            spawn_local(async move { probe.set(Some(api::test_account(account, typed, None).await)) });
        };
        let remove = move |_| {
            let i = at();
            let removed = draft.try_update(|d| {
                (i < d.accounts.len()).then(|| d.accounts.remove(i))
            }).flatten();
            if let Some(account) = removed {
                passwords.update(|p| { p.remove(&account.address); });
            }
            which.set(i.saturating_sub(1));
            probe.set(None);
        };
        view! {
            <div class="gm-accounts" role="tablist" aria-label=t("Accounts")>
                {move || draft
                    .with(|d| d.accounts.iter().map(|a| a.address.clone()).collect::<Vec<_>>())
                    .into_iter()
                    .enumerate()
                    .map(|(i, address)| {
                        let label = if address.is_empty() { t("New account").to_string() } else { address };
                        view! {
                            <button role="tab" aria-selected=move || (at() == i).to_string() on:click=move |_| { which.set(i); probe.set(None) }>
                                {label}
                            </button>
                        }
                    })
                    .collect_view()}
                <button class="gm-accounts__add" aria-label=t("Add an account") data-tip=t("Add an account") on:click=move |_| begin_add()>
                    <span class="gm-ico" inner_html=crate::icons::svg("add")></span>
                </button>
            </div>
            <div class="gm-fields gm-fields--wide">
                <label class="gm-field">
                    <span>{t("Email address")}</span>
                    <input
                        type="email"
                        prop:value=address
                        on:input=set(|a, v| a.address = v.trim().to_string())
                        on:change=set(|a, v| {
                            // A new account gets the usual servers for its address.
                            if a.host.is_empty() {
                                a.host = guess_host(&v, a.protocol);
                                a.port = default_port(a.protocol, a.security);
                            }
                            if a.username.is_empty() {
                                a.username = v.trim().to_string();
                            }
                        })
                    />
                </label>
                <label class="gm-field">
                    <span>{t("Your name")}</span>
                    <input prop:value=field(|a| a.name.clone()) on:input=set(|a, v| a.name = v) />
                </label>
            </div>
            <label class="gm-field">
                <span>{t("Password")}</span>
                <input
                    type="password"
                    placeholder=move || if draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.store.is_empty())) { t("Needed for a new account") } else { t("Unchanged") }
                    prop:value=move || passwords.with(|p| p.get(&address()).cloned().unwrap_or_default())
                    on:input=move |ev| {
                        let value = event_target_value(&ev);
                        passwords.update(|p| {
                            p.insert(address(), value);
                        });
                    }
                />
            </label>
            <div class="gm-fields gm-fields--3">
                <label class="gm-field">
                    <span>{t("Incoming server")}</span>
                    <input prop:value=field(|a| a.host.clone()) on:input=set(|a, v| a.host = v.trim().to_string()) />
                </label>
                <label class="gm-field">
                    <span>{t("Protocol")}</span>
                    <select on:change=set(|a, v| {
                        a.protocol = if v == "imap" { Protocol::Imap } else { Protocol::Pop3 };
                        a.port = default_port(a.protocol, a.security);
                    })>
                        <option value="pop3" selected=pop>"POP3"</option>
                        <option value="imap" selected=move || !pop()>"IMAP"</option>
                    </select>
                </label>
                <label class="gm-field">
                    <span>{t("Port")}</span>
                    <input inputmode="numeric" prop:value=field(|a| a.port.to_string()) on:input=set(|a, v| a.port = v.trim().parse().unwrap_or(a.port)) />
                </label>
            </div>
            <label class="gm-field">
                <span>{t("Incoming security")}</span>
                <select on:change=set(|a, v| {
                    a.security = if v == "starttls" { Security::Starttls } else { Security::Tls };
                    a.port = default_port(a.protocol, a.security);
                })>
                    <option value="tls" prop:selected=move || draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.security == Security::Tls))>{t("TLS")}</option>
                    <option value="starttls" prop:selected=move || draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.security == Security::Starttls))>{t("STARTTLS")}</option>
                </select>
            </label>
            <div class="gm-fields gm-fields--3">
                <label class="gm-field">
                    <span>{t("Sending server")}</span>
                    <input placeholder=t("Like the incoming one") prop:value=field(|a| a.smtp.host.clone()) on:input=set(|a, v| a.smtp.host = v.trim().to_string()) />
                </label>
                <label class="gm-field">
                    <span>{t("Security")}</span>
                    <select on:change=set(|a, v| {
                        a.smtp.security = if v == "starttls" { Security::Starttls } else { Security::Tls };
                        a.smtp.port = if a.smtp.security == Security::Tls { 465 } else { 587 };
                    })>
                        <option value="tls" selected=move || draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.smtp.security == Security::Tls))>"TLS"</option>
                        <option value="starttls" selected=move || draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.smtp.security == Security::Starttls))>"STARTTLS"</option>
                    </select>
                </label>
                <label class="gm-field">
                    <span>{t("Port")}</span>
                    <input inputmode="numeric" prop:value=field(|a| a.smtp.port.to_string()) on:input=set(|a, v| a.smtp.port = v.trim().parse().unwrap_or(a.smtp.port)) />
                </label>
            </div>
            <label class="gm-field">
                <span>{t("Sending user name")}</span>
                <input placeholder=t("Like the incoming one") prop:value=field(|a| a.smtp.username.clone())
                    on:input=set(|a, v| a.smtp.username = v.trim().to_string()) />
            </label>
            <div class="gm-fields gm-fields--wide">
                <label class="gm-field">
                    <span>{t("User name")}</span>
                    <input prop:value=field(|a| a.username.clone()) on:input=set(|a, v| a.username = v.trim().to_string()) />
                </label>
                <label class="gm-field">
                    <span>{t("Check for mail")}</span>
                    <select on:change=set(|a, v| a.check_minutes = v.parse().unwrap_or(5))>
                        {[1u32, 5, 15, 30, 60]
                            .into_iter()
                            .map(|m| {
                                let label = if m == 1 { t("Every minute").to_string() } else { tf("Every {} minutes", &[&m]) };
                                view! { <option value=m.to_string() selected=move || draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.check_minutes == m))>{label}</option> }
                            })
                            .collect_view()}
                    </select>
                </label>
            </div>
            {move || pop().then(|| view! {
                <label class="gm-field">
                    <span>{t("Keep mail on the server")}</span>
                    <select on:change=set(|a, v| a.keep_days = v.parse().unwrap_or(14))>
                        {[(1u32, t("1 day after fetching")), (7, t("7 days after fetching")), (14, t("14 days after fetching")), (30, t("30 days after fetching")), (0, t("Forever"))]
                            .into_iter()
                            .map(|(days, label)| view! {
                                <option value=days.to_string() selected=move || draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.keep_days == days))>{label}</option>
                            })
                            .collect_view()}
                    </select>
                </label>
            })}
            {move || (!pop()).then(|| view! {
                <label class="gm-check">
                    <input
                        type="checkbox"
                        role="switch"
                        prop:checked=move || draft.with(|d| d.accounts.get(at()).is_some_and(|a| a.sync_to_server))
                        on:change=move |ev| {
                            let checked = event_target_checked(&ev);
                            draft.update(|d| {
                                if let Some(a) = d.accounts.get_mut(at()) {
                                    a.sync_to_server = checked;
                                }
                            });
                        }
                    />
                    <span>{t("Keep the server in step: reading, flags, moves and deletes here change the mail on the server too")}</span>
                </label>
            })}
            {move || probe.get().map(|r| match r {
                Ok(m) => view! { <p class="gm-probe is-ok" role="status">{m}</p> }.into_any(),
                Err(e) => view! { <p class="gm-probe is-error" role="status">{crate::i18n::said(&e)}</p> }.into_any(),
            })}
            <div class="gm-row-actions">
                <button class="gm-link" on:click=check>{t("Check connection")}</button>
                <button class="gm-link" on:click=remove>{t("Remove this account")}</button>
            </div>
            <p class="gm-note">{t("Removing an account stops fetching and sending for it. Its mail stays on this computer.")}</p>
        }
        .into_any()
    };

    let look = move || {
        let choice = move |value: Theme, title: &'static str| {
            view! {
                <button
                    class="gm-choice"
                    role="radio"
                    aria-checked=move || (draft.with(|d| d.look.theme) == value).to_string()
                    on:click=move |_| draft.update(|d| d.look.theme = value)
                >
                    <span class="gm-choice__title">{title}</span>
                </button>
            }
        };
        view! {
            <div class="gm-looks" role="radiogroup" aria-label=t("Look")>
                {choice(Theme::Desktop, t("Like my device"))}
                {choice(Theme::Light, t("Light"))}
                {choice(Theme::Dark, t("Dark"))}
            </div>
            <p>{t("Language")}</p>
            <div class="gm-looks" role="radiogroup" aria-label=t("Language")>
                {[(Language::Auto, t("Like my system")), (Language::En, "English"), (Language::Pl, "Polski")]
                    .into_iter()
                    .map(|(value, title)| view! {
                        <button
                            class="gm-choice"
                            role="radio"
                            aria-checked=move || (draft.with(|d| d.look.language) == value).to_string()
                            on:click=move |_| draft.update(|d| d.look.language = value)
                        >
                            <span class="gm-choice__title">{title}</span>
                        </button>
                    })
                    .collect_view()}
            </div>
            {move || advanced.get().then(|| view! {
            <label class="gm-check">
                <input
                    type="checkbox"
                    prop:checked=move || draft.with(|d| d.look.dark_mail)
                    on:change=move |_| draft.update(|d| d.look.dark_mail = !d.look.dark_mail)
                />
                <span>
                    {t("Show HTML mail in dark colours in the dark look")}
                    <small>{t("The sun button in a message switches back to its own colours")}</small>
                </span>
            </label>
            })}
        }
    };

    let reading = move || {
        let choice = move |value: MarkRead, title: &'static str, text: &'static str| {
            view! {
                <button
                    class="gm-choice"
                    role="radio"
                    aria-checked=move || (draft.with(|d| d.reading.mark_read) == value).to_string()
                    on:click=move |_| draft.update(|d| d.reading.mark_read = value)
                >
                    <span class="gm-choice__title">{title}</span>
                    <span class="gm-choice__text">{text}</span>
                </button>
            }
        };
        view! {
            {on_android().then(|| view! {
                <label class="gm-check">
                    <input
                        type="checkbox"
                        prop:checked=move || draft.with(|d| d.reading.background_check)
                        on:change=move |_| draft.update(|d| d.reading.background_check = !d.reading.background_check)
                    />
                    <span>
                        {t("Check for mail in the background")}
                        <small>{t("Android runs checks at least 15 minutes apart and may delay them in battery saver")}</small>
                    </span>
                </label>
            })}
            <label class="gm-check">
                <input
                    type="checkbox"
                    prop:checked=move || draft.with(|d| d.reading.conversations)
                    on:change=move |_| draft.update(|d| d.reading.conversations = !d.reading.conversations)
                />
                <span>
                    {t("Group messages into conversations")}
                    <small>{t("Replies sit under one row, and the reading pane shows the whole exchange, your own replies included")}</small>
                </span>
            </label>
            <p>{t("Mark a message as read")}</p>
            <div class="gm-stack" role="radiogroup" aria-label=t("Mark as read")>
                {choice(MarkRead::Open, t("When I open it"), t("Right away"))}
                {choice(MarkRead::Delay, t("After a few seconds"), t("Only if it stays open for 3 seconds, so skimming past doesn’t count"))}
                {choice(MarkRead::Never, t("Only when I say so"), t("With the unread key or button"))}
            </div>
        }
    };

    let writing = move || {
        view! {
            <label class="gm-field">
                <span>{t("Signature")}</span>
                <textarea
                    class="gm-signature"
                    rows="5"
                    placeholder=t("Added under new messages and replies")
                    prop:value=move || draft.with(|d| d.writing.signature.clone())
                    on:input=move |ev| draft.update(|d| d.writing.signature = event_target_value(&ev))
                ></textarea>
            </label>
            {move || advanced.get().then(|| view! {
                <p class="gm-note">{t("It goes under the usual “-- ” line, so mail apps can tell it from the message. Ctrl+Enter sends a message; Esc keeps it in Drafts.")}</p>
            })}
        }
    };

    let pictures = move || {
        let choice = move |value: PicturePolicy, title: &'static str, text: &'static str| {
            view! {
                <button
                    class="gm-choice"
                    role="radio"
                    aria-checked=move || (draft.with(|d| d.pictures.policy) == value).to_string()
                    on:click=move |_| draft.update(|d| d.pictures.policy = value)
                >
                    <span class="gm-choice__title">{title}</span>
                    <span class="gm-choice__text">{text}</span>
                </button>
            }
        };
        view! {
            <p>{t("Pictures from the internet tell the sender when you open their mail")}</p>
            <div class="gm-stack" role="radiogroup" aria-label=t("Pictures")>
                {choice(PicturePolicy::Ask, t("Ask"), t("Blocked, with a bar to load them once or always for that sender"))}
                {choice(PicturePolicy::Always, t("Always load"), t("Every sender can see when you open their mail"))}
                {choice(PicturePolicy::Never, t("Never load"), t("No bar, no pictures from the internet"))}
            </div>
            <p>{t("Trusted senders")}</p>
            {move || {
                let trusted = draft.with(|d| d.pictures.trusted.clone());
                if trusted.is_empty() {
                    view! { <p class="gm-note">{t("None yet. “Always for …” in a message adds its sender here.")}</p> }.into_any()
                } else {
                    view! {
                        <ul class="gm-list-plain">
                            {trusted
                                .into_iter()
                                .map(|address| {
                                    let gone = address.clone();
                                    view! {
                                        <li>
                                            <span>{address}</span>
                                            <button class="gm-btn" on:click=move |_| draft.update(|d| d.pictures.trusted.retain(|a| *a != gone))>{t("Remove")}</button>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    }
                    .into_any()
                }
            }}
        }
    };

    let shortcuts = move || {
        let map = Memo::new(move |_| draft.with(|d| keys::keymap(&d.keys)));
        let clashes = Memo::new(move |_| map.with(|m| keys::clashes(m)));
        view! {
            <p>{t("Click a key, then press the one you want. Arrow keys and Delete always work too.")}</p>
            <ul class="gm-list-plain gm-keys">
                {keys::ALL
                    .iter()
                    .map(|action| {
                        let action = *action;
                        let key = move || map.with(|m| keys::show(&keys::key_of(m, action)));
                        view! {
                            <li>
                                <span>
                                    {action.label()}
                                    {move || clashes.with(|c| c.contains(&action)).then(|| view! { <small class="gm-clash">{t("Same key as another action; that one wins")}</small> })}
                                </span>
                                <button
                                    class="gm-keycap"
                                    class=("is-capturing", move || capturing.get() == Some(action))
                                    on:click=move |_| capturing.set(Some(action))
                                >
                                    {move || if capturing.get() == Some(action) { t("Press a key").to_string() } else { key() }}
                                </button>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
            <div class="gm-row-actions">
                <button class="gm-link" on:click=move |_| draft.update(|d| d.keys.clear())>{t("Reset to defaults")}</button>
                <button class="gm-link" on:click=move |_| { cancel(); tour.set(Some(0)) }>{t("Show the tour")}</button>
            </div>
        }
    };

    // Keyboard and screen reader focus moves into the sheet when it opens.
    let sheet = NodeRef::<leptos::html::Section>::new();
    Effect::new(move |_| {
        if let Some(el) = sheet.get() {
            let _ = el.focus();
        }
    });

    let accounts_empty = Memo::new(move |_| draft.with(|d| d.accounts.is_empty()));
    let has_added = Memo::new(move |_| draft.with(|d| d.accounts.iter().any(|a| a.id.is_none())));
    view! {
        <div class="gm-sheet-backdrop" on:click=move |_| {
            if !adding.get_untracked() { cancel() }
        }></div>
        <section class="gm-sheet gm-card" node_ref=sheet tabindex="-1" role="dialog" aria-modal="true"
            aria-label=move || t(if adding.get() { "Add an account" } else { "Settings" })>
            {move || if adding.get() {
                view! {
                    <h2>{t("Add an account")}</h2>
                    <div class="gm-sheet__body">
                        <AccountSetup on_connected=add_account on_back=stop_add pending=checking />
                    </div>
                }.into_any()
            } else {
                view! {
                    <h2>{t("Settings")}</h2>
                    <nav class="gm-tabs" role="tablist">
                        {move || visible_tabs(advanced.get()).map(|(item, label)| view! {
                            <button role="tab" aria-selected=move || (tab.get() == item).to_string()
                                disabled=move || checking.get() || saving.get()
                                on:click=move |_| tab.set(item)>
                                {t(label)}
                            </button>
                        }).collect_view()}
                    </nav>
                    <div class="gm-sheet__body">
                        {move || match (tab.get(), advanced.get()) {
                            (Tab::Account, true) => { accounts_empty.track(); account().into_any() }
                            (Tab::Account, false) => view! { <SimpleAccounts draft passwords checking on_add=Callback::new(move |()| begin_add()) /> }.into_any(),
                            (Tab::Look, _) => look().into_any(),
                            (Tab::Reading, _) => reading().into_any(),
                            (Tab::Writing, _) => writing().into_any(),
                            (Tab::Pictures, _) => pictures().into_any(),
                            (Tab::Encryption, true) => view! { <Encryption saved draft /> }.into_any(),
                            (Tab::Encryption, false) => view! { <SimpleEncryption draft /> }.into_any(),
                            (Tab::Keys, _) => shortcuts().into_any(),
                        }}
                    </div>
                    {move || has_added.get().then(|| view! { <p class="gm-note">{t("Save to finish adding your account.")}</p> })}
                    <label class="gm-check">
                        <input type="checkbox" role="switch" prop:checked=move || advanced.get()
                            disabled=move || saving.get() || checking.get()
                            on:change=move |ev| {
                                let on = event_target_checked(&ev);
                                if !on && !visible_tabs(false).any(|(item, _)| item == tab.get_untracked()) {
                                    tab.set(Tab::Account);
                                }
                                probe.set(None);
                                capturing.set(None);
                                draft.update(|d| d.look.advanced = on);
                            } />
                        <span>{t("Show advanced settings")}</span>
                    </label>
                    <div class="gm-card__actions">
                        <button class="gm-btn" disabled=move || checking.get() || saving.get() on:click=move |_| cancel()>{t("Cancel")}</button>
                        <button class="gm-btn gm-btn--primary" disabled=move || saving.get() || checking.get() on:click=move |_| save()>{t("Save")}</button>
                    </div>
                }.into_any()
            }}
            {move || error.get().map(|e| view! { <p class="gm-probe is-error" role="alert">{e}</p> })}
        </section>
    }
    .into_any()
}

/// Whether the interface is running inside Android's WebView.
fn on_android() -> bool {
    web_sys::window()
        .and_then(|w| w.navigator().user_agent().ok())
        .is_some_and(|ua| ua.contains("Android"))
}

#[component]
fn SimpleAccounts(
    draft: RwSignal<Settings>,
    passwords: RwSignal<HashMap<String, String>>,
    checking: RwSignal<bool>,
    on_add: Callback<()>,
) -> impl IntoView {
    let editing = RwSignal::new(None::<usize>);
    let rows = Memo::new(move |_| draft.with(|d| {
        d.accounts.iter().map(|a| (a.address.clone(), a.name.clone())).collect::<Vec<_>>()
    }));
    view! {
        <ul class="gm-list-plain gm-simple-accounts">
            {move || rows.get().into_iter().enumerate().map(|(index, (address, name))| {
                let for_remove = address.clone();
                let for_password = address.clone();
                let editing_row = move || editing.get() == Some(index);
                view! {
                    <li>
                        <div>
                            {(!name.trim().is_empty()).then(|| view! { <strong>{name}</strong> })}
                            <div>{address}</div>
                            {move || {
                                let saved = draft.with(|d| d.accounts.get(index).is_some_and(|a| a.id.is_some()));
                                let pending = saved && passwords.with(|p| p.get(&for_password).is_some_and(|p| !p.is_empty()));
                                pending.then(|| view! { <small>{t("Save to use the new password.")}</small> })
                            }}
                        </div>
                        <div class="gm-row-actions">
                            <button class="gm-link" disabled=move || checking.get() on:click=move |_| {
                                editing.set(if editing_row() { None } else { Some(index) });
                            }>{t("Change password")}</button>
                            <button class="gm-link" disabled=move || checking.get() on:click=move |_| {
                                editing.set(None);
                                draft.update(|d| {
                                    if let Some(i) = d.accounts.iter().position(|a| a.address == for_remove) {
                                        d.accounts.remove(i);
                                    }
                                });
                                passwords.update(|p| { p.remove(&for_remove); });
                            }>{t("Remove account")}</button>
                        </div>
                        {move || editing_row().then(|| view! {
                            <ChangePassword draft passwords checking index on_done=Callback::new(move |()| editing.set(None)) />
                        })}
                    </li>
                }
            }).collect_view()}
        </ul>
        <button class="gm-link" disabled=move || checking.get() on:click=move |_| on_add.run(())>{t("Add another account")}</button>
    }
}

#[component]
fn ChangePassword(
    draft: RwSignal<Settings>,
    passwords: RwSignal<HashMap<String, String>>,
    checking: RwSignal<bool>,
    index: usize,
    on_done: Callback<()>,
) -> impl IntoView {
    let typed = RwSignal::new(String::new());
    let issue = RwSignal::new(None::<SetupFailure>);
    view! {
        <form class="gm-account-setup" on:submit=move |ev: ev::SubmitEvent| {
            ev.prevent_default();
            if checking.get_untracked() {
                return;
            }
            let Some(account) = draft.with_untracked(|d| d.accounts.get(index).cloned()) else { return };
            let password = typed.get_untracked();
            issue.set(None);
            checking.set(true);
            spawn_local(async move {
                let result = api::check_account_password(&account, &password).await;
                checking.set(false);
                match result {
                    Ok(()) => {
                        passwords.update(|p| { p.insert(account.address, password); });
                        on_done.run(());
                    }
                    Err(e) => issue.set(Some(e)),
                }
            });
        }>
            <label class="gm-field">
                <span>{t("New password")}</span>
                <input type="password" autocomplete="current-password" required disabled=move || checking.get()
                    prop:value=move || typed.get() on:input=move |ev| {
                        issue.set(None);
                        typed.set(event_target_value(&ev));
                    } />
            </label>
            {move || checking.get().then(|| view! { <p class="gm-probe" role="status">{t("Checking your password…")}</p> })}
            {move || issue.get().map(|problem| view! { <SetupProblem problem replacing=true /> })}
            <button type="submit" class="gm-btn gm-btn--tonal" disabled=move || checking.get()>{t("Check new password")}</button>
        </form>
    }
}

#[component]
fn SimpleEncryption(draft: RwSignal<Settings>) -> impl IntoView {
    let accounts = draft.with_untracked(|d| d.accounts.iter().map(|a| (a.address.clone(), a.id.is_some())).collect::<Vec<_>>());
    view! {
        {accounts.is_empty().then(|| view! { <p>{t("Add an account to use encryption.")}</p> })}
        {accounts.into_iter().enumerate().map(|(index, (address, existing))| {
            let has_key = RwSignal::new((!existing).then_some(false));
            if existing {
                let address = address.clone();
                spawn_local(async move {
                    let result = api::openpgp_own(&address).await.ok().flatten().is_some();
                    let _ = has_key.try_update(|v| *v = Some(result));
                });
            }
            view! {
                <label class="gm-check">
                    <input type="checkbox" role="switch" disabled=move || has_key.with(Option::is_none)
                        prop:checked=move || draft.with(|d| d.accounts.get(index).is_some_and(|a| {
                            a.auto_encrypt.unwrap_or_else(|| has_key.get().unwrap_or(false))
                        }))
                        on:change=move |ev| {
                            let on = event_target_checked(&ev);
                            draft.update(|d| d.accounts[index].auto_encrypt = Some(on));
                        } />
                    <span>{t("Encrypt mail when I can")}<small>{address}</small></span>
                </label>
            }
        }).collect_view()}
    }
}

/// Settings, Encryption: each account's OpenPGP key (make, import, give
/// away, remove) and the keys glassmail knows for other people.
#[component]
fn Encryption(saved: RwSignal<Option<Settings>>, draft: RwSignal<Settings>) -> impl IntoView {
    // Only accounts already saved have an id to hang a key on.
    let accounts: Vec<String> = saved.with_untracked(|s| s.as_ref().map(|s| s.accounts.iter().filter(|a| a.id.is_some()).map(|a| a.address.clone()).collect()).unwrap_or_default());
    let own = RwSignal::new(HashMap::<String, Option<api::KeyInfo>>::new());
    let people = RwSignal::new(Vec::<api::KeyInfo>::new());
    let note = RwSignal::new(None::<Result<String, String>>);
    // A secret key file picked for an account, waiting for its passphrase.
    let importing = RwSignal::new(None::<(String, String)>);
    let passphrase = RwSignal::new(String::new());
    let removing = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let reload = move || {
        let accounts = saved.with_untracked(|s| s.as_ref().map(|s| s.accounts.iter().filter(|a| a.id.is_some()).map(|a| a.address.clone()).collect::<Vec<_>>()).unwrap_or_default());
        spawn_local(async move {
            let mut found = HashMap::new();
            for a in accounts {
                let key = api::openpgp_own(&a).await.ok().flatten();
                found.insert(a, key);
            }
            own.set(found);
            people.set(api::openpgp_people().await.unwrap_or_default());
        });
    };
    reload();
    let report = move |r: Result<String, String>| {
        busy.set(false);
        note.set(Some(r.map_err(|e| crate::i18n::said(&e))));
        reload();
    };
    let make = move |account: String| {
        busy.set(true);
        note.set(Some(Ok(t("Making a key…").into())));
        spawn_local(async move { report(api::openpgp_generate(&account).await.map(|_| t("Your key is ready. Mail you send now tells people your key.").into())) });
    };
    let pick_secret = move |account: String| {
        spawn_local(async move {
            if let Some(file) = api::pick_files().await.ok().and_then(|f| f.into_iter().next()) {
                passphrase.set(String::new());
                importing.set(Some((account, file.path)));
            }
        });
    };
    let finish_import = move || {
        let Some((account, path)) = importing.get_untracked() else { return };
        let pass = passphrase.get_untracked();
        busy.set(true);
        spawn_local(async move {
            let r = api::openpgp_import_secret(&account, &path, &pass).await;
            if r.is_ok() {
                importing.set(None);
            }
            report(r.map(|_| t("Key imported").into()));
        });
    };
    let export = move |account: String| spawn_local(async move {
        match api::openpgp_export(&account, t("Save public key")).await {
            Ok(Some(path)) => report(Ok(tf("Saved {}", &[&path]))),
            Ok(None) => {}
            Err(error) => report(Err(error)),
        }
    });
    let remove = move |account: String| {
        if removing.get_untracked().as_deref() != Some(account.as_str()) {
            removing.set(Some(account));
            return;
        }
        removing.set(None);
        spawn_local(async move {
            let removed = api::openpgp_remove(&account).await;
            if removed.is_ok() {
                draft.update(|d| {
                    if let Some(a) = d.accounts.iter_mut().find(|a| a.address == account)
                        && a.auto_encrypt == Some(true)
                    {
                        a.auto_encrypt = Some(false);
                    }
                });
            }
            report(removed.map(|()| t("Key removed").into()));
        });
    };
    let import_public = move |_| {
        spawn_local(async move {
            if let Some(file) = api::pick_files().await.ok().and_then(|f| f.into_iter().next()) {
                report(api::openpgp_import_public(&file.path).await.map(|found| tf("Key added for {}", &[&found.join(", ")])));
            }
        });
    };
    let forget = move |address: String| spawn_local(async move { report(api::openpgp_forget(&address).await.map(|()| t("Key forgotten").into())) });

    view! {
        <p class="gm-note">{t("With a key, glassmail signs and encrypts mail to people whose key it knows, and opens mail encrypted to you. It learns people's keys from their mail (Autocrypt) or from a file.")}</p>
        {(accounts.is_empty()).then(|| view! { <p class="gm-note">{t("Save an account first.")}</p> })}
        <ul class="gm-list-plain gm-pgp">
            {accounts
                .into_iter()
                .map(|account| {
                    let a = account.clone();
                    let key = Memo::new(move |_| own.with(|o| o.get(&a).cloned().flatten()));
                    let key = move || key.get();
                    let (a1, a2, a3, a4, a5) = (account.clone(), account.clone(), account.clone(), account.clone(), account.clone());
                    view! {
                        <li>
                            <span>
                                {account.clone()}
                                <small class="gm-pgp__print">{move || key().map(|k| k.fingerprint).unwrap_or_else(|| t("No key yet").into())}</small>
                            </span>
                            <span class="gm-row-actions">
                                {move || match key() {
                                    None => {
                                        let (m, p) = (a1.clone(), a2.clone());
                                        view! {
                                            <button class="gm-btn gm-btn--tonal" disabled=move || busy.get() on:click=move |_| make(m.clone())>{t("Make a key")}</button>
                                            <button class="gm-btn" on:click=move |_| pick_secret(p.clone())>{t("Import a key")}</button>
                                        }
                                        .into_any()
                                    }
                                    Some(_) => {
                                        let (e, r, r2) = (a3.clone(), a4.clone(), a5.clone());
                                        view! {
                                            <button class="gm-btn" on:click=move |_| export(e.clone())>{t("Save public key")}</button>
                                            <button class="gm-btn" on:click=move |_| remove(r.clone())>
                                                {move || if removing.get().as_deref() == Some(r2.as_str()) { t("Remove for good?") } else { t("Remove") }}
                                            </button>
                                        }
                                        .into_any()
                                    }
                                }}
                            </span>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
        {move || importing.get().map(|(account, _)| view! {
            <label class="gm-field">
                <span>{tf("Passphrase of the key for {}", &[&account])}</span>
                <input type="password" placeholder=t("Empty if it has none") prop:value=move || passphrase.get() on:input=move |ev| passphrase.set(event_target_value(&ev)) />
            </label>
            <div class="gm-row-actions">
                <button class="gm-btn" on:click=move |_| importing.set(None)>{t("Cancel")}</button>
                <button class="gm-btn gm-btn--primary" disabled=move || busy.get() on:click=move |_| finish_import()>{t("Import")}</button>
            </div>
        })}
        {move || note.get().map(|r| match r {
            Ok(m) => view! { <p class="gm-probe is-ok" role="status">{m}</p> }.into_any(),
            Err(e) => view! { <p class="gm-probe is-error" role="status">{e}</p> }.into_any(),
        })}
        <p>{t("Other people's keys")}</p>
        {move || if people.with(Vec::is_empty) {
            view! { <p class="gm-note">{t("None yet. They arrive with people's mail, or import one.")}</p> }.into_any()
        } else {
            view! {
                <ul class="gm-list-plain gm-pgp">
                    {people
                        .get()
                        .into_iter()
                        .map(|k| {
                            let gone = k.address.clone();
                            let from = if k.source == "autocrypt" { t("from their mail") } else { t("from a file") };
                            view! {
                                <li>
                                    <span>{k.address}<small class="gm-pgp__print">{format!("{} · {}", k.fingerprint, from)}</small></span>
                                    <button class="gm-btn" on:click=move |_| forget(gone.clone())>{t("Forget")}</button>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            }
            .into_any()
        }}
        <div class="gm-row-actions">
            <button class="gm-link" on:click=import_public>{t("Import someone's key")}</button>
        </div>
    }
}
