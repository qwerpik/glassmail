//! Access to a Maildir++ tree (Evolution's "On This Computer" store): the root
//! is Inbox and every `.Name` subdirectory is another folder. The only write is
//! [`set_flags`], which renames a file to change its flags, as the Maildir
//! format intends; nothing is ever deleted or rewritten.

use std::{
    fs,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Datelike, Local, TimeZone};
use mail_parser::{Address, Message, MessageParser, MimeHeaders, PartType};
use base64::Engine;
use serde::Serialize;

/// Evolution (Flatpak) keeps POP mail here.
const DEFAULT_ROOT: &str = ".var/app/org.gnome.Evolution/data/evolution/mail/local";
const FOLDER_ORDER: &[&str] = &["Inbox", "Drafts", "Sent", "Junk", "Trash", "Archive"];
const SNIPPET_CHARS: usize = 180;

#[derive(Serialize)]
pub struct Folder {
    name: String,
    total: usize,
    unread: usize,
}

#[derive(Serialize)]
pub struct Summary {
    id: String,
    from: String,
    subject: Option<String>,
    snippet: String,
    date: String,
    timestamp: i64,
    unread: bool,
    flagged: bool,
}

#[derive(Serialize)]
pub struct Full {
    id: String,
    subject: Option<String>,
    from_name: String,
    from_addr: String,
    to: String,
    date: String,
    html: Option<String>,
    /// The HTML asks for pictures from the internet (blocked until allowed).
    remote_images: bool,
    text: Option<String>,
    attachments: Vec<Attachment>,
}

#[derive(Serialize)]
pub struct Attachment {
    name: String,
    size: usize,
}

/// One message file: its stable key (the part before `:2,`) and its flags.
struct Entry {
    path: PathBuf,
    key: String,
    flags: String,
}

/// The Maildir to read: `GLASSMAIL_MAILDIR`, else glassmail's own store once
/// an account is set up, else a Maildir chosen in setup, else Evolution's.
pub fn root() -> PathBuf {
    if let Some(dir) = std::env::var_os("GLASSMAIL_MAILDIR") {
        return PathBuf::from(dir);
    }
    match crate::config::get() {
        Ok(c) if c.account.is_some() => crate::config::mail_dir(),
        Ok(crate::config::Config { maildir: Some(dir), .. }) => dir,
        _ => dirs::home_dir().unwrap_or_default().join(DEFAULT_ROOT),
    }
}

pub fn folders() -> Result<Vec<Folder>, String> {
    let root = root();
    if !root.join("cur").is_dir() {
        return Err(format!("No mailbox found at {}", root.display()));
    }
    let mut names = vec!["Inbox".to_string()];
    for dir in fs::read_dir(&root).map_err(|e| e.to_string())?.flatten() {
        let name = dir.file_name().to_string_lossy().into_owned();
        // `.#evolution` and friends are Evolution's own state, not folders.
        if let Some(name) = name.strip_prefix('.')
            && !name.contains('#')
            && dir.path().join("cur").is_dir()
        {
            names.push(name.to_string());
        }
    }
    let mut out: Vec<Folder> = names
        .into_iter()
        .map(|name| {
            let entries = folder_dir(&root, &name).map(|d| entries(&d)).unwrap_or_default();
            let unread = entries.iter().filter(|e| !e.flags.contains('S')).count();
            Folder { name, total: entries.len(), unread }
        })
        // Evolution always creates these two; hide them until they hold mail.
        .filter(|f| f.total > 0 || !matches!(f.name.as_str(), "Outbox" | "Templates"))
        .collect();
    let rank = |n: &str| FOLDER_ORDER.iter().position(|o| *o == n).unwrap_or(FOLDER_ORDER.len());
    out.sort_by(|a, b| rank(&a.name).cmp(&rank(&b.name)).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

pub fn list(folder: &str) -> Result<Vec<Summary>, String> {
    let dir = folder_dir(&root(), folder).ok_or_else(|| format!("Unknown folder {folder}"))?;
    let parser = MessageParser::default();
    let now = Local::now();
    let mut out: Vec<Summary> = entries(&dir)
        .into_iter()
        .filter_map(|e| {
            let raw = fs::read(&e.path).ok()?;
            let msg = parser.parse(&raw)?;
            let timestamp = msg.date().map(|d| d.to_timestamp()).unwrap_or_default();
            let (name, addr) = sender(&msg);
            Some(Summary {
                from: if name.is_empty() { addr } else { name },
                subject: subject(&msg),
                snippet: snippet(&msg),
                date: short_date(timestamp, &now),
                timestamp,
                unread: !e.flags.contains('S'),
                flagged: e.flags.contains('F'),
                id: e.key,
            })
        })
        .collect();
    out.sort_by_key(|m| std::cmp::Reverse(m.timestamp));
    Ok(out)
}

pub fn get(folder: &str, id: &str) -> Result<Full, String> {
    let (_, entry) = find(folder, id)?;
    let raw = fs::read(&entry.path).map_err(|e| e.to_string())?;
    let msg = MessageParser::default().parse(&raw).ok_or("Could not read this message")?;
    let (from_name, from_addr) = sender(&msg);
    let timestamp = msg.date().map(|d| d.to_timestamp()).unwrap_or_default();
    // Only a real text/html part counts as HTML; mail-parser would otherwise
    // convert a plain-text body to HTML for us.
    let mut html = msg.html_part(0).and_then(|p| match &p.body {
        PartType::Html(h) => Some(h.to_string()),
        _ => None,
    });
    let remote_images = html.as_deref().is_some_and(asks_for_remote_images);
    // Pictures sent inside the message (`cid:` links) are part of it, not
    // attachments: inline them as data URLs and leave them off the list.
    let mut inline = Vec::new();
    if let Some(h) = html.as_mut() {
        for (i, part) in msg.attachments().enumerate() {
            let Some(cid) = part.content_id().map(|c| c.trim_matches(['<', '>'])) else { continue };
            let link = format!("cid:{cid}");
            let Some(mime) = image_type(part) else { continue };
            if !cid.is_empty() && h.contains(&link) {
                let data = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(part.contents()));
                *h = h.replace(&link, &data);
                inline.push(i);
            }
        }
    }
    let text = if html.is_none() { msg.body_text(0).map(|t| t.into_owned()) } else { None };
    let attachments = msg
        .attachments()
        .enumerate()
        .filter(|(i, p)| !inline.contains(i) && (!p.is_message() || p.attachment_name().is_some()))
        .map(|(_, p)| Attachment {
            name: p.attachment_name().unwrap_or("Untitled").to_string(),
            size: p.len(),
        })
        .collect();
    Ok(Full {
        id: entry.key,
        subject: subject(&msg),
        from_name,
        from_addr,
        to: addresses(msg.to()),
        date: long_date(timestamp),
        html,
        remote_images,
        text,
        attachments,
    })
}

/// Does the HTML load pictures or backgrounds from the network?
fn asks_for_remote_images(html: &str) -> bool {
    let h = html.to_ascii_lowercase();
    ["src=\"http", "src='http", "src=http", "background=\"http", "background='http", "url(http", "url('http", "url(\"http"]
        .iter()
        .any(|p| h.contains(p))
}

/// `image/png` and the like for a picture part; None for anything else, so
/// only pictures are ever inlined.
fn image_type(part: &mail_parser::MessagePart) -> Option<String> {
    let ct = part.content_type()?;
    let sub = ct.subtype()?;
    (ct.ctype().eq_ignore_ascii_case("image") && sub.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
        .then(|| format!("image/{}", sub.to_ascii_lowercase()))
}

/// Adds and removes flags (`S` seen, `F` flagged) by renaming the message
/// file. A message still in `new/` moves to `cur/`, as the Maildir spec says.
pub fn set_flags(folder: &str, id: &str, add: &str, remove: &str) -> Result<(), String> {
    if !add.chars().chain(remove.chars()).all(|c| "FS".contains(c)) {
        return Err("Unsupported flag".into());
    }
    let (dir, entry) = find(folder, id)?;
    let mut flags: Vec<char> = entry.flags.chars().filter(|c| !remove.contains(*c)).chain(add.chars()).collect();
    flags.sort_unstable();
    flags.dedup();
    let target = dir.join("cur").join(format!("{}:2,{}", entry.key, flags.into_iter().collect::<String>()));
    if target != entry.path {
        fs::rename(&entry.path, &target).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn find(folder: &str, id: &str) -> Result<(PathBuf, Entry), String> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err("Bad message id".into());
    }
    let dir = folder_dir(&root(), folder).ok_or_else(|| format!("Unknown folder {folder}"))?;
    let entry = entries(&dir)
        .into_iter()
        .find(|e| e.key == id)
        .ok_or("This message was moved or deleted in another app")?;
    Ok((dir, entry))
}

/// `Inbox` is the Maildir root, anything else is `.Name`. Rejects names that
/// could leave the tree.
fn folder_dir(root: &Path, name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') || name.contains("..") {
        return None;
    }
    let dir = if name == "Inbox" { root.to_path_buf() } else { root.join(format!(".{name}")) };
    dir.join("cur").is_dir().then_some(dir)
}

fn entries(dir: &Path) -> Vec<Entry> {
    ["cur", "new"]
        .iter()
        .filter_map(|sub| fs::read_dir(dir.join(sub)).ok())
        .flatten()
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let (key, flags) = name.split_once(":2,").unwrap_or((&name, ""));
            Some(Entry { path: f.path(), key: key.to_string(), flags: flags.to_string() })
        })
        .collect()
}

fn subject(msg: &Message) -> Option<String> {
    msg.subject().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn sender(msg: &Message) -> (String, String) {
    let first = msg.from().and_then(Address::first);
    let name = first.and_then(|a| a.name()).unwrap_or_default().trim().trim_matches('"').to_string();
    let addr = first.and_then(|a| a.address()).unwrap_or_default().to_string();
    (name, addr)
}

fn addresses(list: Option<&Address>) -> String {
    list.map(|l| {
        l.iter()
            .map(|a| a.name().or(a.address()).unwrap_or_default().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    })
    .unwrap_or_default()
}

/// The first readable words of the body: quoted lines, bare URLs and the URL half
/// of `[text](url)` links dropped, common entities decoded, whitespace collapsed.
fn snippet(msg: &Message) -> String {
    let Some(body) = msg.body_text(0) else { return String::new() };
    let joined = body
        .lines()
        .filter(|l| !l.trim_start().starts_with('>'))
        .flat_map(str::split_whitespace)
        .filter_map(|w| {
            let w = w.split("](").next().unwrap_or(w).trim_start_matches('[').trim_end_matches(']');
            let bare = w.trim_matches(['(', ')', '<', '>']);
            let is_url = ["http://", "https://", "www.", "mailto:"].iter().any(|p| bare.starts_with(p));
            (!bare.is_empty() && !is_url).then_some(w)
        })
        .collect::<Vec<_>>()
        .join(" ");
    let decoded = [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
        .iter()
        .fold(joined, |s, (from, to)| s.replace(from, to));
    decoded.chars().take(SNIPPET_CHARS).collect()
}

fn local(ts: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(ts, 0).single()
}

/// List dates: `14:32`, `Yesterday`, `Mon`, `12 Oct`, `12 Oct 2025`.
fn short_date(ts: i64, now: &DateTime<Local>) -> String {
    let Some(d) = local(ts) else { return String::new() };
    let days = (now.date_naive() - d.date_naive()).num_days();
    match days {
        0 => d.format("%H:%M").to_string(),
        1 => "Yesterday".into(),
        2..=6 => d.format("%a").to_string(),
        _ if d.year() == now.year() => d.format("%-d %b").to_string(),
        _ => d.format("%-d %b %Y").to_string(),
    }
}

/// Reading-pane dates: `Today, 14:32` or `Mon 12 Oct 2026, 14:32`.
fn long_date(ts: i64) -> String {
    let Some(d) = local(ts) else { return String::new() };
    if d.date_naive() == Local::now().date_naive() {
        d.format("Today, %H:%M").to_string()
    } else {
        d.format("%a %-d %b %Y, %H:%M").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flags change by rename only; a message in `new/` moves to `cur/`.
    #[test]
    fn set_flags_renames() {
        let root = std::env::temp_dir().join(format!("glassmail-test-{}", std::process::id()));
        for sub in ["cur", "new", "tmp"] {
            fs::create_dir_all(root.join(sub)).unwrap();
        }
        fs::write(root.join("new/1700000000.1_1.host"), "Subject: hi\r\n\r\nbody").unwrap();
        // SAFETY: the only test that touches GLASSMAIL_MAILDIR.
        unsafe { std::env::set_var("GLASSMAIL_MAILDIR", &root) };
        let name = || fs::read_dir(root.join("cur")).unwrap().next().unwrap().unwrap().file_name();
        set_flags("Inbox", "1700000000.1_1.host", "S", "").unwrap();
        assert_eq!(name(), "1700000000.1_1.host:2,S");
        set_flags("Inbox", "1700000000.1_1.host", "F", "").unwrap();
        assert_eq!(name(), "1700000000.1_1.host:2,FS");
        set_flags("Inbox", "1700000000.1_1.host", "", "S").unwrap();
        assert_eq!(name(), "1700000000.1_1.host:2,F");
        assert!(set_flags("Inbox", "1700000000.1_1.host", "T", "").is_err());
        assert!(set_flags("../etc", "x", "S", "").is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    /// Smoke test against the real mailbox: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn reads_real_maildir() {
        for f in folders().unwrap() {
            let list = list(&f.name).unwrap();
            assert_eq!(list.len(), f.total);
            println!("{}: {} messages, {} unread", f.name, f.total, f.unread);
            if let Some(first) = list.first() {
                let full = get(&f.name, &first.id).unwrap();
                println!(
                    "  newest: {} | html={} text={} attachments={}",
                    first.date,
                    full.html.is_some(),
                    full.text.is_some(),
                    full.attachments.len()
                );
            }
            let (mut inline, mut remote) = (0, 0);
            for m in &list {
                let full = get(&f.name, &m.id).unwrap();
                inline += full.html.as_deref().map_or(0, |h| h.matches("data:image/").count());
                remote += full.remote_images as usize;
            }
            println!("  inline pictures: {inline}, messages with remote pictures: {remote}");
        }
    }
}
