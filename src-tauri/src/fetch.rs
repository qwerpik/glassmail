//! Checking mail: download what's new into the own Maildir and skip messages
//! that are already there. Over POP3, also delete from the server what was
//! fetched more than `keep_days` ago (Evolution's "leave on server" rule);
//! IMAP is in `imap_fetch`.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use mail_parser::{Address, MessageParser};
use serde::{Deserialize, Serialize};

use crate::{
    config::{self, Account, Protocol},
    imap_fetch,
    pop3::Pop3,
    store,
};

/// Which server messages were already fetched (by UIDL), and when.
#[derive(Serialize, Deserialize, Default)]
struct State {
    seen: HashMap<String, u64>,
}

#[derive(Default)]
pub struct Report {
    /// "Sender: Subject" for each message that arrived.
    pub new: Vec<String>,
    pub deleted: usize,
}

/// Logs in once and says what's there, without copying anything.
pub fn test(account: &Account, password: &str) -> Result<String, String> {
    match account.protocol {
        Protocol::Pop3 => test_pop(account, password),
        Protocol::Imap => imap_fetch::test(account, password),
    }
}

pub fn check(account: &Account, password: &str) -> Result<Report, String> {
    match account.protocol {
        Protocol::Pop3 => check_pop(account, password),
        Protocol::Imap => imap_fetch::check(account, password),
    }
}

fn test_pop(account: &Account, password: &str) -> Result<String, String> {
    let mut pop = Pop3::connect(&account.host, account.port, account.security)?;
    pop.login(&account.username, password)?;
    let count = pop.uidl()?.len();
    pop.quit()?;
    Ok(match count {
        1 => "Connected. 1 message is on the server.".into(),
        n => format!("Connected. {n} messages are on the server."),
    })
}

fn check_pop(account: &Account, password: &str) -> Result<Report, String> {
    let root = config::mail_dir(account);
    store::ensure(&root).map_err(|e| e.to_string())?;
    let mut state = load(account);
    let mut known = store::Known::read(&root);
    let mut pop = Pop3::connect(&account.host, account.port, account.security)?;
    pop.login(&account.username, password)?;
    let list = pop.uidl()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let mut report = Report::default();

    let mut download = || -> Result<(), String> {
        for (n, uidl) in &list {
            if state.seen.contains_key(uidl) {
                continue;
            }
            let raw = pop.retr(*n)?;
            if known.insert("Inbox", store::key(&raw)) {
                store::deliver(&root, &raw, None).map_err(|e| e.to_string())?;
                report.new.push(describe(&raw));
            }
            state.seen.insert(uidl.clone(), now);
        }
        Ok(())
    };
    let downloaded = download();
    // Saved even after an error, so nothing already stored is fetched again.
    save(account, &state)?;
    downloaded?;

    let mut deleted = HashSet::new();
    if account.keep_days > 0 {
        let keep = u64::from(account.keep_days) * 86_400;
        for (n, uidl) in &list {
            // Only messages stored here (seen) ever get deleted.
            if state.seen.get(uidl).is_some_and(|t| now.saturating_sub(*t) >= keep) {
                pop.dele(*n)?;
                deleted.insert(uidl.clone());
            }
        }
    }
    pop.quit()?;
    report.deleted = deleted.len();
    state.seen.retain(|u, _| !deleted.contains(u) && list.iter().any(|(_, l)| l == u));
    save(account, &state)?;
    Ok(report)
}

/// "Sender: Subject" for a notification.
pub fn describe(raw: &[u8]) -> String {
    let Some(msg) = MessageParser::default().parse_headers(raw) else { return "New message".into() };
    let from = msg.from().and_then(Address::first);
    let sender = from.and_then(|a| a.name().or(a.address())).unwrap_or("Someone");
    match msg.subject().map(str::trim).filter(|s| !s.is_empty()) {
        Some(subject) => format!("{sender}: {subject}"),
        None => sender.to_string(),
    }
}

fn state_file(account: &Account) -> PathBuf {
    let name: String = account.address.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '@' { c } else { '_' }).collect();
    config::data_dir().join(format!("pop3-{name}.json"))
}

fn load(account: &Account) -> State {
    fs::read(state_file(account)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(account: &Account, state: &State) -> Result<(), String> {
    let path = state_file(account);
    fs::create_dir_all(config::data_dir()).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec(state).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(tmp, path).map_err(|e| e.to_string())
}
