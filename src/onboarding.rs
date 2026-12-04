//! First run: connect an account (or take over one Evolution already has),
//! and optionally bring old mail over. Shown until setup is saved.

use std::collections::HashSet;

use leptos::{ev, prelude::*, task::spawn_local};

use crate::account_setup::{AccountSetup, ConnectedAccount, SetupProblem};
use crate::api::{self, Account, Detected, SetupFailure, SetupRequest, Theme};
use crate::i18n::{t, tf};

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Account,
    Folder,
    Import,
    Saving,
    Done,
}

#[component]
pub fn Onboarding(
    detected: Detected,
    theme: RwSignal<Theme>,
    #[prop(into)] on_done: Callback<()>,
) -> impl IntoView {
    let step = RwSignal::new(Step::Account);
    let found = detected.accounts.iter().find(|a| a.has_password).cloned();
    let stores = detected.stores.clone();

    // What setup will save.
    let account = RwSignal::new(None::<Account>);
    let evolution = RwSignal::new(None::<String>);
    let password = RwSignal::new(String::new());
    let folder_path = RwSignal::new(String::new());
    let chosen = RwSignal::new(stores.iter().map(|s| s.id.clone()).collect::<HashSet<_>>());
    let stop_evolution = RwSignal::new(true);
    let taking_over = RwSignal::new(false);
    let checking = RwSignal::new(false);
    let takeover_issue = RwSignal::new(None::<SetupFailure>);
    let outcome = RwSignal::new(None::<Result<api::Imported, String>>);
    let has_stores = !stores.is_empty();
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
    let connected = Callback::new(move |(candidate, typed): ConnectedAccount| {
        account.set(Some(candidate));
        evolution.set(None);
        password.set(typed);
        if has_stores {
            step.set(Step::Import);
        } else {
            finish();
        }
    });

    let choose_account = move || {
        view! {
            <h2>{t("Add an account")}</h2>
            <AccountSetup on_connected=connected blocked=taking_over pending=checking />
            {found.clone().map(|f| {
                let label = tf("Use {} from {}", &[&f.account.address, &f.app]);
                view! {
                    <button class="gm-link" disabled=move || taking_over.get() || checking.get() on:click=move |_| {
                        let f = f.clone();
                        takeover_issue.set(None);
                        taking_over.set(true);
                        spawn_local(async move {
                            let tested = api::test_account(f.account.clone(), None, Some(f.source.clone())).await;
                            taking_over.set(false);
                            match tested {
                                Ok(_) => {
                                    account.set(Some(f.account));
                                    evolution.set(Some(f.source));
                                    password.set(String::new());
                                    step.set(Step::Import);
                                }
                                Err(e) => takeover_issue.set(Some(if e.contains("didn’t accept the password") || e.contains("didn't accept the password") {
                                    SetupFailure::Password
                                } else {
                                    SetupFailure::Server
                                })),
                            }
                        });
                    }>{label}</button>
                }
            })}
            {move || taking_over.get().then(|| view! { <p class="gm-probe" role="status">{t("Checking your password…")}</p> })}
            {move || takeover_issue.get().map(|problem| view! { <SetupProblem problem /> })}
            <button class="gm-link" disabled=move || taking_over.get() || checking.get() on:click=move |_| {
                account.set(None);
                evolution.set(None);
                password.set(String::new());
                step.set(Step::Folder);
            }>{t("Open mail saved on this device")}</button>
        }
    };

    let folder = move || {
        view! {
            <h2>{t("Open mail saved on this device")}</h2>
            <form class="gm-account-setup" on:submit=move |ev: ev::SubmitEvent| {
                ev.prevent_default();
                if !folder_path.with_untracked(|p| p.trim().is_empty()) {
                    finish();
                }
            }>
                <label class="gm-field">
                    <span>{t("Maildir folder")}</span>
                    <input required placeholder="~/Mail/Inbox" prop:value=move || folder_path.get()
                        on:input=move |ev| folder_path.set(event_target_value(&ev)) />
                </label>
                <div class="gm-card__actions">
                    <button type="button" class="gm-btn" on:click=move |_| step.set(Step::Account)>{t("Back")}</button>
                    <button type="submit" class="gm-btn gm-btn--primary"
                        disabled=move || folder_path.with(|p| p.trim().is_empty())>{t("Continue")}</button>
                </div>
            </form>
        }
    };

    let import = {
        let stores = stores.clone();
        move || {
            let address = account.get().map(|a| a.address).unwrap_or_default();
            let from_evolution = evolution.get().is_some();
            view! {
                <h2>{t("Bring your old mail")}</h2>
                {if stores.is_empty() {
                    view! { <p class="gm-note">{t("There’s no old mail to copy.")}</p> }.into_any()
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
                    <button class="gm-btn gm-btn--primary" on:click=move |_| finish()>{t("Finish setup")}</button>
                </div>
            }
        }
    };

    let saving = move || {
        view! {
            <h2>{t("Setting up")}</h2>
            <p>{move || if account.get().is_some() && chosen.with(|c| !c.is_empty()) {
                t("Copying your old mail…")
            } else {
                t("Saving your settings…")
            }}</p>
        }
    };

    let done = move || {
        let (title, text, ok) = match outcome.get() {
            Some(Ok(r)) if account.get_untracked().is_some() && r.added + r.skipped > 0 => (
                t("All set"),
                tf(
                    "{} copied.{}",
                    &[
                        &count(r.added, "message"),
                        &if r.skipped > 0 { tf(" {} skipped because they were already there.", &[&count(r.skipped, "copy")]) } else { String::new() },
                    ],
                ),
                true,
            ),
            Some(Ok(_)) if account.with_untracked(Option::is_some) => (t("All set"), t("Your inbox is ready.").into(), true),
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
                    view! {
                        <button class="gm-btn" on:click=move |_| step.set(if account.with_untracked(Option::is_some) { Step::Account } else { Step::Folder })>{t("Back")}</button>
                        <button class="gm-btn gm-btn--primary" on:click=move |_| finish()>{t("Try again")}</button>
                    }.into_any()
                }}
            </div>
        }
    };

    view! {
        <div class="gm-onboard">
            <div class="gm-blobs" aria-hidden="true"><span></span><span></span><span></span><span></span></div>
            <section class="gm-card" aria-live="polite">
                {move || match step.get() {
                    Step::Account => choose_account().into_any(),
                    Step::Folder => folder().into_any(),
                    Step::Import => import().into_any(),
                    Step::Saving => saving().into_any(),
                    Step::Done => done().into_any(),
                }}
            </section>
        </div>
    }
}

fn count(n: usize, word: &str) -> String {
    match (crate::i18n::polish(), n, word) {
        (true, ..) => crate::i18n::count(n, word),
        (false, n, "copy") if n != 1 => format!("{n} copies"),
        (false, n, w) => crate::i18n::count(n, w),
    }
}
