//! First run: connect an account (or take over one Evolution already has),
//! bring old mail over, pick the look. Shown until a setup is saved.

use std::collections::HashSet;

use leptos::{ev, prelude::*, task::spawn_local};

use crate::i18n::{t, tf};
use crate::api::{self, Account, Detected, Protocol, Security, SetupRequest, Smtp, Theme};

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Welcome,
    Account,
    Manual,
    Folder,
    Import,
    Look,
    Saving,
    Done,
}

#[derive(Clone, PartialEq)]
enum Probe {
    Idle,
    Testing,
    Ok(String),
    Failed(String),
}

#[component]
pub fn Onboarding(
    detected: Detected,
    theme: RwSignal<Theme>,
    desktop_palette: Memo<bool>,
    #[prop(into)] on_done: Callback<()>,
) -> impl IntoView {
    let step = RwSignal::new(Step::Welcome);
    let found = detected.accounts.iter().find(|a| a.has_password).cloned();
    let stores = detected.stores.clone();

    // What setup will save.
    let account = RwSignal::new(None::<Account>);
    let evolution = RwSignal::new(None::<String>);
    let password = RwSignal::new(String::new());
    let folder_path = RwSignal::new(String::new());
    let chosen = RwSignal::new(stores.iter().map(|s| s.id.clone()).collect::<HashSet<_>>());
    let stop_evolution = RwSignal::new(true);
    let probe = RwSignal::new(Probe::Idle);
    let outcome = RwSignal::new(None::<Result<api::Imported, String>>);

    // The manual form.
    let address = RwSignal::new(String::new());
    let host = RwSignal::new(String::new());
    let port = RwSignal::new(String::from("995"));
    let security = RwSignal::new(Security::Tls);
    let protocol = RwSignal::new(Protocol::Pop3);
    let username = RwSignal::new(String::new());
    let host_edited = RwSignal::new(false);

    let test = move |candidate: Account, typed: Option<String>, source: Option<String>| {
        probe.set(Probe::Testing);
        spawn_local(async move {
            match api::test_account(candidate.clone(), typed, source.clone()).await {
                Ok(message) => {
                    account.set(Some(candidate));
                    evolution.set(source);
                    probe.set(Probe::Ok(message));
                }
                Err(e) => probe.set(Probe::Failed(crate::i18n::said(&e))),
            }
        });
    };
    let manual_account = move || Account {
        id: None,
        protocol: protocol.get_untracked(),
        address: address.get_untracked().trim().to_string(),
        name: String::new(),
        host: host.get_untracked().trim().to_string(),
        port: port.get_untracked().trim().parse().unwrap_or(995),
        security: security.get_untracked(),
        username: {
            let u = username.get_untracked();
            if u.trim().is_empty() { address.get_untracked().trim().to_string() } else { u.trim().to_string() }
        },
        keep_days: 14,
        sync_to_server: true,
        check_minutes: 5,
        store: String::new(),
        smtp: Smtp::default(),
    };
    let finish = move || {
        step.set(Step::Saving);
        let request = SetupRequest {
            account: account.get_untracked(),
            password: Some(password.get_untracked()).filter(|p| !p.is_empty()),
            evolution: evolution.get_untracked(),
            maildir: account.get_untracked().is_none().then(|| folder_path.get_untracked()),
            import: chosen.get_untracked().into_iter().collect(),
            stop_evolution: evolution.get_untracked().is_some() && stop_evolution.get_untracked(),
            theme: theme.get_untracked(),
        };
        spawn_local(async move {
            outcome.set(Some(api::finish_setup(request).await));
            step.set(Step::Done);
        });
    };
    // Enter moves on, as in a form; 1, 2, 3 pick a look.
    let enter_found = found.clone();
    let enter_listener = window_event_listener(ev::keydown, move |e| {
        let key = e.key();
        let ok = matches!(probe.get_untracked(), Probe::Ok(_));
        match (step.get_untracked(), key.as_str()) {
            (Step::Welcome, "Enter") => step.set(Step::Account),
            (Step::Account | Step::Manual, "Enter") if ok => step.set(Step::Import),
            (Step::Account, "Enter") if probe.get_untracked() != Probe::Testing => {
                if let Some(f) = &enter_found {
                    test(f.account.clone(), None, Some(f.source.clone()));
                }
            }
            (Step::Manual, "Enter")
                if probe.get_untracked() != Probe::Testing
                    && address.with_untracked(|a| a.contains('@'))
                    && !password.with_untracked(String::is_empty) =>
            {
                test(manual_account(), Some(password.get_untracked()), None)
            }
            (Step::Folder, "Enter") if !folder_path.with_untracked(|p| p.trim().is_empty()) => step.set(Step::Look),
            (Step::Import, "Enter") => step.set(Step::Look),
            (Step::Look, "Enter") => finish(),
            (Step::Look, "1") => theme.set(Theme::Desktop),
            (Step::Look, "2") => theme.set(Theme::Light),
            (Step::Look, "3") => theme.set(Theme::Dark),
            (Step::Done, "Enter") if matches!(outcome.get_untracked(), Some(Ok(_))) => on_done.run(()),
            _ => return,
        }
        e.prevent_default();
    });
    // Without this, Enter on the mail window would still "finish" setup.
    on_cleanup(move || enter_listener.remove());

    let steps_total = move || if account.get().is_some() || step.get() == Step::Import { 3 } else { 2 };

    let probe_line = move || {
        let (class, text) = match probe.get() {
            Probe::Idle => return None,
            Probe::Testing => ("gm-probe", t("Connecting…").to_string()),
            Probe::Ok(m) => ("gm-probe is-ok", m),
            Probe::Failed(e) => ("gm-probe is-error", e),
        };
        Some(view! { <p class=class role="status">{text}</p> })
    };

    let welcome = move || {
        view! {
            <span class="gm-logo" aria-hidden="true" inner_html=crate::icons::svg("inbox")></span>
            <h1 class="gm-wordmark">"glassmail"</h1>
            <div class="gm-chips" aria-hidden="true">
                <span class="gm-chip" data-hue="0"><span class="gm-ico" inner_html=crate::icons::svg("inbox")></span>{t("POP3 and IMAP")}</span>
                <span class="gm-chip" data-hue="5"><span class="gm-ico" inner_html=crate::icons::svg("palette")></span>{t("Your theme’s colours")}</span>
                <span class="gm-chip" data-hue="1"><span class="gm-ico" inner_html=crate::icons::svg("bolt")></span>{t("Search everything")}</span>
            </div>
            <p>{t("Three short steps: your account, your old mail, and the look.")}</p>
            <div class="gm-card__actions">
                <button class="gm-btn gm-btn--primary" on:click=move |_| step.set(Step::Account)>{t("Get started")}</button>
            </div>
        }
    };

    let choose_account = {
        let found = found.clone();
        move || {
            let found = found.clone();
            view! {
                <p class="gm-step">{move || tf("Step {} of {}", &[&1, &steps_total()])}</p>
                <h2>{t("Your mail account")}</h2>
                {match found {
                    Some(f) => {
                        let text = tf("Set up in {}: {}, POP over {}, password from your keyring", &[&f.app, &f.account.host, &if f.account.security == Security::Tls { "TLS" } else { "STARTTLS" }]);
                        let address = f.account.address.clone();
                        let pick = move |_| test(f.account.clone(), None, Some(f.source.clone()));
                        view! {
                            <button class="gm-choice" class=("is-chosen", move || matches!(probe.get(), Probe::Ok(_))) on:click=pick>
                                <span class="gm-choice__title">{address}</span>
                                <span class="gm-choice__text">{text}</span>
                            </button>
                        }
                        .into_any()
                    }
                    None => view! { <p>{t("No account was found in other mail apps. Add yours below.")}</p> }.into_any(),
                }}
                {probe_line}
                <button class="gm-link" on:click=move |_| { probe.set(Probe::Idle); step.set(Step::Manual) }>{t("Use a different account")}</button>
                <button class="gm-link" on:click=move |_| { account.set(None); step.set(Step::Folder) }>{t("Only read an existing mail folder")}</button>
                <div class="gm-card__actions">
                    <button class="gm-btn" on:click=move |_| step.set(Step::Welcome)>{t("Back")}</button>
                    <button
                        class="gm-btn gm-btn--primary"
                        disabled=move || !matches!(probe.get(), Probe::Ok(_))
                        on:click=move |_| step.set(Step::Import)
                    >
                        {t("Continue")}
                    </button>
                </div>
            }
        }
    };

    let manual = move || {
        let on_address = move |ev| {
            let value = event_target_value(&ev);
            if !host_edited.get_untracked() {
                host.set(guess_host(&value, protocol.get_untracked()));
            }
            address.set(value);
        };
        let gmail = move || address.with(|a| a.to_lowercase().ends_with("@gmail.com") || a.to_lowercase().ends_with("@googlemail.com"));
        view! {
            <p class="gm-step">{tf("Step {} of {}", &[&1, &3])}</p>
            <h2>{t("Add an account")}</h2>
            <label class="gm-field">
                <span>{t("Email address")}</span>
                <input type="email" autocomplete="email" prop:value=move || address.get() on:input=on_address />
            </label>
            <label class="gm-field">
                <span>{t("Password")}</span>
                <input type="password" prop:value=move || password.get() on:input=move |ev| password.set(event_target_value(&ev)) />
            </label>
            {move || gmail().then(|| view! {
                <p class="gm-note">
                    {t("Gmail: pick IMAP below and use an app password (Google Account, Security, App passwords). ")}
                    {t("Or forward your Gmail to another address and add that one here")}
                </p>
            })}
            <label class="gm-field">
                <span>{t("Protocol")}</span>
                <select on:change=move |ev| {
                    let p = if event_target_value(&ev) == "imap" { Protocol::Imap } else { Protocol::Pop3 };
                    protocol.set(p);
                    port.set(default_port(p, security.get_untracked()).to_string());
                    if !host_edited.get_untracked() {
                        host.set(guess_host(&address.get_untracked(), p));
                    }
                    probe.set(Probe::Idle);
                }>
                    <option value="pop3" selected=move || protocol.get() == Protocol::Pop3>{t("POP3: download, then remove from the server after 14 days")}</option>
                    <option value="imap" selected=move || protocol.get() == Protocol::Imap>{t("IMAP: keep mail in sync")}</option>
                </select>
            </label>
            <div class="gm-fields">
                <label class="gm-field">
                    <span>{t("Incoming server")}</span>
                    <input prop:value=move || host.get() on:input=move |ev| { host_edited.set(true); host.set(event_target_value(&ev)) } />
                </label>
                <label class="gm-field">
                    <span>{t("Port")}</span>
                    <input inputmode="numeric" prop:value=move || port.get() on:input=move |ev| port.set(event_target_value(&ev)) />
                </label>
            </div>
            <div class="gm-fields">
                <label class="gm-field">
                    <span>{t("User name")}</span>
                    <input placeholder=move || address.get() prop:value=move || username.get() on:input=move |ev| username.set(event_target_value(&ev)) />
                </label>
                <label class="gm-field">
                    <span>{t("Security")}</span>
                    <select on:change=move |ev| {
                        let s = if event_target_value(&ev) == "starttls" { Security::Starttls } else { Security::Tls };
                        security.set(s);
                        port.set(default_port(protocol.get_untracked(), s).to_string());
                    }>
                        <option value="tls" selected=move || security.get() == Security::Tls>"TLS"</option>
                        <option value="starttls" selected=move || security.get() == Security::Starttls>"STARTTLS"</option>
                    </select>
                </label>
            </div>
            {probe_line}
            <div class="gm-card__actions">
                <button class="gm-btn" on:click=move |_| { probe.set(Probe::Idle); step.set(Step::Account) }>{t("Back")}</button>
                <button
                    class="gm-btn"
                    disabled=move || address.with(|a| !a.contains('@')) || password.with(String::is_empty) || probe.get() == Probe::Testing
                    on:click=move |_| test(manual_account(), Some(password.get_untracked()), None)
                >
                    {t("Check connection")}
                </button>
                <button
                    class="gm-btn gm-btn--primary"
                    disabled=move || !matches!(probe.get(), Probe::Ok(_))
                    on:click=move |_| step.set(Step::Import)
                >
                    {t("Continue")}
                </button>
            </div>
        }
    };

    let folder = move || {
        view! {
            <p class="gm-step">{tf("Step {} of {}", &[&1, &2])}</p>
            <h2>{t("Read a mail folder")}</h2>
            <p>{t("glassmail reads a Maildir folder another app fills, without fetching mail itself. Messages you open are marked read there too.")}</p>
            <label class="gm-field">
                <span>{t("Maildir folder")}</span>
                <input placeholder="~/Mail/Inbox" prop:value=move || folder_path.get() on:input=move |ev| folder_path.set(event_target_value(&ev)) />
            </label>
            <div class="gm-card__actions">
                <button class="gm-btn" on:click=move |_| step.set(Step::Account)>{t("Back")}</button>
                <button
                    class="gm-btn gm-btn--primary"
                    disabled=move || folder_path.with(|p| p.trim().is_empty())
                    on:click=move |_| step.set(Step::Look)
                >
                    {t("Continue")}
                </button>
            </div>
        }
    };

    let import = {
        let stores = stores.clone();
        move || {
            let address = account.get().map(|a| a.address).unwrap_or_default();
            let from_evolution = evolution.get().is_some();
            view! {
                <p class="gm-step">{tf("Step {} of {}", &[&2, &3])}</p>
                <h2>{t("Bring your mail")}</h2>
                <p>{t("Copy what other apps already downloaded. A message that’s there twice is copied once.")}</p>
                {if stores.is_empty() {
                    view! { <p class="gm-note">{t("No mail from other apps was found. New mail starts arriving after setup.")}</p> }.into_any()
                } else {
                    stores
                        .iter()
                        .map(|s| {
                            let id = s.id.clone();
                            let checked = { let id = id.clone(); move || chosen.with(|c| c.contains(&id)) };
                            let toggle = move |_| chosen.update(|c| if !c.remove(&id) { c.insert(id.clone()); });
                            view! {
                                <label class="gm-check">
                                    <input type="checkbox" prop:checked=checked on:change=toggle />
                                    <span>{s.label.clone()}<small>{count(s.messages, "message")}</small></span>
                                </label>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
                {from_evolution.then(|| view! {
                    <label class="gm-check">
                        <input type="checkbox" prop:checked=move || stop_evolution.get() on:change=move |_| stop_evolution.update(|s| *s = !*s) />
                        <span>
                            {tf("Stop Evolution from checking {}", &[&address])}
                            <small>{t("Otherwise both apps download the same mail. You can turn it back on in Evolution.")}</small>
                        </span>
                    </label>
                })}
                <div class="gm-card__actions">
                    <button class="gm-btn" on:click=move |_| step.set(Step::Account)>{t("Back")}</button>
                    <button class="gm-btn gm-btn--primary" on:click=move |_| step.set(Step::Look)>{t("Continue")}</button>
                </div>
            }
        }
    };

    let look = move || {
        let option = move |value: Theme, title: &'static str, text: String| {
            view! {
                <button
                    class="gm-choice"
                    role="radio"
                    aria-checked=move || (theme.get() == value).to_string()
                    on:click=move |_| theme.set(value)
                >
                    <span class="gm-choice__title">{title}</span>
                    <span class="gm-choice__text">{text}</span>
                </button>
            }
        };
        let desktop_text = if desktop_palette.get() { t("Your theme’s colours, light or dark as it is") } else { t("Light or dark, as your desktop is") };
        view! {
            <p class="gm-step">{move || tf("Step {} of {}", &[&steps_total(), &steps_total()])}</p>
            <h2>{t("Pick a look")}</h2>
            <div class="gm-looks" role="radiogroup" aria-label=t("Look")>
                {option(Theme::Desktop, t("Like my desktop"), desktop_text.into())}
                {option(Theme::Light, t("Light"), t("Always light, in the same colours").into())}
                {option(Theme::Dark, t("Dark"), t("Always dark, in the same colours").into())}
            </div>
            <div class="gm-preview" aria-hidden="true">
                <div class="gm-row is-unread" aria-selected="true">
                    {crate::app::avatar("Marta Kowalska")}
                    <span class="gm-row__from">"Marta Kowalska"</span><span class="gm-row__date">"14:32"</span>
                    <span class="gm-row__subject">{t("Dinner on Friday?")}</span>
                    <span class="gm-row__snippet">{t("Are we still on for Friday? I booked the table for seven.")}</span>
                </div>
                <div class="gm-row">
                    {crate::app::avatar("Studio Lumen")}
                    <span class="gm-row__from">"Studio Lumen"</span><span class="gm-row__date">{t("Yesterday")}</span>
                    <span class="gm-row__subject">{t("Your prints are ready")}</span>
                    <span class="gm-row__snippet">{t("Twelve prints on matte paper, ready for pickup.")}</span>
                </div>
            </div>
            <div class="gm-card__actions">
                <button class="gm-btn" on:click=move |_| step.set(if account.get_untracked().is_some() { Step::Import } else { Step::Folder })>{t("Back")}</button>
                <button class="gm-btn gm-btn--primary" on:click=move |_| finish()>{t("Finish setup")}</button>
            </div>
        }
    };

    let saving = move || {
        view! {
            <h2>{t("Setting up")}</h2>
            <p>{move || if account.get().is_some() { t("Copying your mail. This takes a moment the first time.") } else { t("Saving your settings…") }}</p>
        }
    };

    let done = move || {
        let (title, text, ok) = match outcome.get() {
            Some(Ok(r)) if account.get_untracked().is_some() => (
                t("All set"),
                tf(
                    "{} copied.{} New mail arrives every 5 minutes, with a notification.",
                    &[
                        &count(r.added, "message"),
                        &if r.skipped > 0 { tf(" {} skipped because they were already there.", &[&count(r.skipped, "copy")]) } else { String::new() },
                    ],
                ),
                true,
            ),
            Some(Ok(_)) => (t("All set"), tf("glassmail reads {}.", &[&folder_path.get_untracked()]), true),
            Some(Err(e)) => (t("Setup didn’t finish"), crate::i18n::said(&e), false),
            None => (t("Setting up"), String::new(), false),
        };
        view! {
            <h2>{title}</h2>
            <p>{text}</p>
            <div class="gm-card__actions">
                {if ok {
                    view! { <button class="gm-btn gm-btn--primary" on:click=move |_| on_done.run(())>{t("Open my inbox")}</button> }.into_any()
                } else {
                    view! { <button class="gm-btn" on:click=move |_| step.set(Step::Look)>{t("Back")}</button> }.into_any()
                }}
            </div>
        }
    };

    view! {
        <div class="gm-onboard">
            <div class="gm-blobs" aria-hidden="true"><span></span><span></span><span></span><span></span></div>
            <section class="gm-card" aria-live="polite">
                {move || match step.get() {
                    Step::Welcome => welcome().into_any(),
                    Step::Account => choose_account().into_any(),
                    Step::Manual => manual().into_any(),
                    Step::Folder => folder().into_any(),
                    Step::Import => import().into_any(),
                    Step::Look => look().into_any(),
                    Step::Saving => saving().into_any(),
                    Step::Done => done().into_any(),
                }}
            </section>
        </div>
    }
}

/// A likely server for an address; the form lets people change it.
pub fn guess_host(address: &str, protocol: Protocol) -> String {
    let domain = address.rsplit_once('@').map(|(_, d)| d.trim().to_lowercase()).unwrap_or_default();
    let imap = protocol == Protocol::Imap;
    match domain.as_str() {
        "" => String::new(),
        "cock.li" | "airmail.cc" | "firemail.cc" => "mail.cock.li".into(),
        "gmail.com" | "googlemail.com" => if imap { "imap.gmail.com" } else { "pop.gmail.com" }.into(),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => "outlook.office365.com".into(),
        "yahoo.com" => if imap { "imap.mail.yahoo.com" } else { "pop.mail.yahoo.com" }.into(),
        "gmx.com" | "gmx.net" | "gmx.de" => if imap { "imap.gmx.com" } else { "pop.gmx.com" }.into(),
        d => format!("{}.{d}", if imap { "imap" } else { "pop" }),
    }
}

pub fn default_port(protocol: Protocol, security: Security) -> u16 {
    match (protocol, security) {
        (Protocol::Pop3, Security::Tls) => 995,
        (Protocol::Pop3, Security::Starttls) => 110,
        (Protocol::Imap, Security::Tls) => 993,
        (Protocol::Imap, Security::Starttls) => 143,
    }
}

fn count(n: usize, word: &str) -> String {
    match (crate::i18n::polish(), n, word) {
        (true, ..) => crate::i18n::count(n, word),
        (false, n, "copy") if n != 1 => format!("{n} copies"),
        (false, n, w) => crate::i18n::count(n, w),
    }
}
