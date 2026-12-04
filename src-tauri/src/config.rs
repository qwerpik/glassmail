//! Settings in `~/.config/glassmail/config.toml`, so they can live in dotfiles.
//! Mail fetched by glassmail goes to `~/.local/share/glassmail/mail`.
//! `GLASSMAIL_CONFIG_DIR` and `GLASSMAIL_DATA_DIR` move both (tests use them).

use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{LazyLock, RwLock},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg(mobile)]
struct AppDirs {
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
}

#[cfg(mobile)]
static APP_DIRS: std::sync::OnceLock<AppDirs> = std::sync::OnceLock::new();

#[cfg(mobile)]
pub fn init_dirs(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::Manager;

    let path = app.path();
    init_dirs_from_paths(path.app_config_dir()?, path.app_data_dir()?, path.app_cache_dir()?);
    Ok(())
}

#[cfg(mobile)]
pub fn init_dirs_from_paths(config: PathBuf, data: PathBuf, cache: PathBuf) {
    let _ = APP_DIRS.set(AppDirs { config, data, cache });
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Config {
    /// The accounts glassmail fetches mail for, in sidebar order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<Account>,
    /// Before v0.6 there was one account here; it moves into `accounts` on load.
    #[serde(default, skip_serializing)]
    account: Option<Account>,
    /// Read this Maildir as it is instead of fetching mail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maildir: Option<PathBuf>,
    #[serde(default)]
    pub look: Look,
    #[serde(default)]
    pub reading: Reading,
    #[serde(default)]
    pub pictures: Pictures,
    #[serde(default)]
    pub writing: Writing,
    /// Action name to key, only where it differs from the default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Account {
    /// Assigned by the backend and preserved across edits to the account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    #[serde(default)]
    pub protocol: Protocol,
    pub address: String,
    #[serde(default)]
    pub name: String,
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    /// POP3 only: delete a message from the server this many days after
    /// fetching it; 0 keeps it.
    #[serde(default = "default_keep_days")]
    pub keep_days: u32,
    /// Whether to exchange flags, moves and deletions with the IMAP server.
    #[serde(default = "yes")]
    pub sync_to_server: bool,
    #[serde(default = "default_check_minutes")]
    pub check_minutes: u32,
    /// Its own Maildir, a folder in the data folder (`mail` for the first account).
    #[serde(default = "default_store")]
    pub store: String,
    /// The server that sends its mail; an empty host is filled in on load.
    #[serde(default)]
    pub smtp: Smtp,
    /// Unset keeps the existing behavior for accounts that already have a key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_encrypt: Option<bool>,
}

/// Sending shares the incoming password and can override its user name.
#[derive(Serialize, Deserialize, Clone)]
pub struct Smtp {
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_smtp_port")]
    pub port: u16,
    #[serde(default = "default_smtp_security")]
    pub security: Security,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
}

impl Default for Smtp {
    fn default() -> Self {
        Smtp { host: String::new(), port: default_smtp_port(), security: default_smtp_security(), username: String::new() }
    }
}

impl Account {
    pub fn syncs_imap(&self) -> bool {
        self.protocol == Protocol::Imap && self.sync_to_server
    }

    /// The usual sending server for an incoming one: `pop.x`/`imap.x` → `smtp.x`,
    /// anything else (`mail.x`) as it is, on port 465 with TLS.
    pub fn guess_smtp(&self) -> Smtp {
        let host = ["pop3.", "pop.", "imap."]
            .iter()
            .find_map(|p| self.host.strip_prefix(p))
            .map_or_else(|| self.host.clone(), |rest| format!("smtp.{rest}"));
        Smtp { host, ..self.smtp.clone() }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Writing {
    /// Put under new messages and replies, after the usual `-- ` line.
    #[serde(default)]
    pub signature: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// Download, keep for `keep_days` on the server, then delete there.
    #[default]
    Pop3,
    /// Download a copy of Inbox, Sent, Drafts and Junk; the server keeps everything.
    Imap,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// TLS from the first byte (POP3 995, IMAP 993, SMTP 465).
    Tls,
    /// A plain connection upgraded with STARTTLS (POP3 110, IMAP 143, SMTP 587).
    Starttls,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Look {
    #[serde(default)]
    pub theme: Theme,
    /// Show HTML mail in the dark theme's colours (the sun button undoes it).
    #[serde(default = "yes")]
    pub dark_mail: bool,
    /// The interface's language; `auto` follows the system.
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub advanced: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    En,
    Pl,
}

static WEBVIEW_POLISH: RwLock<Option<bool>> = RwLock::new(None);

pub fn set_webview_language(polish: bool) {
    if let Ok(mut language) = WEBVIEW_POLISH.write() {
        *language = Some(polish);
    }
}

#[cfg(target_os = "android")]
pub fn set_webview_language_if_unset(polish: bool) {
    if let Ok(mut language) = WEBVIEW_POLISH.write()
        && language.is_none()
    {
        *language = Some(polish);
    }
}

/// Whether the interface (and what glassmail writes into mail) is in Polish.
pub fn polish() -> bool {
    get().map_or(Language::Auto, |c| c.look.language).polish()
}

impl Language {
    /// Polish, or English: the setting, else the system's language.
    pub fn polish(self) -> bool {
        match self {
            Language::Pl => true,
            Language::En => false,
            Language::Auto => WEBVIEW_POLISH.read().ok().and_then(|language| *language).unwrap_or_else(|| {
                ["LC_ALL", "LC_MESSAGES", "LANG"]
                    .iter()
                    .find_map(|v| std::env::var(v).ok().filter(|l| !l.is_empty()))
                    .is_some_and(|l| l.to_ascii_lowercase().starts_with("pl"))
            }),
        }
    }
}

impl Default for Look {
    fn default() -> Self {
        Look { theme: Theme::default(), dark_mail: true, language: Language::default(), advanced: false }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Reading {
    #[serde(default)]
    pub mark_read: MarkRead,
    /// One row per conversation, with its messages together in the reading pane.
    #[serde(default = "yes")]
    pub conversations: bool,
    /// Android only: check mail periodically in the background via WorkManager.
    #[serde(default = "yes")]
    pub background_check: bool,
}

impl Default for Reading {
    fn default() -> Self {
        Reading {
            mark_read: MarkRead::default(),
            conversations: true,
            background_check: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum MarkRead {
    /// As soon as a message is opened.
    #[default]
    Open,
    /// When it has stayed open for a few seconds.
    Delay,
    /// Only with the unread key or button.
    Never,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Pictures {
    #[serde(default)]
    pub policy: PicturePolicy,
    /// Senders whose pictures load without asking.
    #[serde(default)]
    pub trusted: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PicturePolicy {
    /// Blocked, with "Load pictures" and "Always for this sender".
    #[default]
    Ask,
    Always,
    Never,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// The desktop theme's colours, light or dark as it is.
    #[default]
    Desktop,
    Light,
    Dark,
}

fn yes() -> bool {
    true
}

fn default_keep_days() -> u32 {
    14
}

fn default_check_minutes() -> u32 {
    5
}

fn default_store() -> String {
    "mail".into()
}

fn default_smtp_port() -> u16 {
    465
}

fn default_smtp_security() -> Security {
    Security::Tls
}

/// The app's name in folders, the keyring and environment variables.
pub const NAME: &str = "origami";
/// Its name before 0.8. Folders, keyring entries, environment variables and
/// draft headers under this name are still read, and the folders move over.
pub const OLD_NAME: &str = concat!("glass", "mail");

/// `ORIGAMI_<name>`, or the old `GLASSMAIL_<name>`.
pub fn env(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(format!("{}_{name}", NAME.to_uppercase())).or_else(|| std::env::var_os(format!("{}_{name}", OLD_NAME.to_uppercase())))
}

/// `base/origami`. Only once, the first time it's asked for: a `base/glassmail`
/// from before the rename becomes it (renamed, so nothing is copied). If that
/// can't be done the old folder stays in use, so nothing is ever lost.
#[cfg(not(mobile))]
fn own_folder(base: Option<PathBuf>) -> PathBuf {
    let base = base.unwrap_or_default();
    let new = base.join(NAME);
    let old = base.join(OLD_NAME);
    if new.exists() || !old.exists() {
        return new;
    }
    match fs::rename(&old, &new) {
        Ok(()) => new,
        Err(_) => old,
    }
}

#[cfg(not(mobile))]
static CONFIG_HOME: LazyLock<PathBuf> = LazyLock::new(|| own_folder(dirs::config_dir()));
#[cfg(not(mobile))]
static DATA_HOME: LazyLock<PathBuf> = LazyLock::new(|| own_folder(dirs::data_dir()));
#[cfg(not(mobile))]
static CACHE_HOME: LazyLock<PathBuf> = LazyLock::new(|| own_folder(dirs::cache_dir().or_else(|| Some(std::env::temp_dir()))));

pub fn config_dir() -> PathBuf {
    env("CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| {
        #[cfg(mobile)]
        return APP_DIRS.get().expect("app directories initialized").config.clone();
        #[cfg(not(mobile))]
        CONFIG_HOME.clone()
    })
}

pub fn data_dir() -> PathBuf {
    env("DATA_DIR").map(PathBuf::from).unwrap_or_else(|| {
        #[cfg(mobile)]
        return APP_DIRS.get().expect("app directories initialized").data.clone();
        #[cfg(not(mobile))]
        DATA_HOME.clone()
    })
}

pub fn cache_dir() -> PathBuf {
    #[cfg(mobile)]
    return APP_DIRS.get().expect("app directories initialized").cache.clone();
    #[cfg(not(mobile))]
    CACHE_HOME.clone()
}

/// Where an account's fetched and imported mail lives.
pub fn mail_dir(account: &Account) -> PathBuf {
    data_dir().join(&account.store)
}

/// Atomically reserves a new store, leaving existing configured and orphaned stores alone.
pub fn reserve_store(data: &Path, id: Uuid, occupied: &HashSet<String>, first: bool) -> io::Result<String> {
    fs::create_dir_all(data)?;
    let names = first.then(default_store).into_iter().chain((0..).map(|n| {
        if n == 0 { format!("mail-{id}") } else { format!("mail-{id}-{n}") }
    }));
    for name in names {
        if occupied.contains(&name) {
            continue;
        }
        match fs::create_dir(data.join(&name)) {
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!("infinitely many candidate names")
}

fn file() -> PathBuf {
    config_dir().join("config.toml")
}

/// Read once at start; `Err` keeps a broken file from being overwritten.
static CURRENT: LazyLock<RwLock<Result<Config, String>>> =
    LazyLock::new(|| RwLock::new(load(&file(), &data_dir())));

fn load(path: &Path, data: &Path) -> Result<Config, String> {
    let mut config: Config = match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{} can't be read: {e}", path.display()))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(format!("{} can't be read: {e}", path.display())),
    };
    let old_shape = config.account.is_some();
    config.tidy();
    let legacy: Vec<bool> = config.accounts.iter().map(|a| a.id.is_none()).collect();
    let mut ids = HashSet::new();
    let mut duplicates = HashSet::new();
    for id in config.accounts.iter().filter_map(|a| a.id) {
        if !ids.insert(id) {
            duplicates.insert(id);
        }
    }
    let mut changed = old_shape;
    for account in &mut config.accounts {
        if account.id.is_none_or(|id| duplicates.contains(&id)) {
            account.id = Some(Uuid::new_v4());
            changed = true;
        }
    }
    if changed {
        for (account, legacy) in config.accounts.iter().zip(legacy) {
            if legacy {
                crate::fetch::migrate_legacy(data, account, &config.accounts)?;
            }
        }
        write(path, &config)?;
    }
    Ok(config)
}

impl Config {
    /// Moves a pre-v0.6 `[account]` into `accounts` and fills in sending
    /// servers nobody set, so the rest of glassmail sees one shape.
    fn tidy(&mut self) {
        if let Some(old) = self.account.take()
            && !self.accounts.iter().any(|a| a.address == old.address)
        {
            self.accounts.insert(0, old);
        }
        for a in &mut self.accounts {
            if a.smtp.host.trim().is_empty() {
                a.smtp = a.guess_smtp();
            }
        }
    }

    pub fn account(&self, address: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.address == address)
    }
}

pub fn get() -> Result<Config, String> {
    CURRENT.read().map_err(|e| e.to_string())?.clone()
}

/// Changes the settings and writes the file (atomically, via a temp file).
pub fn update(change: impl FnOnce(&mut Config)) -> Result<(), String> {
    let mut current = CURRENT.write().map_err(|e| e.to_string())?;
    let mut config = current.clone()?;
    change(&mut config);
    config.tidy();
    write(&file(), &config)?;
    *current = Ok(config);
    Ok(())
}

fn write(path: &Path, config: &Config) -> Result<(), String> {
    let text = toml::to_string_pretty(config).map_err(|e| e.to_string())?;
    let dir = path.parent().ok_or("Missing config directory")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(".config.toml.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    /// The folders from before the rename move over once, and are left alone
    /// when the new one is already there.
    #[test]
    #[cfg(not(mobile))]
    fn old_folders_move_to_the_new_name() {
        let base = tempfile::tempdir().unwrap();
        let old = base.path().join(OLD_NAME);
        fs::create_dir_all(old.join("mail/cur")).unwrap();
        fs::write(old.join("config.toml"), "x").unwrap();
        let new = own_folder(Some(base.path().to_path_buf()));
        assert_eq!(new, base.path().join(NAME));
        assert_eq!(fs::read_to_string(new.join("config.toml")).unwrap(), "x");
        assert!(new.join("mail/cur").is_dir() && !old.exists());
        // Both there: the new one wins and the old one stays as it is.
        fs::create_dir_all(&old).unwrap();
        assert_eq!(own_folder(Some(base.path().to_path_buf())), new);
        assert!(old.exists());
    }

    use super::*;

    fn account(address: &str, store: &str) -> String {
        format!("address = \"{address}\"\nhost = \"pop.example.com\"\nport = 995\nsecurity = \"tls\"\nusername = \"{address}\"\nstore = \"{store}\"\n")
    }

    #[test]
    fn gives_legacy_account_a_persistent_id_and_keeps_its_store() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("config.toml");
        fs::write(&path, format!("[account]\n{}", account("me@example.com", "mail"))).unwrap();
        let first = load(&path, scratch.path()).unwrap();
        let second = load(&path, scratch.path()).unwrap();
        assert!(first.accounts[0].id.is_some());
        assert_eq!(first.accounts[0].id, second.accounts[0].id);
        assert_eq!(second.accounts[0].store, "mail");
        assert!(!second.look.advanced);
        assert!(second.accounts[0].auto_encrypt.is_none());
        assert!(second.accounts[0].smtp.username.is_empty());
    }

    #[test]
    fn reserves_stores_without_reusing_legacy_or_existing_paths() {
        let scratch = tempfile::tempdir().unwrap();
        let legacy = scratch.path().join("mail-alice_test@x");
        fs::create_dir(&legacy).unwrap();
        let id = Uuid::new_v4();
        let taken = format!("mail-{id}");
        let occupied = HashSet::from(["mail".to_string()]);
        fs::create_dir(scratch.path().join(&taken)).unwrap();
        let first = reserve_store(scratch.path(), id, &occupied, true).unwrap();
        let second = reserve_store(scratch.path(), id, &occupied, false).unwrap();
        assert_eq!(first, format!("{taken}-1"));
        assert_eq!(second, format!("{taken}-2"));
        assert!(legacy.is_dir());
    }

    #[test]
    fn old_reading_config_defaults_background_check_on() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("config.toml");
        fs::write(&path, "[reading]\nconversations = false\n").unwrap();
        let loaded = load(&path, scratch.path()).unwrap();
        assert!(!loaded.reading.conversations);
        assert!(loaded.reading.background_check);

        let mut updated = loaded.clone();
        updated.reading.background_check = false;
        write(&path, &updated).unwrap();
        let reloaded = load(&path, scratch.path()).unwrap();
        assert!(!reloaded.reading.background_check);
    }
}
