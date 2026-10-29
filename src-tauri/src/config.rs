//! Settings in `~/.config/glassmail/config.toml`, so they can live in dotfiles.
//! Mail fetched by glassmail goes to `~/.local/share/glassmail/mail`.
//! `GLASSMAIL_CONFIG_DIR` and `GLASSMAIL_DATA_DIR` move both (tests use them).

use std::{
    fs,
    path::PathBuf,
    sync::{LazyLock, RwLock},
};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Config {
    /// The account glassmail fetches mail for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
    /// Read this Maildir as it is instead of fetching mail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maildir: Option<PathBuf>,
    #[serde(default)]
    pub look: Look,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Account {
    pub address: String,
    #[serde(default)]
    pub name: String,
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    /// Delete a message from the server this many days after fetching it; 0 keeps it.
    #[serde(default = "default_keep_days")]
    pub keep_days: u32,
    #[serde(default = "default_check_minutes")]
    pub check_minutes: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// TLS from the first byte (POP3S, usually port 995).
    Tls,
    /// Plain connection upgraded with STLS (usually port 110).
    Starttls,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Look {
    #[serde(default)]
    pub theme: Theme,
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

fn default_keep_days() -> u32 {
    14
}

fn default_check_minutes() -> u32 {
    5
}

pub fn config_dir() -> PathBuf {
    std::env::var_os("GLASSMAIL_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::config_dir().unwrap_or_default().join("glassmail"))
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("GLASSMAIL_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::data_dir().unwrap_or_default().join("glassmail"))
}

/// Where fetched and imported mail lives.
pub fn mail_dir() -> PathBuf {
    data_dir().join("mail")
}

fn file() -> PathBuf {
    config_dir().join("config.toml")
}

/// Read once at start; `Err` keeps a broken file from being overwritten.
static CURRENT: LazyLock<RwLock<Result<Config, String>>> = LazyLock::new(|| RwLock::new(load()));

fn load() -> Result<Config, String> {
    match fs::read_to_string(file()) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{} can't be read: {e}", file().display())),
        Err(_) => Ok(Config::default()),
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
    let text = toml::to_string_pretty(&config).map_err(|e| e.to_string())?;
    fs::create_dir_all(config_dir()).map_err(|e| e.to_string())?;
    let tmp = config_dir().join(".config.toml.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, file()).map_err(|e| e.to_string())?;
    *current = Ok(config);
    Ok(())
}
