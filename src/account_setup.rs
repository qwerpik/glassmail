//! Shared account form for first run and adding an account from Settings.

use leptos::{ev, prelude::*, task::spawn_local};

use crate::{
    api::{self, Account, Protocol, Security, SetupFailure, SetupProgress, SignInProvider, Smtp},
    i18n::t,
};

pub(crate) type ConnectedAccount = (Account, String);

#[component]
pub fn AccountSetup(
    on_connected: Callback<ConnectedAccount>,
    #[prop(optional)] on_back: Option<Callback<()>>,
    #[prop(optional)] blocked: Option<RwSignal<bool>>,
    #[prop(optional)] pending: Option<RwSignal<bool>>,
) -> impl IntoView {
    let address = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let advanced = RwSignal::new(false);
    let status = RwSignal::new(None::<SetupProgress>);
    let issue = RwSignal::new(None::<SetupFailure>);
    let detail = RwSignal::new(None::<String>);
    let host = RwSignal::new(String::new());
    let host_edited = RwSignal::new(false);
    let port = RwSignal::new("993".to_string());
    let security = RwSignal::new(Security::Tls);
    let protocol = RwSignal::new(Protocol::Imap);
    let username = RwSignal::new(String::new());
    let smtp = RwSignal::new(Smtp::default());
    let smtp_port = RwSignal::new("465".to_string());

    let clear = move || {
        issue.set(None);
        detail.set(None);
    };
    let busy = move || status.with(Option::is_some) || blocked.is_some_and(|s| s.get());
    let fields = move || {
        view! {
            <div class="gm-fields">
                <label class="gm-field">
                    <span>{t("Protocol")}</span>
                    <select on:change=move |ev| {
                        let p = if event_target_value(&ev) == "pop3" { Protocol::Pop3 } else { Protocol::Imap };
                        protocol.set(p);
                        port.set(default_port(p, security.get_untracked()).to_string());
                        if !host_edited.get_untracked() {
                            host.set(guess_host(&address.get_untracked(), p));
                        }
                    }>
                        <option value="imap" prop:selected=move || protocol.get() == Protocol::Imap>{t("IMAP")}</option>
                        <option value="pop3" prop:selected=move || protocol.get() == Protocol::Pop3>{t("POP3")}</option>
                    </select>
                </label>
                <label class="gm-field">
                    <span>{t("User name")}</span>
                    <input placeholder=move || address.get() prop:value=move || username.get()
                        on:input=move |ev| username.set(event_target_value(&ev)) />
                </label>
            </div>
            <div class="gm-fields gm-fields--3">
                <label class="gm-field">
                    <span>{t("Incoming server")}</span>
                    <input required prop:value=move || host.get() on:input=move |ev| {
                        host_edited.set(true);
                        host.set(event_target_value(&ev));
                    } />
                </label>
                <label class="gm-field">
                    <span>{t("Security")}</span>
                    <select on:change=move |ev| {
                        let s = read_security(&ev);
                        security.set(s);
                        port.set(default_port(protocol.get_untracked(), s).to_string());
                    }>
                        <option value="tls" prop:selected=move || security.get() == Security::Tls>{t("TLS")}</option>
                        <option value="starttls" prop:selected=move || security.get() == Security::Starttls>{t("STARTTLS")}</option>
                    </select>
                </label>
                <label class="gm-field">
                    <span>{t("Port")}</span>
                    <input type="number" min="1" max="65535" required prop:value=move || port.get()
                        on:input=move |ev| port.set(event_target_value(&ev)) />
                </label>
            </div>
            <div class="gm-fields gm-fields--3">
                <label class="gm-field">
                    <span>{t("Sending server")}</span>
                    <input placeholder=t("Use the usual sending server") prop:value=move || smtp.with(|s| s.host.clone())
                        on:input=move |ev| smtp.update(|s| s.host = event_target_value(&ev)) />
                </label>
                <label class="gm-field">
                    <span>{t("Security")}</span>
                    <select on:change=move |ev| {
                        let security = read_security(&ev);
                        smtp.update(|s| s.security = security);
                        smtp_port.set(if security == Security::Tls { "465" } else { "587" }.into());
                    }>
                        <option value="tls" prop:selected=move || smtp.with(|s| s.security == Security::Tls)>{t("TLS")}</option>
                        <option value="starttls" prop:selected=move || smtp.with(|s| s.security == Security::Starttls)>{t("STARTTLS")}</option>
                    </select>
                </label>
                <label class="gm-field">
                    <span>{t("Port")}</span>
                    <input type="number" min="1" max="65535" required prop:value=move || smtp_port.get()
                        on:input=move |ev| smtp_port.set(event_target_value(&ev)) />
                </label>
            </div>
            <label class="gm-field">
                <span>{t("Sending user name")}</span>
                <input placeholder=t("Like the incoming one") prop:value=move || smtp.with(|s| s.username.clone())
                    on:input=move |ev| smtp.update(|s| s.username = event_target_value(&ev)) />
            </label>
        }
    };

    let submit = move |ev: ev::SubmitEvent| {
        ev.prevent_default();
        if status.with_untracked(Option::is_some) || blocked.is_some_and(|s| s.get_untracked()) {
            return;
        }
        clear();
        let address = address.get_untracked().trim().to_string();
        let name = name.get_untracked().trim().to_string();
        let password = password.get_untracked();
        let candidate = advanced.get_untracked().then(|| {
            let security = security.get_untracked();
            let protocol = protocol.get_untracked();
            let username = username.get_untracked();
            let mut smtp = smtp.get_untracked();
            smtp.port = smtp_port.get_untracked().parse().unwrap_or(smtp.port);
            smtp.host = smtp.host.trim().to_string();
            smtp.username = smtp.username.trim().to_string();
            Account {
                id: None,
                protocol,
                address: address.clone(),
                name: name.clone(),
                host: host.get_untracked().trim().to_string(),
                port: port
                    .get_untracked()
                    .parse()
                    .unwrap_or_else(|_| default_port(protocol, security)),
                security,
                username: if username.trim().is_empty() {
                    address.clone()
                } else {
                    username.trim().into()
                },
                keep_days: 14,
                sync_to_server: true,
                check_minutes: 5,
                store: String::new(),
                smtp,
                auto_encrypt: None,
            }
        });
        if let Some(pending) = pending {
            pending.set(true);
        }
        status.set(Some(if candidate.is_some() {
            SetupProgress::Checking
        } else {
            SetupProgress::Looking
        }));
        spawn_local(async move {
            let result = if let Some(candidate) = candidate {
                api::test_account(candidate.clone(), Some(password.clone()), None)
                    .await
                    .map(|_| candidate)
                    .map_err(|e| (None, Some(crate::i18n::said(&e))))
            } else {
                api::discover_account(&address, &name, &password, move |progress| {
                    let _ = status.try_update(|s| *s = Some(progress));
                })
                .await
                .map_err(|e| (Some(e), None))
            };
            if status.try_update(|s| *s = None).is_none() {
                return;
            }
            if let Some(pending) = pending {
                pending.set(false);
            }
            match result {
                Ok(account) => on_connected.run((account, password)),
                Err((problem, explanation)) => {
                    issue.set(problem);
                    detail.set(explanation);
                }
            }
        });
    };

    view! {
        <form class="gm-account-setup" on:submit=submit>
            <fieldset disabled=busy on:input=move |_| clear()>
                <label class="gm-field">
                    <span>{t("Email address")}</span>
                    <input type="email" autocomplete="email" required prop:value=move || address.get() on:input=move |ev| {
                        let value = event_target_value(&ev);
                        if !host_edited.get_untracked() {
                            host.set(guess_host(&value, protocol.get_untracked()));
                        }
                        address.set(value);
                    } />
                </label>
                <label class="gm-field">
                    <span>{t("Password")}</span>
                    <input type="password" autocomplete="current-password" required prop:value=move || password.get()
                        on:input=move |ev| password.set(event_target_value(&ev)) />
                </label>
                <label class="gm-field">
                    <span>{t("Your name (optional)")}</span>
                    <input autocomplete="name" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
                </label>
                {move || advanced.get().then(fields)}
            </fieldset>
            {move || status.get().map(|state| view! {
                <p class="gm-probe" role="status">{t(match state {
                    SetupProgress::Looking => "Looking for your mail server…",
                    SetupProgress::Checking => "Checking your password…",
                })}</p>
            })}
            {move || issue.get().map(|problem| view! { <SetupProblem problem /> })}
            {move || detail.get().map(|text| view! { <p class="gm-probe is-error" role="alert">{text}</p> })}
            <div class="gm-card__actions">
                {on_back.map(|back| view! {
                    <button type="button" class="gm-btn" disabled=busy on:click=move |_| back.run(())>{t("Back")}</button>
                })}
                <button type="button" class="gm-link" disabled=busy on:click=move |_| {
                    clear();
                    advanced.update(|a| *a = !*a);
                }>{move || t(if advanced.get() { "Simple setup" } else { "Advanced setup" })}</button>
                <button type="submit" class="gm-btn gm-btn--primary" disabled=busy>{t("Continue")}</button>
            </div>
        </form>
    }
}

#[component]
pub(crate) fn SetupProblem(
    problem: SetupFailure,
    #[prop(optional)] replacing: bool,
) -> impl IntoView {
    let advice = match problem {
        SetupFailure::SignIn(SignInProvider::Google) => Some((
            "https://myaccount.google.com/apppasswords",
            "Turn on 2-Step Verification in your Google account, then create an app password for glassmail.",
            "Paste that password here and try again.",
        )),
        SetupFailure::SignIn(SignInProvider::Apple) => Some((
            "https://account.apple.com/",
            "Open Sign-In and Security in your Apple Account and create an app-specific password.",
            "Paste that password here and try again.",
        )),
        SetupFailure::SignIn(SignInProvider::Yahoo) => Some((
            "https://login.yahoo.com/account/security",
            "Open Account Security in Yahoo and choose Create app password.",
            "Paste that password here and try again.",
        )),
        SetupFailure::SignIn(SignInProvider::Microsoft) => Some((
            "https://account.microsoft.com/security",
            "If Microsoft offers app passwords for your account, turn on two-step verification, create an app password and paste it here.",
            "If that fails, your account may require Microsoft sign-in, which glassmail can’t use yet.",
        )),
        _ => None,
    };
    let message = match problem {
        SetupFailure::Address => "Check your email address and try again.",
        SetupFailure::Password | SetupFailure::SignIn(_) => "That password didn’t work",
        SetupFailure::Server if replacing => {
            "glassmail couldn’t connect to your mail server. Try again in a moment."
        }
        SetupFailure::Server => {
            "glassmail couldn’t find your mail server. Ask your provider for its settings, or use Advanced setup."
        }
        SetupFailure::Proton => {
            "To use Proton Mail with glassmail, set up Proton Mail Bridge first, then use Advanced setup."
        }
    };
    view! {
        <div class="gm-probe is-error" role="alert">
            <p>{t(message)}</p>
            {advice.map(|(url, first, second)| view! {
                <p>{t(first)} " " {t(second)}</p>
                <a class="gm-link" href=url on:click=move |ev: ev::MouseEvent| {
                    ev.prevent_default();
                    spawn_local(async move { let _ = api::open_link(url.to_string()).await; });
                }>{t("Open password settings")}</a>
            })}
            {(problem == SetupFailure::Proton).then(|| view! {
                <button type="button" class="gm-link" on:click=move |_| {
                    spawn_local(async { let _ = api::open_link("https://proton.me/mail/bridge".into()).await; });
                }>{t("Get Proton Mail Bridge")}</button>
            })}
        </div>
    }
}

fn read_security(ev: &ev::Event) -> Security {
    if event_target_value(ev) == "starttls" {
        Security::Starttls
    } else {
        Security::Tls
    }
}

/// A likely server for the editable advanced form.
pub fn guess_host(address: &str, protocol: Protocol) -> String {
    let domain = address
        .rsplit_once('@')
        .map(|(_, d)| d.trim().to_lowercase())
        .unwrap_or_default();
    let imap = protocol == Protocol::Imap;
    match domain.as_str() {
        "" => String::new(),
        "cock.li" | "airmail.cc" | "firemail.cc" => "mail.cock.li".into(),
        "gmail.com" | "googlemail.com" => if imap {
            "imap.gmail.com"
        } else {
            "pop.gmail.com"
        }
        .into(),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => "outlook.office365.com".into(),
        "yahoo.com" => if imap {
            "imap.mail.yahoo.com"
        } else {
            "pop.mail.yahoo.com"
        }
        .into(),
        "gmx.com" | "gmx.net" | "gmx.de" => {
            if imap { "imap.gmx.com" } else { "pop.gmx.com" }.into()
        }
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
