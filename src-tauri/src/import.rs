//! Finding mail other apps already have (Evolution accounts and stores,
//! Thunderbird profiles) and copying it into glassmail's own Maildir once.
//! Copies of a message already there are skipped.

use std::{
    collections::HashMap,
    fs,
    io::BufReader,
    path::{Path, PathBuf},
};

use mail_parser::mailbox::mbox::MessageIterator;
use serde::Serialize;

use crate::{
    config::{self, Account, Protocol, Security, Smtp},
    secrets, store,
};

#[derive(Serialize, Default)]
pub struct Detected {
    pub accounts: Vec<FoundAccount>,
    pub stores: Vec<FoundStore>,
}

/// An account another app fetches mail for, ready to take over.
#[derive(Serialize)]
pub struct FoundAccount {
    pub app: String,
    /// Evolution's source uid: finds its saved password and its config file.
    pub source: String,
    pub account: Account,
    pub has_password: bool,
    pub enabled: bool,
}

#[derive(Serialize)]
pub struct FoundStore {
    pub id: String,
    pub app: String,
    pub label: String,
    pub messages: usize,
}

#[derive(Serialize, Default)]
pub struct Imported {
    pub added: usize,
    pub skipped: usize,
}

pub fn detect() -> Detected {
    let mut found = Detected::default();
    for (sources, local) in evolution_dirs() {
        found.accounts.extend(evolution_accounts(&sources));
        let messages = maildir_folders(&local).iter().map(|(_, d)| count_maildir(d)).sum();
        if messages > 0 {
            found.stores.push(FoundStore {
                id: format!("maildir:{}", local.display()),
                app: "Evolution".into(),
                label: "Evolution, On This Computer".into(),
                messages,
            });
        }
    }
    for dir in thunderbird_mail_dirs() {
        let messages = mbox_files(&dir).iter().map(|(_, f)| count_mbox(f)).sum();
        if messages > 0 {
            let server = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            found.stores.push(FoundStore {
                id: format!("mbox:{}", dir.display()),
                app: "Thunderbird".into(),
                label: format!("Thunderbird, {server}"),
                messages,
            });
        }
    }
    found
}

/// Copies the chosen stores (ids from [`detect`]) into an account's own Maildir.
pub fn import(account: &Account, ids: &[String]) -> Result<Imported, String> {
    let root = config::mail_dir(account);
    store::ensure(&root).map_err(|e| e.to_string())?;
    let mut known = store::Known::read(&root);
    let mut done = Imported::default();
    let mut keep = |folder: &str, raw: &[u8], flags: Option<String>| -> Result<(), String> {
        if known.insert(folder, store::key(raw)) {
            store::deliver(&store::folder(&root, folder), raw, flags.as_deref()).map_err(|e| e.to_string())?;
            done.added += 1;
        } else {
            done.skipped += 1;
        }
        Ok(())
    };
    for id in ids {
        if let Some(path) = id.strip_prefix("maildir:") {
            for (folder, dir) in maildir_folders(Path::new(path)) {
                for (file, flags) in maildir_files(&dir) {
                    let raw = fs::read(&file).map_err(|e| e.to_string())?;
                    keep(&folder, &raw, flags)?;
                }
            }
        } else if let Some(path) = id.strip_prefix("mbox:") {
            for (folder, file) in mbox_files(Path::new(path)) {
                let reader = BufReader::new(fs::File::open(&file).map_err(|e| e.to_string())?);
                for message in MessageIterator::new(reader) {
                    let message = message.map_err(|e| e.to_string())?;
                    let raw = message.contents();
                    let status = mozilla_status(raw);
                    if status & 0x0008 != 0 {
                        continue; // deleted in Thunderbird, not yet compacted away
                    }
                    let mut flags: String = [(0x0004, 'F'), (0x0002, 'R'), (0x0001, 'S')]
                        .iter()
                        .filter(|(bit, _)| status & bit != 0)
                        .map(|(_, c)| *c)
                        .collect();
                    if folder == "Drafts" {
                        flags.insert(0, 'D');
                    }
                    keep(&folder, raw, Some(flags))?;
                }
            }
        } else {
            return Err(format!("Unknown mail store {id}"));
        }
    }
    Ok(done)
}

/// Stops Evolution from fetching an account glassmail now fetches, by
/// disabling it in Evolution's own settings (Evolution can turn it back on).
pub fn disable_evolution(source: &str) -> Result<(), String> {
    if source.is_empty() || !source.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("Bad Evolution account id".into());
    }
    let file = evolution_dirs()
        .into_iter()
        .map(|(sources, _)| sources.join(format!("{source}.source")))
        .find(|f| f.is_file())
        .ok_or("Evolution's settings for this account weren't found")?;
    let text = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    fs::write(&file, set_ini(&text, "Data Source", "Enabled", "false")).map_err(|e| e.to_string())
}

// ── Evolution ────────────────────────────────────────────────────────────

/// (sources, local mail) for the Flatpak and the distribution package.
fn evolution_dirs() -> Vec<(PathBuf, PathBuf)> {
    #[cfg(target_os = "linux")]
    {
        let home = dirs::home_dir().unwrap_or_default();
        vec![
            (
                home.join(".var/app/org.gnome.Evolution/config/evolution/sources"),
                home.join(".var/app/org.gnome.Evolution/data/evolution/mail/local"),
            ),
            (home.join(".config/evolution/sources"), home.join(".local/share/evolution/mail/local")),
        ]
    }
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

type Ini = HashMap<String, HashMap<String, String>>;

fn evolution_accounts(sources: &Path) -> Vec<FoundAccount> {
    let all: HashMap<String, Ini> = fs::read_dir(sources)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let uid = name.strip_suffix(".source")?.to_string();
            Some((uid, ini(&fs::read_to_string(e.path()).ok()?)))
        })
        .collect();
    let get = |ini: &Ini, section: &str, key: &str| ini.get(section).and_then(|s| s.get(key)).cloned().unwrap_or_default();
    all.iter()
        .filter(|(_, src)| get(src, "Mail Account", "BackendName") == "pop")
        .filter_map(|(uid, src)| {
            let security = match get(src, "Security", "Method").as_str() {
                "ssl-on-alternate-port" => Security::Tls,
                "starttls-on-standard-port" => Security::Starttls,
                _ => return None, // glassmail only speaks encrypted POP
            };
            let identity = all.get(&get(src, "Mail Account", "IdentityUid"));
            let address = identity.map(|i| get(i, "Mail Identity", "Address")).filter(|a| !a.is_empty())
                .unwrap_or_else(|| get(src, "Authentication", "User"));
            // The identity names the SMTP server it sends with.
            let transport = identity.and_then(|i| all.get(&get(i, "Mail Submission", "TransportUid")));
            let smtp = transport.map(|t| Smtp {
                host: get(t, "Authentication", "Host"),
                username: get(t, "Authentication", "User"),
                port: get(t, "Authentication", "Port").parse().unwrap_or(465),
                security: if get(t, "Security", "Method") == "starttls-on-standard-port" { Security::Starttls } else { Security::Tls },
            });
            let keep_days = match get(src, "Pop3 Backend", "KeepOnServer").as_str() {
                "true" => get(src, "Pop3 Backend", "DeleteAfterDays").parse().unwrap_or(0),
                _ => 1,
            };
            let mut account = Account {
                    id: None,
                    protocol: Protocol::Pop3,
                    address,
                    name: identity.map(|i| get(i, "Mail Identity", "Name")).unwrap_or_default(),
                    host: get(src, "Authentication", "Host"),
                    port: get(src, "Authentication", "Port").parse().unwrap_or(995),
                    security,
                    username: get(src, "Authentication", "User"),
                    keep_days,
                    sync_to_server: true,
                    check_minutes: 5,
                    store: "mail".into(),
                    smtp: Smtp::default(),
                    auto_encrypt: None,
            };
            account.smtp = smtp.filter(|s| !s.host.is_empty()).unwrap_or_else(|| account.guess_smtp());
            Some(FoundAccount {
                app: "Evolution".into(),
                source: uid.clone(),
                has_password: secrets::evolution_password(uid).is_ok(),
                enabled: get(src, "Data Source", "Enabled") != "false",
                account,
            })
        })
        .collect()
}

fn ini(text: &str) -> Ini {
    let mut out = Ini::new();
    let mut section = String::new();
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_string();
        } else if let Some((k, v)) = line.split_once('=') {
            out.entry(section.clone()).or_default().insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

/// `text` with `key` in `[section]` set to `value`, everything else untouched.
fn set_ini(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut out = Vec::new();
    let (mut inside, mut done) = (false, false);
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if inside && !done {
                out.push(format!("{key}={value}"));
                done = true;
            }
            inside = t == format!("[{section}]");
        } else if inside && t.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            out.push(format!("{key}={value}"));
            done = true;
            continue;
        }
        out.push(line.to_string());
    }
    if inside && !done {
        out.push(format!("{key}={value}"));
    }
    out.join("\n") + "\n"
}

// ── Maildir and mbox stores ─────────────────────────────────────────────

/// (folder name, directory) for a Maildir++ tree.
fn maildir_folders(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    if root.join("cur").is_dir() {
        out.push(("Inbox".into(), root.to_path_buf()));
    }
    for e in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(folder) = name.strip_prefix('.')
            && !folder.contains('#')
            && e.path().join("cur").is_dir()
        {
            out.push((folder.to_string(), e.path()));
        }
    }
    out
}

/// Message files with their flags (`None` for mail still in `new/`).
fn maildir_files(dir: &Path) -> Vec<(PathBuf, Option<String>)> {
    let mut out = Vec::new();
    for (sub, in_cur) in [("cur", true), ("new", false)] {
        for e in fs::read_dir(dir.join(sub)).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let flags = in_cur.then(|| name.split_once(":2,").map(|(_, f)| f.to_string()).unwrap_or_default());
            out.push((e.path(), flags));
        }
    }
    out
}

fn count_maildir(dir: &Path) -> usize {
    maildir_files(dir).len()
}

/// Thunderbird's per-account mail folders (`Mail/<server>`), Flatpak included.
fn thunderbird_mail_dirs() -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    let profiles = dirs::home_dir().into_iter().flat_map(|home| {
        [home.join(".thunderbird"), home.join(".var/app/org.mozilla.Thunderbird/.thunderbird")]
    });
    #[cfg(windows)]
    let profiles = dirs::config_dir().map(|appdata| appdata.join("Thunderbird/Profiles")).into_iter();
    #[cfg(not(any(target_os = "linux", windows)))]
    let profiles = std::iter::empty::<PathBuf>();
    profiles
        .flat_map(|base| fs::read_dir(base).into_iter().flatten().flatten())
        .map(|profile| profile.path().join("Mail"))
        .flat_map(|mail| fs::read_dir(mail).into_iter().flatten().flatten())
        .map(|server| server.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// (folder name, mbox file) in a Thunderbird server folder; Trash is left out.
fn mbox_files(dir: &Path) -> Vec<(String, PathBuf)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let plain = !name.contains('.') && !name.starts_with('.');
            (plain && name != "Trash" && fs::metadata(e.path()).is_ok_and(|m| m.len() > 0)).then(|| (name, e.path()))
        })
        .collect()
}

fn count_mbox(file: &Path) -> usize {
    fs::read(file)
        .map(|b| b.split(|c| *c == b'\n').filter(|l| l.starts_with(b"From ")).count())
        .unwrap_or(0)
}

/// Thunderbird's per-message flags header (read, replied, flagged, deleted).
fn mozilla_status(raw: &[u8]) -> u32 {
    let head = &raw[..raw.len().min(8192)];
    String::from_utf8_lossy(head)
        .lines()
        .take_while(|l| !l.is_empty())
        .find_map(|l| l.strip_prefix("X-Mozilla-Status:").map(|v| u32::from_str_radix(v.trim(), 16).unwrap_or(0)))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabling_touches_only_enabled_in_data_source() {
        let text = "[Data Source]\nDisplayName=me\nEnabled=true\nParent=\n\n[Mail Account]\nBackendName=pop\nEnabled=true\n";
        let out = set_ini(text, "Data Source", "Enabled", "false");
        assert_eq!(out, "[Data Source]\nDisplayName=me\nEnabled=false\nParent=\n\n[Mail Account]\nBackendName=pop\nEnabled=true\n");
        let added = set_ini("[Data Source]\nDisplayName=me\n[Other]\nx=1\n", "Data Source", "Enabled", "false");
        assert_eq!(added, "[Data Source]\nDisplayName=me\nEnabled=false\n[Other]\nx=1\n");
    }

    /// What this machine has: `cargo test -- --ignored --nocapture detects`.
    #[test]
    #[ignore]
    fn detects_this_machine() {
        let d = detect();
        for a in &d.accounts {
            println!("account {} via {} ({}:{} {:?}) password saved: {} enabled: {}", a.account.address, a.app, a.account.host, a.account.port, a.account.security, a.has_password, a.enabled);
        }
        for s in &d.stores {
            println!("store {}: {} messages", s.label, s.messages);
        }
    }
}
