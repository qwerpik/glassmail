//! Checking mail: download what's new into the own Maildir and skip messages
//! that are already there. Over POP3, also delete from the server what was
//! fetched more than `keep_days` ago (Evolution's "leave on server" rule);
//! IMAP is in `imap_fetch`.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, TryLockError},
    time::{SystemTime, UNIX_EPOCH},
};

use mail_parser::{Address, MessageParser};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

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

static CHECK_LOCK: Mutex<()> = Mutex::new(());

/// Holds the process-wide (and on Unix, cross-process) lock for a mail check
/// so the in-app checker and a background worker never fetch at once.
pub struct CheckGuard {
    _mutex: MutexGuard<'static, ()>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    _file: Option<fs::File>,
}

/// Acquires the check lock without waiting; returns `None` if already held.
pub fn try_lock_check() -> Option<CheckGuard> {
    try_lock_check_in(&config::data_dir())
}

fn try_lock_check_in(data: &Path) -> Option<CheckGuard> {
    let mutex = match CHECK_LOCK.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(p)) => p.into_inner(),
        Err(TryLockError::WouldBlock) => return None,
    };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let file = try_lock_file(data)?;
    Some(CheckGuard {
        _mutex: mutex,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        _file: file,
    })
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn try_lock_file(data: &Path) -> Option<Option<fs::File>> {
    use rustix::fs::{FlockOperation, flock};

    if fs::create_dir_all(data).is_err() {
        return Some(None);
    }
    let Ok(file) = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(data.join(".check.lock"))
    else {
        return Some(None);
    };
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Some(Some(file)),
        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(_) => Some(None),
    }
}

/// Logs in once and says what's there, without copying anything.
pub fn test(account: &Account, password: &str) -> Result<String, String> {
    test_with_timeout(account, password, std::time::Duration::from_secs(30))
}

pub fn test_with_timeout(account: &Account, password: &str, timeout: std::time::Duration) -> Result<String, String> {
    match account.protocol {
        Protocol::Pop3 => test_pop(account, password, timeout),
        Protocol::Imap => imap_fetch::test_with_timeout(account, password, timeout),
    }
}

pub fn check(account: &Account, password: &str) -> Result<Report, String> {
    match account.protocol {
        Protocol::Pop3 => check_pop(account, password),
        Protocol::Imap => imap_fetch::check(account, password),
    }
}

fn test_pop(account: &Account, password: &str, timeout: std::time::Duration) -> Result<String, String> {
    let mut pop = Pop3::connect_with_timeout(&account.host, account.port, account.security, timeout)?;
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
    let data = config::data_dir();
    let mut state: State = load_state(&data, account);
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
    save_state(&data, account, &state)?;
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
    save_state(&data, account, &state)?;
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

fn legacy_name(account: &Account) -> String {
    account.address.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '@' { c } else { '_' }).collect()
}

fn protocol_name(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Pop3 => "pop3",
        Protocol::Imap => "imap",
    }
}

/// Called once, while assigning ids to accounts from an older config.
pub fn migrate_legacy(data: &Path, account: &Account, accounts: &[Account]) -> Result<(), String> {
    let name = legacy_name(account);
    let folded = name.to_lowercase();
    if accounts.iter().filter(|a| legacy_name(a).to_lowercase() == folded).count() != 1 {
        return Ok(());
    }
    let path = data.join(format!("{}-{name}.json", protocol_name(account.protocol)));
    match account.protocol {
        Protocol::Pop3 => adopt::<State>(data, account, &path),
        Protocol::Imap => adopt::<imap_fetch::State>(data, account, &path),
    }
}

fn adopt<T: DeserializeOwned + Serialize>(data: &Path, account: &Account, path: &Path) -> Result<(), String> {
    if let Some(state) = read_json::<T>(path) {
        save_state(data, account, &state)?;
    }
    Ok(())
}

/// UIDs only have meaning within one server mailbox, even if an account's id stays the same.
#[derive(Serialize, Deserialize, PartialEq)]
pub(crate) struct MailboxIdentity {
    protocol: Protocol,
    host: String,
    port: u16,
    username: String,
}

impl From<&Account> for MailboxIdentity {
    fn from(account: &Account) -> Self {
        Self {
            protocol: account.protocol,
            host: account.host.to_ascii_lowercase(),
            port: account.port,
            username: account.username.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct BoundState<T> {
    mailbox: MailboxIdentity,
    state: T,
}

fn state_file(data: &Path, account: &Account) -> Option<PathBuf> {
    let id = account.id?;
    Some(data.join("fetch-state").join(format!("{}-{id}.json", protocol_name(account.protocol))))
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

pub fn load_state<T: DeserializeOwned + Default>(data: &Path, account: &Account) -> T {
    state_file(data, account)
        .and_then(|path| read_json::<BoundState<T>>(&path))
        .filter(|saved| saved.mailbox == MailboxIdentity::from(account))
        .map(|saved| saved.state)
        .unwrap_or_default()
}

pub fn save_state<T: Serialize>(data: &Path, account: &Account, state: &T) -> Result<(), String> {
    let path = state_file(data, account).ok_or("Missing account id")?;
    fs::create_dir_all(data.join("fetch-state")).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    let bound = BoundState { mailbox: account.into(), state };
    fs::write(&tmp, serde_json::to_vec(&bound).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(tmp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(address: &str) -> Account {
        let mut account: Account = toml::from_str(&format!(
            "address = \"{address}\"\nhost = \"pop.example.com\"\nport = 995\nsecurity = \"tls\"\nusername = \"{address}\"\n",
        )).unwrap();
        account.id = Some(uuid::Uuid::new_v4());
        account
    }

    #[test]
    fn legacy_collision_never_adopts_someone_elses_uidls() {
        let scratch = tempfile::tempdir().unwrap();
        let data = scratch.path();
        let accounts = [account("alice+test@x"), account("alice=test@x")];
        let [first, second] = &accounts;
        fs::write(data.join("pop3-alice_test@x.json"), r#"{"seen":{"same-uidl":1}}"#).unwrap();
        for account in &accounts {
            migrate_legacy(data, account, &accounts).unwrap();
            assert!(load_state::<State>(data, account).seen.is_empty());
        }
        save_state(data, first, &State { seen: HashMap::from([("same-uidl".into(), 1)]) }).unwrap();
        assert_eq!(load_state::<State>(data, first).seen["same-uidl"], 1);
        assert!(load_state::<State>(data, second).seen.is_empty());
        assert_ne!(state_file(data, first), state_file(data, second));
    }

    #[test]
    fn unique_legacy_state_is_kept_only_for_its_mailbox_identity() {
        let scratch = tempfile::tempdir().unwrap();
        let data = scratch.path();
        let mut account = account("me@example.com");
        fs::write(data.join("pop3-me@example.com.json"), r#"{"seen":{"downloaded":123}}"#).unwrap();
        migrate_legacy(data, &account, std::slice::from_ref(&account)).unwrap();
        assert_eq!(load_state::<State>(data, &account).seen["downloaded"], 123);
        for changed in [
            Account { host: "other.example.com".into(), ..account.clone() },
            Account { port: 110, ..account.clone() },
            Account { username: "other".into(), ..account.clone() },
            Account { protocol: Protocol::Imap, ..account.clone() },
        ] {
            assert!(load_state::<State>(data, &changed).seen.is_empty());
        }
        account.address = "alias@example.com".into();
        assert_eq!(load_state::<State>(data, &account).seen["downloaded"], 123);
    }

    #[test]
    fn check_lock_skips_while_held_and_releases_on_drop() {
        let scratch = tempfile::tempdir().unwrap();
        let _guard = try_lock_check_in(scratch.path()).expect("acquire check lock");
        assert!(try_lock_check_in(scratch.path()).is_none());
        drop(_guard);
        assert!(try_lock_check_in(scratch.path()).is_some());
    }
}
