//! Writing a message: a sheet over the reading pane. What you type is kept in
//! Drafts a moment after you stop; Esc closes (keeping the draft), Ctrl+Enter
//! sends. Files come from the picker or are dropped on the window.

use std::time::Duration;

use leptos::{ev, html, prelude::*, task::spawn_local};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::PopStateEvent;

use crate::i18n::{said, t, tf};
use crate::api::{self, Contact, Draft, FileInfo};
use crate::{icons, suggest};

/// How long after the last keystroke the draft is saved.
const AUTOSAVE: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq)]
enum Exit {
    Send,
    Keep,
    Discard,
}

#[component]
pub fn Compose(
    start: Draft,
    /// Addresses it can go out from.
    accounts: Vec<String>,
    /// Files dropped on the window while this is open.
    dropped: RwSignal<Vec<String>>,
    /// Incremented when Android Back leaves the compose history entry.
    back: RwSignal<u32>,
    /// Called once it's closed, with what to tell (Sent, Saved to Drafts…).
    on_close: Callback<Option<String>>,
) -> impl IntoView {
    let title = match (&start.origin, &start.saved) {
        (Some(o), _) if o.flag == "P" => t("Forward"),
        (Some(_), _) => t("Reply"),
        (None, Some(_)) => t("Draft"),
        (None, None) => t("New message"),
    };
    let focus_body = !start.to.trim().is_empty();
    let encrypt_choice = StoredValue::new(start.encrypt.then_some(true));
    let draft = RwSignal::new(start);
    let files = RwSignal::new(Vec::<FileInfo>::new());
    let copies = RwSignal::new(draft.with_untracked(|d| !d.cc.is_empty() || !d.bcc.is_empty()));
    let error = RwSignal::new(None::<String>);
    let state = RwSignal::new(String::new());
    let sending = RwSignal::new(false);
    // Edits so far, and how many the saved copy has; a save in flight; closed.
    let edits = StoredValue::new(0u64);
    let saved_edits = StoredValue::new(0u64);
    let in_flight = StoredValue::new(false);
    let after_save = StoredValue::new(None::<Exit>);
    let closed = StoredValue::new(false);
    let to_box = NodeRef::<html::Input>::new();
    let body_box = NodeRef::<html::Textarea>::new();
    // OpenPGP: None until asked; Some(None) when the account has no key;
    // Some(Some(availability)) otherwise. A message can override the account preference.
    let pgp = RwSignal::new(None::<Option<api::EncryptionAvailability>>);
    let asks = StoredValue::new(0u64);
    // Only who it's from and to matters here, not every keystroke.
    let who = Memo::new(move |_| draft.with(|d| (d.account.clone(), recipients(&[&d.to, &d.cc, &d.bcc]))));
    Effect::new(move |_| {
        let (account, people) = who.get();
        let n = asks.get_value() + 1;
        asks.set_value(n);
        set_timeout(
            move || {
                if asks.get_value() != n {
                    return;
                }
                spawn_local(async move {
                    let answer = api::openpgp_missing(&account, people.clone()).await.unwrap_or(None);
                    if asks.get_value() != n {
                        return;
                    }
                    let ready = !people.is_empty() && answer.as_ref().is_some_and(|a| a.missing.is_empty());
                    let automatic = answer.as_ref().is_some_and(|a| a.automatic);
                    draft.update(|d| d.encrypt = ready && encrypt_choice.get_value().unwrap_or(automatic));
                    pgp.set(Some(answer));
                });
            },
            std::time::Duration::from_millis(400),
        );
    });

    spawn_local(async move {
        let paths = draft.with_untracked(|d| d.attachments.clone());
        if !paths.is_empty() {
            files.set(api::file_info(paths).await);
        }
    });
    // After the first paint, when the fields hold their text: the caret goes
    // to the top of a reply (above the quote), or into To for a new message.
    Effect::new(move |_| {
        let (Some(body), Some(to)) = (body_box.get(), to_box.get()) else { return };
        request_animation_frame(move || {
            if focus_body {
                let _ = body.focus();
                let _ = body.set_selection_range(0, 0);
                body.set_scroll_top(0);
            } else {
                let _ = to.focus();
            }
        });
    });

    // Wait for an in-flight save before using the draft's saved location.
    let finish = move |exit| {
        let changed = edits.get_value() != 0;
        let pending = edits.get_value() > saved_edits.get_value();
        let mut d = draft.get_untracked();
        let choice = encrypt_choice.get_value();
        spawn_local(async move {
            let result = match exit {
                Exit::Send => async {
                    // The preview is debounced. Check the recipients of the
                    // actual outgoing message before deciding automatically.
                    d.encrypt = match choice {
                        Some(encrypt) => encrypt,
                        None => {
                            let people = recipients(&[&d.to, &d.cc, &d.bcc]);
                            !people.is_empty()
                                && api::openpgp_missing(&d.account, people).await?
                                    .is_some_and(|a| a.automatic && a.missing.is_empty())
                        }
                    };
                    api::send_draft(d).await.map(|outcome| {
                        if outcome.warnings.is_empty() {
                            Some(t("Sent").into())
                        } else {
                            Some(outcome.warnings.iter().map(|message| said(message)).collect::<Vec<_>>().join("\n"))
                        }
                    })
                }.await,
                Exit::Keep if pending => api::save_draft(d).await.map(|_| Some(t("Saved in Drafts").into())),
                Exit::Keep => Ok(changed.then(|| t("Saved in Drafts").into())),
                Exit::Discard => match d.saved {
                    Some(saved) => api::discard_draft(saved.account.unwrap_or(d.account), saved.id)
                        .await.map(|()| Some(t("Draft deleted").into())),
                    None => Ok(None),
                },
            };
            match result {
                Ok(message) => on_close.run(message),
                Err(e) => {
                    error.set(Some(said(&e)));
                    sending.set(false);
                    closed.set_value(false);
                }
            }
        });
    };
    // One save at a time, so a slow save can't leave a second copy behind.
    let save = move || {
        if in_flight.get_value() {
            return;
        }
        in_flight.set_value(true);
        let n = edits.get_value();
        let d = draft.get_untracked();
        state.set("Saving…".into());
        spawn_local(async move {
            match api::save_draft(d).await {
                Ok(location) => {
                    draft.update(|d| d.saved = Some(location));
                    saved_edits.set_value(n);
                    state.set("Saved in Drafts".into());
                }
                Err(e) => state.set(said(&e)),
            }
            in_flight.set_value(false);
            if let Some(exit) = after_save.get_value() {
                after_save.set_value(None);
                finish(exit);
            }
        });
    };
    let changed = move || {
        let n = edits.get_value() + 1;
        edits.set_value(n);
        state.set(String::new());
        set_timeout(
            move || {
                if edits.get_value() == n && !closed.get_value() {
                    save();
                }
            },
            AUTOSAVE,
        );
    };
    let exit = move |action| {
        if closed.get_value() {
            return;
        }
        closed.set_value(true);
        sending.set(action == Exit::Send);
        error.set(None);
        if in_flight.get_value() {
            after_save.set_value(Some(action));
        } else {
            finish(action);
        }
    };
    let send = move || exit(Exit::Send);
    let close = move || exit(Exit::Keep);
    protect_send_history(sending);
    Effect::new(move |previous: Option<u32>| {
        let serial = back.get();
        if previous.is_some_and(|previous| previous != serial) {
            close();
        }
        serial
    });
    let discard = move || exit(Exit::Discard);

    let add_files = move |more: Vec<FileInfo>| {
        if more.is_empty() {
            return;
        }
        files.update(|f| {
            for file in more {
                if !f.iter().any(|x| x.path == file.path) {
                    f.push(file);
                }
            }
        });
        draft.update(|d| d.attachments = files.with_untracked(|f| f.iter().map(|x| x.path.clone()).collect()));
        changed();
    };
    let attach = move |_| {
        spawn_local(async move {
            match api::pick_files().await {
                Ok(picked) => add_files(picked),
                Err(e) => error.set(Some(crate::i18n::said(&e))),
            }
        });
    };
    Effect::new(move |_| {
        let paths = dropped.get();
        if paths.is_empty() {
            return;
        }
        dropped.set(Vec::new());
        spawn_local(async move { add_files(api::file_info(paths).await) });
    });
    let remove_file = move |path: String| {
        files.update(|f| f.retain(|x| x.path != path));
        draft.update(|d| d.attachments.retain(|p| *p != path));
        changed();
    };

    // Address suggestions: who's in the mail, the field they show under, and the highlighted one.
    let people = RwSignal::new(Vec::<Contact>::new());
    spawn_local(async move { people.set(api::contacts().await) });
    let suggesting = RwSignal::new(None::<&'static str>);
    let picks = RwSignal::new(Vec::<Contact>::new());
    let pick_at = RwSignal::new(0usize);

    let keys = window_event_listener(ev::keydown, move |e| match e.key().as_str() {
        "Escape" => {
            e.prevent_default();
            if suggesting.get_untracked().is_some() {
                suggesting.set(None);
            } else {
                close();
            }
        }
        "Enter" if e.ctrl_key() => {
            e.prevent_default();
            send();
        }
        _ => {}
    });
    on_cleanup(move || keys.remove());

    let field = move |label: &'static str, get: fn(&Draft) -> String, set: fn(&mut Draft, String)| {
        view! {
            <label class="gm-compose__field">
                <span>{label}</span>
                <input
                    autocomplete="off"
                    spellcheck="false"
                    prop:value=draft.with_untracked(get)
                    on:input=move |ev| {
                        draft.update(|d| set(d, event_target_value(&ev)));
                        changed();
                    }
                />
            </label>
        }
    };
    // To, Cc or Bcc: suggests people as you type; arrows pick, Enter or Tab takes one.
    let address = move |which: &'static str, get: fn(&Draft) -> String, set: fn(&mut Draft, String), node: NodeRef<html::Input>| {
        let refresh = move |value: &str| {
            let found = people.with_untracked(|p| suggest::matches(p, value));
            pick_at.set(0);
            suggesting.set((!found.is_empty()).then_some(which));
            picks.set(found);
        };
        let take = move |c: Contact| {
            let value = suggest::accept(&draft.with_untracked(get), &c);
            if let Some(input) = node.get_untracked() {
                input.set_value(&value);
            }
            draft.update(|d| set(d, value));
            changed();
            suggesting.set(None);
        };
        view! {
            <input
                node_ref=node
                autocomplete="off"
                spellcheck="false"
                role="combobox"
                aria-autocomplete="list"
                aria-expanded=move || (suggesting.get() == Some(which)).to_string()
                prop:value=draft.with_untracked(get)
                on:input=move |ev| {
                    let value = event_target_value(&ev);
                    refresh(&value);
                    draft.update(|d| set(d, value));
                    changed();
                }
                on:keydown=move |ev| {
                    if suggesting.get_untracked() != Some(which) {
                        return;
                    }
                    let n = picks.with_untracked(Vec::len).max(1);
                    match ev.key().as_str() {
                        "ArrowDown" => pick_at.update(|i| *i = (*i + 1) % n),
                        "ArrowUp" => pick_at.update(|i| *i = (*i + n - 1) % n),
                        "Enter" | "Tab" if !ev.ctrl_key() => {
                            if let Some(c) = picks.with_untracked(|p| p.get(pick_at.get_untracked()).cloned()) {
                                take(c);
                            }
                        }
                        "Escape" => suggesting.set(None),
                        _ => return,
                    }
                    ev.prevent_default();
                    ev.stop_propagation();
                }
                on:blur=move |_| {
                    if suggesting.get_untracked() == Some(which) {
                        suggesting.set(None);
                    }
                }
            />
            {move || (suggesting.get() == Some(which)).then(|| view! {
                <ul class="gm-suggest" role="listbox" aria-label=t("Suggestions")>
                    {move || picks
                        .get()
                        .into_iter()
                        .enumerate()
                        .map(|(i, c)| {
                            let shown = if c.name.is_empty() { c.address.clone() } else { c.name.clone() };
                            let address = c.address.clone();
                            view! {
                                <li
                                    role="option"
                                    aria-selected=move || (pick_at.get() == i).to_string()
                                    on:mouseenter=move |_| pick_at.set(i)
                                    on:mousedown=move |ev| {
                                        ev.prevent_default();
                                        take(c.clone());
                                    }
                                >
                                    {crate::app::avatar(&shown)}
                                    <span class="gm-suggest__name">{shown.clone()}</span>
                                    <span class="gm-suggest__address">{address}</span>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            })}
        }
    };
    let from = draft.with_untracked(|d| d.account.clone());
    let missing_from = !accounts.contains(&from);
    let show_from = accounts.len() > 1 || (missing_from && !accounts.is_empty());

    view! {
        <section class="gm-compose" role="dialog" aria-label=title>
            <header class="gm-compose__head">
                <h2>{title}</h2>
                <span class="gm-compose__state" role="status">{move || state.get()}</span>
                <button class="gm-icon-btn" aria-label=t("Close") data-tip=t("Close, keeping the draft (Esc)") on:click=move |_| close()>
                    <span class="gm-ico" inner_html=icons::svg("close")></span>
                </button>
            </header>
            <div class="gm-compose__fields">
                <label class="gm-compose__field">
                    <span>{t("From")}</span>
                    {if show_from {
                        view! {
                            <select disabled=move || sending.get() on:change=move |ev| {
                                draft.update(|d| d.account = event_target_value(&ev));
                                changed();
                            }>
                                {missing_from.then(|| view! { <option disabled selected>{from}</option> })}
                                {accounts
                                    .iter()
                                    .map(|a| {
                                        let a = a.clone();
                                        let value = a.clone();
                                        view! { <option value=value.clone() selected=move || draft.with(|d| d.account == value)>{a}</option> }
                                    })
                                    .collect_view()}
                            </select>
                        }
                        .into_any()
                    } else {
                        view! { <output>{move || draft.with(|d| d.account.clone())}</output> }.into_any()
                    }}
                </label>
                <label class="gm-compose__field">
                    <span>{t("To")}</span>
                    {address("to", |d| d.to.clone(), |d, v| d.to = v, to_box)}
                    {move || (!copies.get()).then(|| view! {
                        <button class="gm-link gm-compose__more" on:click=move |_| copies.set(true)>{t("Cc and Bcc")}</button>
                    })}
                </label>
                {move || copies.get().then(|| view! {
                    <label class="gm-compose__field">
                        <span>{t("Cc")}</span>
                        {address("cc", |d| d.cc.clone(), |d, v| d.cc = v, NodeRef::new())}
                    </label>
                    <label class="gm-compose__field">
                        <span>{t("Bcc")}</span>
                        {address("bcc", |d| d.bcc.clone(), |d, v| d.bcc = v, NodeRef::new())}
                    </label>
                })}
                {field(t("Subject"), |d| d.subject.clone(), |d, v| d.subject = v)}
            </div>
            <textarea
                class="gm-compose__body"
                node_ref=body_box
                aria-label=t("Message")
                prop:value=draft.with_untracked(|d| d.body.clone())
                on:input=move |ev| {
                    draft.update(|d| d.body = event_target_value(&ev));
                    changed();
                }
            ></textarea>
            {move || (!files.with(Vec::is_empty)).then(|| view! {
                <ul class="gm-attachments gm-compose__files" aria-label=t("Attachments")>
                    {files
                        .get()
                        .into_iter()
                        .map(|f| {
                            let path = f.path.clone();
                            let label = tf("Remove {}", &[&f.name]);
                            view! {
                                <li>
                                    <span class="gm-attachment">
                                        <span class="gm-ico" inner_html=icons::svg("attach_file")></span>
                                        <span>{f.name}</span>
                                        <span class="gm-attachments__size">{size(f.size)}</span>
                                    </span>
                                    <button class="gm-attachment__save" aria-label=label data-tip=t("Remove") on:click=move |_| remove_file(path.clone())>
                                        <span class="gm-ico" inner_html=icons::svg("close")></span>
                                    </button>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            })}
            {move || error.get().map(|e| view! { <p class="gm-probe is-error" role="alert">{e}</p> })}
            <footer class="gm-compose__foot">
                {move || pgp.get().flatten().map(|availability| {
                    let missing = availability.missing;
                    let can = missing.is_empty() && who.with(|(_, people)| !people.is_empty());
                    let tip = if missing.is_empty() { t("Encrypt and sign it with OpenPGP").to_string() } else { tf("No key for {}", &[&missing.join(", ")]) };
                    view! {
                        <button
                            class="gm-btn gm-encrypt"
                            aria-pressed=move || draft.with(|d| d.encrypt).to_string()
                            disabled=!can
                            data-tip=tip
                            on:click=move |_| {
                                let on = !draft.with_untracked(|d| d.encrypt);
                                encrypt_choice.set_value(Some(on));
                                draft.update(|d| d.encrypt = on);
                                changed();
                            }
                        >
                            {move || if draft.with(|d| d.encrypt) { t("Encrypted") } else { t("Encrypt") }}
                        </button>
                    }
                })}
                <button class="gm-btn" on:click=attach>
                    <span class="gm-ico" inner_html=icons::svg("attach_file")></span>
                    {t("Attach")}
                </button>
                <span class="gm-compose__hint">{t("or drop files on the window")}</span>
                <button class="gm-icon-btn" aria-label=t("Delete draft") data-tip=t("Delete draft") on:click=move |_| discard()>
                    <span class="gm-ico" inner_html=icons::svg("delete")></span>
                </button>
                <button class="gm-btn gm-btn--primary" data-tip=t("Send (Ctrl+Enter)") disabled=move || sending.get() on:click=move |_| send()>
                    <span class="gm-ico" inner_html=icons::svg("send")></span>
                    {move || if sending.get() { t("Sending…") } else { t("Send") }}
                </button>
            </footer>
        </section>
    }
}

fn protect_send_history(sending: RwSignal<bool>) {
    let Some(entry) = window().history().ok()
        .and_then(|history| history.state().ok())
        .and_then(|state| state.as_string())
        .filter(|state| state == "glassmail-compose")
    else { return };
    // Capture before the phone's popstate handler changes the pane. Back has
    // already popped the entry, so put it back until the send resolves.
    let listener = StoredValue::new_local(Closure::<dyn FnMut(PopStateEvent)>::new(move |event: PopStateEvent| {
        if sending.get_untracked()
            && event.state().as_string().as_deref() != Some(entry.as_str())
            && let Ok(history) = window().history()
            && history.push_state_with_url(&JsValue::from_str(&entry), "", None).is_ok()
        {
            event.stop_immediate_propagation();
        }
    }));
    listener.with_value(|callback| {
        let _ = window().add_event_listener_with_callback_and_bool("popstate", callback.as_ref().unchecked_ref(), true);
    });
    on_cleanup(move || {
        listener.with_value(|callback| {
            let _ = window().remove_event_listener_with_callback_and_bool("popstate", callback.as_ref().unchecked_ref(), true);
        });
    });
}

pub fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1 << 20) as f64),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} B"),
    }
}

/// The addresses in To, Cc and Bcc: `Name <a@b.c>` or a bare `a@b.c`.
fn recipients(fields: &[&String]) -> Vec<String> {
    fields
        .iter()
        .flat_map(|f| f.split([',', ';']))
        .filter_map(|part| {
            let part = part.trim();
            let addr = match (part.rfind('<'), part.rfind('>')) {
                (Some(a), Some(b)) if a < b => &part[a + 1..b],
                _ => part,
            };
            let addr = addr.trim().to_lowercase();
            (addr.contains('@') && !addr.contains(' ')).then_some(addr)
        })
        .collect()
}
