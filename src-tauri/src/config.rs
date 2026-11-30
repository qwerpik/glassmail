//! Settings in `~/.config/glassmail/config.toml`, so they can live in dotfiles.
//! Mail fetched by glassmail goes to `~/.local/share/glassmail/mail`.
//! `GLASSMAIL_CONFIG_DIR` and `GLASSMAIL_DATA_DIR` move both (tests use them).

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{LazyLock, RwLock},
};

use serde::{Deserialize, Serialize};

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
    let _ = APP_DIRS.set(AppDirs {
        config: path.app_config_dir()?,
        data: path.app_data_dir()?,
        cache: path.app_cache_dir()?,
    });
    Ok(())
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
    /// fetching it; 0 keeps it. IMAP always leaves mail on the server.
    #[serde(default = "default_keep_days")]
    pub keep_days: u32,
    #[serde(default = "default_check_minutes")]
    pub check_minutes: u32,
    /// Its own Maildir, a folder in the data folder (`mail` for the first account).
    #[serde(default = "default_store")]
    pub store: String,
    /// The server that sends its mail; an empty host is filled in on load.
    #[serde(default)]
    pub smtp: Smtp,
}

/// Sending uses the account's user name and password.
#[derive(Serialize, Deserialize, Clone)]
pub struct Smtp {
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_smtp_port")]
    pub port: u16,
    #[serde(default = "default_smtp_security")]
    pub security: Security,
}

impl Default for Smtp {
    fn default() -> Self {
        Smtp { host: String::new(), port: default_smtp_port(), security: default_smtp_security() }
    }
}

impl Account {
    /// The usual sending server for an incoming one: `pop.x`/`imap.x` → `smtp.x`,
    /// anything else (`mail.x`) as it is, on port 465 with TLS.
    pub fn guess_smtp(&self) -> Smtp {
        let host = ["pop3.", "pop.", "imap."]
            .iter()
            .find_map(|p| self.host.strip_prefix(p))
            .map_or_else(|| self.host.clone(), |rest| format!("smtp.{rest}"));
        Smtp { host, ..Smtp::default() }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Writing {
    /// Put under new messages and replies, after the usual `-- ` line.
    #[serde(default)]
    pub signature: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// Download, keep for `keep_days` on the server, then delete there.
    #[default]
    Pop3,
    /// Download a copy of Inbox, Sent, Drafts and Junk; the server keeps everything.
    Imap,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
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
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    En,
    Pl,
}

/// Whether the interface (and what glassmail writes into mail) is in Polish.
pub fn polish() -> bool {
    get().is_ok_and(|c| c.look.language.polish())
}

impl Language {
    /// Polish, or English: the setting, else the system's language.
    pub fn polish(self) -> bool {
        match self {
            Language::Pl => true,
            Language::En => false,
            Language::Auto => ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .find_map(|v| std::env::var(v).ok().filter(|l| !l.is_empty()))
                .is_some_and(|l| l.to_lowercase().starts_with("pl")),
        }
    }
}

impl Default for Look {
    fn default() -> Self {
        Look { theme: Theme::default(), dark_mail: true, language: Language::default() }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Reading {
    #[serde(default)]
    pub mark_read: MarkRead,
    /// One row per conversation, with its messages together in the reading pane.
    #[serde(default = "yes")]
    pub conversations: bool,
}

impl Default for Reading {
    fn default() -> Self {
        Reading { mark_read: MarkRead::default(), conversations: true }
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

pub fn config_dir() -> PathBuf {
    std::env::var_os("GLASSMAIL_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            #[cfg(mobile)]
            return APP_DIRS.get().expect("app directories initialized").config.clone();
            #[cfg(not(mobile))]
            dirs::config_dir().unwrap_or_default().join("glassmail")
        })
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("GLASSMAIL_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            #[cfg(mobile)]
            return APP_DIRS.get().expect("app directories initialized").data.clone();
            #[cfg(not(mobile))]
            dirs::data_dir().unwrap_or_default().join("glassmail")
        })
}

pub fn cache_dir() -> PathBuf {
    #[cfg(mobile)]
    return APP_DIRS.get().expect("app directories initialized").cache.clone();
    #[cfg(not(mobile))]
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("glassmail")
}

/// Where an account's fetched and imported mail lives.
pub fn mail_dir(account: &Account) -> PathBuf {
    data_dir().join(&account.store)
}

/// A store folder for an account added later: `mail-you@example.com`.
pub fn new_store(address: &str) -> String {
    let safe: String = address.chars().map(|c| if c.is_alphanumeric() || "@.-_".contains(c) { c } else { '_' }).collect();
    format!("mail-{safe}")
}

fn file() -> PathBuf {
    config_dir().join("config.toml")
}

/// Read once at start; `Err` keeps a broken file from being overwritten.
static CURRENT: LazyLock<RwLock<Result<Config, String>>> = LazyLock::new(|| RwLock::new(load()));

fn load() -> Result<Config, String> {
    let mut config: Config = match fs::read_to_string(file()) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{} can't be read: {e}", file().display()))?,
        Err(_) => Config::default(),
    };
    config.tidy();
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
    let text = toml::to_string_pretty(&config).map_err(|e| e.to_string())?;
    fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
    let tmp = config_dir().join(".config.toml.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, file()).map_err(|e| e.to_string())?;
    *current = Ok(config);
    Ok(())
}
