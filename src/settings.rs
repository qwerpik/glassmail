//! The Settings sheet: account, look, reading, pictures and keyboard
//! shortcuts. Changes are a draft until Save; the look previews live.

use leptos::{ev, prelude::*, task::spawn_local};
use wasm_bindgen::JsCast;

use crate::api::{self, MarkRead, PicturePolicy, Protocol, Security, Settings, Theme};
use crate::keys::{self, Action};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Account,
    Look,
    Reading,
    Pictures,
    Keys,
}

const TABS: &[(Tab, &str)] =
    &[(Tab::Account, "Account"), (Tab::Look, "Look"), (Tab::Reading, "Reading"), (Tab::Pictures, "Pictures"), (Tab::Keys, "Keys")];

#[component]
pub fn SettingsSheet(
    saved: RwSignal<Option<Settings>>,
    open: RwSignal<bool>,
    theme: RwSignal<Theme>,
    tour: RwSignal<Option<usize>>,
) -> impl IntoView {
    let Some(start) = saved.get_untracked() else { return ().into_any() };
    let draft = RwSignal::new(start);
    let password = RwSignal::new(String::new());
    let tab = RwSignal::new(Tab::Account);
    let probe = RwSignal::new(None::<Result<String, String>>);
    let error = RwSignal::new(None::<String>);
    let saving = RwSignal::new(false);
    let capturing = RwSignal::new(None::<Action>);

    // The look previews as it's picked; Cancel puts the saved one back.
    Effect::new(move |_| theme.set(draft.with(|d| d.look.theme)));
    let cancel = move || {
        theme.set(saved.with_untracked(|s| s.as_ref().map(|s| s.look.theme).unwrap_or_default()));
        open.set(false);
    };
    let save = move || {
        saving.set(true);
        error.set(None);
        let settings = draft.get_untracked();
        let typed = Some(password.get_untracked()).filter(|p| !p.is_empty());
        spawn_local(async move {
            match api::save_settings(settings.clone(), typed).await {
                Ok(()) => {
                    saved.set(Some(settings));
                    open.set(false);
                }
                Err(e) => error.set(Some(e)),
            }
            saving.set(false);
        });
    };

    let keys = window_event_listener(ev::keydown, move |e| {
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
            .is_some_and(|el| matches!(el.tag_name().as_str(), "INPUT" | "SELECT"));
        let at = TABS.iter().position(|(t, _)| *t == tab.get_untracked()).unwrap_or(0);
        match e.key().as_str() {
            "Escape" => cancel(),
            "Enter" if e.ctrl_key() => save(),
            // Arrow keys move between tabs, as in any tab list.
            "ArrowRight" if !in_field => tab.set(TABS[(at + 1) % TABS.len()].0),
            "ArrowLeft" if !in_field => tab.set(TABS[(at + TABS.len() - 1) % TABS.len()].0),
            _ => return,
        }
        e.prevent_default();
    });
    on_cleanup(move || keys.remove());

    let account = move || {
        let Some(_) = draft.with(|d| d.account.clone()) else {
            let path = draft.with(|d| d.maildir.clone()).unwrap_or_default();
            return view! {
                <p>"glassmail reads this Maildir and doesn’t fetch mail itself:"</p>
                <label class="gm-field">
                    <span>"Maildir folder"</span>
                    <input prop:value=path on:input=move |ev| draft.update(|d| d.maildir = Some(event_target_value(&ev))) />
                </label>
            }
            .into_any();
        };
        let field = move |f: fn(&api::Account) -> String| move || draft.with(|d| d.account.as_ref().map(f).unwrap_or_default());
        let set = move |f: fn(&mut api::Account, String)| {
            move |ev: ev::Event| {
                let value = event_target_value(&ev);
                draft.update(|d| {
                    if let Some(a) = d.account.as_mut() {
                        f(a, value)
                    }
                });
                probe.set(None);
            }
        };
        let pop = move || draft.with(|d| d.account.as_ref().is_some_and(|a| a.protocol == Protocol::Pop3));
        let check = move |_| {
            let Some(account) = draft.get_untracked().account else { return };
            let typed = Some(password.get_untracked()).filter(|p| !p.is_empty());
            probe.set(Some(Ok("Connecting…".into())));
            spawn_local(async move { probe.set(Some(api::test_account(account, typed, None).await)) });
        };
        view! {
            <label class="gm-field">
                <span>"Email address"</span>
                <input type="email" prop:value=field(|a| a.address.clone()) on:input=set(|a, v| a.address = v.trim().to_string()) />
            </label>
            <label class="gm-field">
                <span>"Password"</span>
                <input type="password" placeholder="Unchanged" prop:value=move || password.get() on:input=move |ev| password.set(event_target_value(&ev)) />
            </label>
            <div class="gm-fields gm-fields--3">
                <label class="gm-field">
                    <span>"Incoming server"</span>
                    <input prop:value=field(|a| a.host.clone()) on:input=set(|a, v| a.host = v.trim().to_string()) />
                </label>
                <label class="gm-field">
                    <span>"Protocol"</span>
                    <select on:change=set(|a, v| {
                        a.protocol = if v == "imap" { Protocol::Imap } else { Protocol::Pop3 };
                        a.port = match (a.protocol, a.security) {
                            (Protocol::Imap, Security::Tls) => 993,
                            (Protocol::Imap, Security::Starttls) => 143,
                            (Protocol::Pop3, Security::Tls) => 995,
                            (Protocol::Pop3, Security::Starttls) => 110,
                        };
                    })>
                        <option value="pop3" selected=pop>"POP3"</option>
                        <option value="imap" selected=move || !pop()>"IMAP"</option>
                    </select>
                </label>
                <label class="gm-field">
                    <span>"Port"</span>
                    <input inputmode="numeric" prop:value=field(|a| a.port.to_string()) on:input=set(|a, v| a.port = v.trim().parse().unwrap_or(a.port)) />
                </label>
            </div>
            <div class="gm-fields gm-fields--wide">
                <label class="gm-field">
                    <span>"User name"</span>
                    <input prop:value=field(|a| a.username.clone()) on:input=set(|a, v| a.username = v.trim().to_string()) />
                </label>
                <label class="gm-field">
                    <span>"Check for mail"</span>
                    <select on:change=set(|a, v| a.check_minutes = v.parse().unwrap_or(5))>
                        {[1u32, 5, 15, 30, 60]
                            .into_iter()
                            .map(|m| {
                                let label = if m == 1 { "Every minute".to_string() } else { format!("Every {m} minutes") };
                                view! { <option value=m.to_string() selected=move || draft.with(|d| d.account.as_ref().is_some_and(|a| a.check_minutes == m))>{label}</option> }
                            })
                            .collect_view()}
                    </select>
                </label>
            </div>
            {move || pop().then(|| view! {
                <label class="gm-field">
                    <span>"Keep mail on the server"</span>
                    <select on:change=set(|a, v| a.keep_days = v.parse().unwrap_or(14))>
                        {[(1u32, "1 day after fetching"), (7, "7 days after fetching"), (14, "14 days after fetching"), (30, "30 days after fetching"), (0, "Forever")]
                            .into_iter()
                            .map(|(days, label)| view! {
                                <option value=days.to_string() selected=move || draft.with(|d| d.account.as_ref().is_some_and(|a| a.keep_days == days))>{label}</option>
                            })
                            .collect_view()}
                    </select>
                </label>
            })}
            {move || (!pop()).then(|| view! {
                <p class="gm-note">"IMAP copies Inbox, Sent, Drafts and Junk here and leaves everything on the server. Gmail works with an app password."</p>
            })}
            {move || probe.get().map(|r| match r {
                Ok(m) => view! { <p class="gm-probe is-ok" role="status">{m}</p> }.into_any(),
                Err(e) => view! { <p class="gm-probe is-error" role="status">{e}</p> }.into_any(),
            })}
            <button class="gm-link" on:click=check>"Check connection"</button>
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
            <div class="gm-looks" role="radiogroup" aria-label="Look">
                {choice(Theme::Desktop, "Like my desktop")}
                {choice(Theme::Light, "Light")}
                {choice(Theme::Dark, "Dark")}
            </div>
            <label class="gm-check">
                <input
                    type="checkbox"
                    prop:checked=move || draft.with(|d| d.look.dark_mail)
                    on:change=move |_| draft.update(|d| d.look.dark_mail = !d.look.dark_mail)
                />
                <span>
                    "Show HTML mail in dark colours in the dark look"
                    <small>"The sun button in a message switches back to its own colours."</small>
                </span>
            </label>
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
            <p>"Mark a message as read"</p>
            <div class="gm-stack" role="radiogroup" aria-label="Mark as read">
                {choice(MarkRead::Open, "When I open it", "Right away.")}
                {choice(MarkRead::Delay, "After a few seconds", "Only if it stays open for 3 seconds, so skimming past doesn’t count.")}
                {choice(MarkRead::Never, "Only when I say so", "With the unread key or button.")}
            </div>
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
            <p>"Pictures from the internet tell the sender when you open their mail."</p>
            <div class="gm-stack" role="radiogroup" aria-label="Pictures">
                {choice(PicturePolicy::Ask, "Ask", "Blocked, with a bar to load them once or always for that sender.")}
                {choice(PicturePolicy::Always, "Always load", "Every sender can see when you open their mail.")}
                {choice(PicturePolicy::Never, "Never load", "No bar, no pictures from the internet.")}
            </div>
            <p>"Trusted senders"</p>
            {move || {
                let trusted = draft.with(|d| d.pictures.trusted.clone());
                if trusted.is_empty() {
                    view! { <p class="gm-note">"None yet. “Always for …” in a message adds its sender here."</p> }.into_any()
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
                                            <button class="gm-btn" on:click=move |_| draft.update(|d| d.pictures.trusted.retain(|a| *a != gone))>"Remove"</button>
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
            <p>"Click a key, then press the one you want. Arrow keys and Delete always work too."</p>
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
                                    {move || clashes.with(|c| c.contains(&action)).then(|| view! { <small class="gm-clash">"Same key as another action; that one wins."</small> })}
                                </span>
                                <button
                                    class="gm-keycap"
                                    class=("is-capturing", move || capturing.get() == Some(action))
                                    on:click=move |_| capturing.set(Some(action))
                                >
                                    {move || if capturing.get() == Some(action) { "Press a key".to_string() } else { key() }}
                                </button>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
            <div class="gm-row-actions">
                <button class="gm-link" on:click=move |_| draft.update(|d| d.keys.clear())>"Reset to defaults"</button>
                <button class="gm-link" on:click=move |_| { cancel(); tour.set(Some(0)) }>"Show the tour"</button>
            </div>
        }
    };

    view! {
        <div class="gm-sheet-backdrop" on:click=move |_| cancel()></div>
        <section class="gm-sheet gm-card gm-glass" role="dialog" aria-modal="true" aria-label="Settings">
            <h2>"Settings"</h2>
            <nav class="gm-tabs" role="tablist">
                {TABS
                    .iter()
                    .map(|(t, label)| {
                        let t = *t;
                        view! {
                            <button role="tab" aria-selected=move || (tab.get() == t).to_string() on:click=move |_| tab.set(t)>
                                {*label}
                            </button>
                        }
                    })
                    .collect_view()}
            </nav>
            <div class="gm-sheet__body">
                {move || match tab.get() {
                    Tab::Account => account().into_any(),
                    Tab::Look => look().into_any(),
                    Tab::Reading => reading().into_any(),
                    Tab::Pictures => pictures().into_any(),
                    Tab::Keys => shortcuts().into_any(),
                }}
            </div>
            {move || error.get().map(|e| view! { <p class="gm-probe is-error" role="alert">{e}</p> })}
            <div class="gm-card__actions">
                <button class="gm-btn" on:click=move |_| cancel()>"Cancel"</button>
                <button class="gm-btn gm-btn--primary" disabled=move || saving.get() on:click=move |_| save()>"Save"</button>
            </div>
        </section>
    }
    .into_any()
}
