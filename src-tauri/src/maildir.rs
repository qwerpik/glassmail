//! Access to Maildir++ trees: each account's own store, or one Maildir read as
//! it is (Evolution's "On This Computer" store by default). The root is Inbox
//! and every `.Name` subdirectory is another folder. Writes are renames (flags
//! and moves, as the Maildir format intends), new files in Sent and Drafts, and
//! deleting from Trash, Junk and Drafts.
//!
//! Headers and previews are parsed once per file and kept (in memory and in
//! `cache/messages.json`), so big folders list fast; conversations are built
//! from Message-ID, In-Reply-To and References across an account's folders.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use base64::Engine;
use chrono::{DateTime, Datelike, Local, TimeZone};
use mail_parser::{Address, HeaderValue, Message, MessageParser, MimeHeaders, PartType};
use serde::{Deserialize, Serialize};

use crate::{config, imap_sync::{Action, LocalChanges, Location}};

/// Evolution (Flatpak) keeps POP mail here.
const FOLDER_ORDER: &[&str] = &["Inbox", "Drafts", "Sent", "Junk", "Trash", "Archive"];
const SNIPPET_CHARS: usize = 180;

/// One Maildir glassmail shows: an account's own store, or a Maildir that
/// belongs to no account (`account` empty).
pub struct Source {
    pub account: String,
    pub root: PathBuf,
}

#[derive(Serialize)]
pub struct Mailbox {
    account: String,
    folders: Vec<Folder>,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct Folder {
    name: String,
    total: usize,
    unread: usize,
}

#[derive(Serialize, Clone)]
pub struct Summary {
    /// The account it belongs to (empty for a Maildir without one).
    account: String,
    id: String,
    folder: String,
    from: String,
    subject: Option<String>,
    snippet: String,
    date: String,
    timestamp: i64,
    unread: bool,
    flagged: bool,
    attachment: bool,
    /// Messages with the same `thread` are one conversation.
    thread: String,
    /// Its Message-ID (or file key): the same message in two folders shares it.
    #[serde(skip)]
    node: String,
}

#[derive(Serialize)]
pub struct Full {
    id: String,
    subject: Option<String>,
    from_name: String,
    from_addr: String,
    to: String,
    cc: String,
    date: String,
    html: Option<String>,
    /// The HTML asks for pictures from the internet (blocked until allowed).
    remote_images: bool,
    text: Option<String>,
    attachments: Vec<Attachment>,
    /// Encrypted and signed or not (OpenPGP).
    seal: crate::openpgp::Seal,
}

#[derive(Serialize)]
pub struct Attachment {
    /// Its place among the message's attachments, for opening or saving it.
    index: usize,
    name: String,
    size: usize,
}

/// One message file: its stable key before the flag separator, and its flags.
#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub key: String,
    pub flags: String,
}

/// What a list row and a conversation need from a message, parsed once.
#[derive(Serialize, Deserialize, Clone)]
struct Meta {
    from: String,
    subject: Option<String>,
    snippet: String,
    timestamp: i64,
    message_id: Option<String>,
    /// In-Reply-To and References: the messages this one answers.
    parents: Vec<String>,
    attachment: bool,
    /// Everyone it's from, to and copied to, as (name, address); None in a
    /// cache from before v0.7, so those messages are read again once.
    #[serde(default)]
    people: Option<Vec<(String, String)>>,
}

/// Meta per message key, per folder directory.
#[derive(Serialize, Deserialize, Default)]
struct Cache {
    folders: HashMap<String, HashMap<String, Meta>>,
    #[serde(skip)]
    dirty: bool,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(|| {
    let cache = fs::read(cache_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    Mutex::new(cache)
});

fn cache_file() -> PathBuf {
    config::data_dir().join("cache/messages.json")
}

/// The Maildirs to show: `GLASSMAIL_MAILDIR`, else every account's own store,
/// else a Maildir chosen in setup, else Evolution's.
pub fn sources() -> Vec<Source> {
    let one = |root: PathBuf| vec![Source { account: String::new(), root }];
    if let Some(dir) = std::env::var_os("GLASSMAIL_MAILDIR") {
        return one(PathBuf::from(dir));
    }
    match config::get() {
        Ok(c) if !c.accounts.is_empty() => {
            c.accounts.iter().map(|a| Source { account: a.address.clone(), root: config::mail_dir(a) }).collect()
        }
        Ok(config::Config { maildir: Some(dir), .. }) => one(dir),
        #[cfg(target_os = "linux")]
        _ => one(dirs::home_dir().unwrap_or_default().join(".var/app/org.gnome.Evolution/data/evolution/mail/local")),
        #[cfg(not(target_os = "linux"))]
        _ => Vec::new(),
    }
}

/// The Maildir of an account; an empty address means the first one. With
/// `GLASSMAIL_MAILDIR` set, that Maildir stands in for every account.
pub fn root(account: &str) -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("GLASSMAIL_MAILDIR") {
        return Ok(PathBuf::from(dir));
    }
    let all = sources();
    all.iter()
        .find(|s| s.account == account)
        .or_else(|| if account.is_empty() { all.first() } else { None })
        .map(|s| s.root.clone())
        .ok_or_else(|| format!("There's no account {account}"))
}

pub fn mailboxes() -> Vec<Mailbox> {
    sources()
        .into_iter()
        .map(|s| match folders(&s.root) {
            Ok(folders) => Mailbox { account: s.account, folders, error: None },
            // An account that hasn't fetched yet has an empty Inbox, not an error.
            Err(_) if !s.account.is_empty() => {
                Mailbox { account: s.account, folders: vec![Folder { name: "Inbox".into(), total: 0, unread: 0 }], error: None }
            }
            Err(e) => Mailbox { account: s.account, folders: Vec::new(), error: Some(e) },
        })
        .collect()
}

fn folders(root: &Path) -> Result<Vec<Folder>, String> {
    if !root.join("cur").is_dir() {
        return Err(format!("No mailbox found at {}", root.display()));
    }
    let mut out: Vec<Folder> = folder_dirs(root)
        .into_iter()
        .map(|(name, dir)| {
            let entries = entries(&dir);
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

/// Every folder of a Maildir++ tree with its directory, Inbox first.
pub fn folder_dirs(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = vec![("Inbox".to_string(), root.to_path_buf())];
    for dir in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = dir.file_name().to_string_lossy().into_owned();
        // `.#evolution` and friends are Evolution's own state, not folders.
        if let Some(name) = name.strip_prefix('.')
            && !name.contains('#')
            && dir.path().join("cur").is_dir()
        {
            out.push((name.to_string(), dir.path()));
        }
    }
    out
}

pub fn list(account: &str, folder: &str) -> Result<Vec<Summary>, String> {
    let root = root(account)?;
    let dir = folder_dir(&root, folder).ok_or_else(|| format!("Unknown folder {folder}"))?;
    let threads = threads(&root);
    let now = Local::now();
    let mut out: Vec<Summary> =
        metas(&dir).into_iter().map(|(e, m)| summary(account, folder, e, m, &threads, &now)).collect();
    out.sort_by_key(|m| std::cmp::Reverse(m.timestamp));
    save_cache();
    Ok(out)
}

/// The account name that stands for all of them (the unified Inbox and the like).
pub const ALL: &str = "*";

/// A folder of every account at once, newest first. A conversation stays
/// within its account, so the same thread in two accounts is two rows.
pub fn list_all(folder: &str) -> Result<Vec<Summary>, String> {
    let mut out = Vec::new();
    for source in sources() {
        if folder_dir(&source.root, folder).is_none() {
            continue;
        }
        out.extend(list(&source.account, folder)?.into_iter().map(|mut s| {
            s.thread = format!("{}\u{1}{}", s.account, s.thread);
            s
        }));
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.timestamp));
    Ok(out)
}

/// Search results from every account, newest first.
pub fn merge_all(mut lists: Vec<Vec<Summary>>) -> Vec<Summary> {
    let mut out: Vec<Summary> = lists.drain(..).flatten().collect();
    for s in &mut out {
        s.thread = format!("{}\u{1}{}", s.account, s.thread);
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.timestamp));
    out
}

/// Summaries for some messages, given as (folder, key), in the order given
/// (search results, which can come from several folders).
pub fn summaries(account: &str, hits: &[(String, String)]) -> Result<Vec<Summary>, String> {
    let root = root(account)?;
    let threads = threads(&root);
    let now = Local::now();
    let folders: HashSet<&str> = hits.iter().map(|(f, _)| f.as_str()).collect();
    let mut found: HashMap<(String, String), Summary> = HashMap::new();
    for folder in folders {
        let Some(dir) = folder_dir(&root, folder) else { continue };
        found.extend(metas(&dir).into_iter().map(|(e, m)| summary(account, folder, e, m, &threads, &now)).map(|s| ((s.folder.clone(), s.id.clone()), s)));
    }
    save_cache();
    Ok(hits.iter().filter_map(|hit| found.remove(hit)).collect())
}

/// Every message of the conversation `id` belongs to, oldest first, from all
/// of the account's folders; Trash and Junk only when that's where it is.
pub fn conversation(account: &str, folder: &str, id: &str) -> Result<Vec<Summary>, String> {
    let root = root(account)?;
    let threads = threads(&root);
    let now = Local::now();
    let mut all = Vec::new();
    for (name, dir) in folder_dirs(&root) {
        if name != folder && matches!(name.as_str(), "Trash" | "Junk") {
            continue;
        }
        all.extend(metas(&dir).into_iter().map(|(e, m)| summary(account, &name, e, m, &threads, &now)));
    }
    save_cache();
    let thread = all
        .iter()
        .find(|m| m.folder == folder && m.id == id)
        .map(|m| m.thread.clone())
        .ok_or("This message was moved or deleted in another app")?;
    all.retain(|m| m.thread == thread);
    // File keys start with the delivery time: the order when dates are equal or missing.
    all.sort_by(|a, b| a.timestamp.cmp(&b.timestamp).then_with(|| a.id.cmp(&b.id)));
    // A copy in two folders (Sent and Inbox, say) shows once.
    let mut seen = HashSet::new();
    all.retain(|m| seen.insert(m.node.clone()));
    Ok(all)
}

fn summary(account: &str, folder: &str, e: Entry, m: Meta, threads: &HashMap<String, String>, now: &DateTime<Local>) -> Summary {
    let node = node(&e.key, &m);
    Summary {
        account: account.to_string(),
        thread: threads.get(&node).cloned().unwrap_or_else(|| node.clone()),
        node,
        folder: folder.to_string(),
        from: m.from,
        subject: m.subject,
        snippet: m.snippet,
        date: short_date(m.timestamp, now),
        timestamp: m.timestamp,
        unread: !e.flags.contains('S'),
        flagged: e.flags.contains('F'),
        attachment: m.attachment,
        id: e.key,
    }
}

/// A message's name in the conversation graph: its Message-ID, else its file key.
fn node(key: &str, m: &Meta) -> String {
    m.message_id.clone().unwrap_or_else(|| format!("key:{key}"))
}

/// Conversation of every message in the account: node → the conversation's
/// name (union-find over the reply links).
fn threads(root: &Path) -> HashMap<String, String> {
    let mut parent: HashMap<String, String> = HashMap::new();
    fn find(parent: &mut HashMap<String, String>, x: &str) -> String {
        let mut at = x.to_string();
        while let Some(up) = parent.get(&at).filter(|p| **p != at).cloned() {
            at = up;
        }
        // Point everything on the way straight at the root.
        let mut x = x.to_string();
        while let Some(up) = parent.get(&x).filter(|p| **p != at).cloned() {
            parent.insert(x, at.clone());
            x = up;
        }
        at
    }
    for (_, dir) in folder_dirs(root) {
        for (e, m) in metas(&dir) {
            let me = node(&e.key, &m);
            let mine = find(&mut parent, &me);
            parent.entry(me.clone()).or_insert_with(|| me.clone());
            for p in &m.parents {
                let theirs = find(&mut parent, p);
                parent.entry(p.clone()).or_insert_with(|| p.clone());
                let mine = find(&mut parent, &mine);
                if mine != theirs {
                    // The smaller name wins, so a conversation's name doesn't depend on order.
                    let (keep, drop) = if mine < theirs { (mine, theirs) } else { (theirs, mine) };
                    parent.insert(drop, keep);
                }
            }
        }
    }
    let nodes: Vec<String> = parent.keys().cloned().collect();
    nodes.into_iter().map(|n| (n.clone(), find(&mut parent, &n))).collect()
}

/// The folder's messages with their meta, parsing only files not seen before.
fn metas(dir: &Path) -> Vec<(Entry, Meta)> {
    let entries = entries(dir);
    let Ok(mut cache) = CACHE.lock() else { return Vec::new() };
    let cache = &mut *cache;
    let slot = cache.folders.entry(dir.to_string_lossy().into_owned()).or_default();
    let mut out = Vec::with_capacity(entries.len());
    let mut changed = false;
    for e in entries {
        let meta = match slot.get(&e.key) {
            Some(m) if m.people.is_some() => m.clone(),
            _ => {
                let Some(m) = fs::read(&e.path).ok().and_then(|raw| parse_meta(&raw)) else { continue };
                slot.insert(e.key.clone(), m.clone());
                changed = true;
                m
            }
        };
        out.push((e, meta));
    }
    if slot.len() != out.len() {
        let present: HashSet<&str> = out.iter().map(|(e, _)| e.key.as_str()).collect();
        slot.retain(|k, _| present.contains(k.as_str()));
        changed = true;
    }
    cache.dirty |= changed;
    out
}

fn parse_meta(raw: &[u8]) -> Option<Meta> {
    let msg = MessageParser::default().parse(raw)?;
    let (name, addr) = sender(&msg);
    let mut parents: Vec<String> = ids(msg.references());
    for id in ids(msg.in_reply_to()) {
        if !parents.contains(&id) {
            parents.push(id);
        }
    }
    Some(Meta {
        from: if name.is_empty() { addr } else { name },
        subject: subject(&msg),
        snippet: if is_encrypted(&msg) { ENCRYPTED.into() } else { snippet(&msg) },
        timestamp: msg.date().map(|d| d.to_timestamp()).unwrap_or_default(),
        message_id: msg.message_id().map(|id| id.trim().to_string()).filter(|id| !id.is_empty()),
        parents,
        attachment: msg.attachments().any(|p| p.attachment_name().is_some() && p.content_id().is_none()),
        people: Some(
            [msg.from(), msg.to(), msg.cc()]
                .into_iter()
                .flatten()
                .flat_map(|list| list.iter())
                .filter_map(|a| {
                    let address = a.address()?.trim().to_string();
                    let name = a.name().unwrap_or_default().trim().trim_matches('"').to_string();
                    address.contains('@').then_some((name, address))
                })
                .collect(),
        ),
    })
}

/// Someone you've had mail from or written to, for address suggestions.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Contact {
    pub name: String,
    pub address: String,
}

/// Everyone in the mail, people you've written to first, then by how often and
/// how lately they turn up. Your own addresses and no-reply senders are left out.
pub fn contacts(own: &[String]) -> Vec<Contact> {
    struct Seen {
        name: String,
        named_at: i64,
        score: u32,
        last: i64,
    }
    let own: HashSet<String> = own.iter().map(|a| a.to_lowercase()).collect();
    let mut seen: HashMap<String, Seen> = HashMap::new();
    for source in sources() {
        for (folder, dir) in folder_dirs(&source.root) {
            if matches!(folder.as_str(), "Trash" | "Junk") {
                continue;
            }
            // In Sent and Drafts the people are the ones you write to.
            let written = matches!(folder.as_str(), "Sent" | "Drafts");
            for (_, meta) in metas(&dir) {
                for (i, (name, address)) in meta.people.iter().flatten().enumerate() {
                    let key = address.to_lowercase();
                    if own.contains(&key) || unanswerable(&key) || (written && i == 0) {
                        continue;
                    }
                    let s = seen.entry(key).or_insert(Seen { name: String::new(), named_at: i64::MIN, score: 0, last: i64::MIN });
                    s.score += if written { 5 } else { 1 };
                    s.last = s.last.max(meta.timestamp);
                    if !name.is_empty() && !name.eq_ignore_ascii_case(address) && meta.timestamp >= s.named_at {
                        s.name = name.clone();
                        s.named_at = meta.timestamp;
                    }
                }
            }
        }
    }
    save_cache();
    let mut list: Vec<(String, Seen)> = seen.into_iter().collect();
    list.sort_by(|(a, x), (b, y)| y.score.cmp(&x.score).then(y.last.cmp(&x.last)).then(a.cmp(b)));
    list.into_iter().map(|(address, s)| Contact { name: s.name, address }).collect()
}

/// Addresses nobody can write back to.
fn unanswerable(address: &str) -> bool {
    let local = address.split('@').next().unwrap_or_default();
    ["noreply", "no-reply", "no_reply", "donotreply", "do-not-reply", "mailer-daemon", "bounce", "notifications"]
        .iter()
        .any(|word| local.contains(word))
}

/// Message ids in a References or In-Reply-To header.
fn ids(header: &HeaderValue) -> Vec<String> {
    match header {
        HeaderValue::Text(t) => vec![t.trim().to_string()],
        HeaderValue::TextList(list) => list.iter().map(|t| t.trim().to_string()).collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .filter(|id| !id.is_empty())
    .collect()
}

/// Writes the parsed meta to disk when something changed, for a fast next start.
fn save_cache() {
    let Ok(mut cache) = CACHE.lock() else { return };
    if !cache.dirty {
        return;
    }
    cache.dirty = false;
    let file = cache_file();
    let Ok(bytes) = serde_json::to_vec(&*cache) else { return };
    if let Some(dir) = file.parent()
        && fs::create_dir_all(dir).is_ok()
    {
        let tmp = file.with_extension("json.tmp");
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(tmp, file);
        }
    }
}

pub fn get(account: &str, folder: &str, id: &str) -> Result<Full, String> {
    let stored = raw(account, folder, id)?;
    crate::openpgp::learn(&stored);
    let (raw, seal) = crate::openpgp::open(&stored);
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
        .map(|(index, p)| Attachment {
            index,
            name: p.attachment_name().unwrap_or("Untitled").to_string(),
            size: p.len(),
        })
        .collect();
    Ok(Full {
        id: id.to_string(),
        subject: subject(&msg),
        from_name,
        from_addr,
        to: addresses(msg.to()),
        cc: addresses(msg.cc()),
        date: long_date(timestamp),
        html,
        remote_images,
        text,
        attachments,
        seal,
    })
}

/// A message as it reads: decrypted when it came encrypted to one of your keys.
pub fn readable(account: &str, folder: &str, id: &str) -> Result<Vec<u8>, String> {
    Ok(crate::openpgp::open(&raw(account, folder, id)?).0)
}

/// A message's bytes as stored.
pub fn raw(account: &str, folder: &str, id: &str) -> Result<Vec<u8>, String> {
    let (_, entry) = find(&root(account)?, folder, id)?;
    fs::read(&entry.path).map_err(|e| e.to_string())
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


/// Moves messages to another folder, preserving their flags. Returns the
/// destination keys in input order, assigning fresh keys on collision.
pub fn move_to(account: &str, folder: &str, ids: &[String], to: &str) -> Result<Vec<String>, String> {
    let mut changes = LocalChanges::for_address(account)?;
    move_with_changes(&root(account)?, folder, ids, to, changes.as_mut())
}

pub(crate) fn move_between(root: &Path, folder: &str, ids: &[String], to: &str) -> Result<Vec<String>, String> {
    move_with_changes(root, folder, ids, to, None)
}

pub(crate) fn move_with_changes(
    root: &Path, folder: &str, ids: &[String], to: &str, mut changes: Option<&mut LocalChanges>,
) -> Result<Vec<String>, String> {
    let to = to.trim();
    let invalid_windows = cfg!(windows) && (to.contains([':', '*', '?', '"', '<', '>', '|'])
        || to.chars().any(char::is_control) || to.ends_with('.') || to.eq_ignore_ascii_case(folder));
    if to.is_empty() || to.contains(['/', '\\', '#']) || to.starts_with('.') || to.contains("..") || to == folder || invalid_windows {
        return Err(format!("Can't move to “{to}”"));
    }
    // Other moves can bring in the same key with a different flag suffix.
    static MOVE_LOCK: Mutex<()> = Mutex::new(());
    let _guard = MOVE_LOCK.lock().map_err(|e| e.to_string())?;
    let target = crate::store::folder(root, to);
    let source = folder_dir(root, folder).ok_or_else(|| format!("Unknown folder {folder}"))?;
    if source == target {
        return Err(format!("Can't move to “{to}”"));
    }
    let mut source_entries: HashMap<_, _> = entries(&source).into_iter().map(|e| (e.key.clone(), e)).collect();
    let messages: Vec<_> = ids.iter()
        .map(|id| source_entries.remove(id).ok_or("This message was moved or deleted in another app"))
        .collect::<Result<_, _>>()?;
    crate::store::ensure(&target).map_err(|e| e.to_string())?;
    let mut occupied: HashSet<_> = entries(&target).into_iter().map(|e| e.key).collect();
    let mut moved = Vec::with_capacity(ids.len());
    for entry in messages {
        let sub = entry.path.parent().and_then(Path::file_name).ok_or("Bad message path")?;
        let name = entry.path.file_name().ok_or("Bad message path")?;
        let dir = target.join(sub);
        let mut key = entry.key.clone();
        let mut destination = dir.join(name);
        loop {
            if !occupied.contains(&key) {
                let action = Action::Move { to: Location { folder: crate::store::folder_name(to), key: key.clone() } };
                match LocalChanges::apply(changes.as_deref_mut(), folder, &entry, action, || {
                    rename_noreplace(&entry.path, &destination)
                }) {
                    Ok(()) => break,
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.to_string()),
                }
            }
            key = format!("{}.glassmail", uuid::Uuid::new_v4());
            destination = if name.to_string_lossy().contains(crate::store::FLAG_SEPARATOR) {
                dir.join(format!("{key}{}{}", crate::store::FLAG_SEPARATOR, entry.flags))
            } else {
                dir.join(&key)
            };
        }
        occupied.insert(key.clone());
        moved.push(key);
    }
    Ok(moved)
}

fn rename_noreplace(source: &Path, target: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use rustix::{fs::{CWD, RenameFlags, renameat_with}, io::Errno};
        match renameat_with(CWD, source, CWD, target, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            Err(Errno::NOSYS | Errno::INVAL | Errno::OPNOTSUPP) => {}
            Err(e) => return Err(e.into()),
        }
    }
    fs::hard_link(source, target)?;
    if let Err(e) = fs::remove_file(source)
        && e.kind() != io::ErrorKind::NotFound
    {
        let _ = fs::remove_file(target);
        return Err(e);
    }
    Ok(())
}

/// Deletes every message in Trash or Junk for good. Returns how many.
pub fn empty(account: &str, folder: &str) -> Result<usize, String> {
    if folder != "Trash" && folder != "Junk" {
        return Err("Only Trash and Junk can be emptied".into());
    }
    let mut changes = LocalChanges::for_address(account)?;
    empty_with_changes(&root(account)?, folder, changes.as_mut())
}

pub(crate) fn empty_with_changes(root: &Path, folder: &str, changes: Option<&mut LocalChanges>) -> Result<usize, String> {
    let dir = folder_dir(root, folder).ok_or_else(|| format!("There's no {folder} folder"))?;
    let all = entries(&dir);
    LocalChanges::delete_files(changes, folder, &all).map_err(|e| e.to_string())?;
    Ok(all.len())
}

/// Deletes one draft for good (a sent or discarded one).
pub fn remove_draft(account: &str, id: &str) -> Result<(), String> {
    let (_, entry) = find(&root(account)?, "Drafts", id)?;
    fs::remove_file(&entry.path).map_err(|e| e.to_string())
}

/// Deletes a draft after SMTP has confirmed delivery.
pub fn remove_sent_draft(account: &str, id: &str) -> Result<(), String> {
    let mut changes = LocalChanges::for_address(account)?;
    remove_sent_draft_with_changes(&root(account)?, id, changes.as_mut())
}

pub(crate) fn remove_sent_draft_with_changes(root: &Path, id: &str, changes: Option<&mut LocalChanges>) -> Result<(), String> {
    let (_, entry) = find(root, "Drafts", id)?;
    LocalChanges::apply(changes, "Drafts", &entry, Action::Delete, || fs::remove_file(&entry.path))
        .map_err(|e| e.to_string())
}

/// Stores a message glassmail wrote (Sent, Drafts) and returns its id.
pub fn add(account: &str, folder: &str, raw: &[u8], flags: &str) -> Result<String, String> {
    let dir = crate::store::folder(&root(account)?, folder);
    crate::store::deliver(&dir, raw, Some(flags)).map_err(|e| e.to_string())
}

/// An attachment's file name and bytes.
pub fn attachment(account: &str, folder: &str, id: &str, index: usize) -> Result<(String, Vec<u8>), String> {
    let raw = readable(account, folder, id)?;
    let msg = MessageParser::default().parse(&raw).ok_or("Could not read this message")?;
    let part = msg.attachments().nth(index).ok_or("This attachment is gone")?;
    let name = part.attachment_name().unwrap_or("attachment").to_string();
    Ok((name, part.contents().to_vec()))
}

/// Adds and removes flags (`S` seen, `F` flagged, `R` replied, `P` forwarded)
/// by renaming the message file. A message still in `new/` moves to `cur/`,
/// as the Maildir spec says.
pub fn set_flags(account: &str, folder: &str, id: &str, add: &str, remove: &str) -> Result<(), String> {
    if !add.chars().chain(remove.chars()).all(|c| "FPRS".contains(c)) {
        return Err("Unsupported flag".into());
    }
    let mut changes = LocalChanges::for_address(account)?;
    let (dir, entry) = find(&root(account)?, folder, id)?;
    let synced = add.chars().chain(remove.chars()).any(|c| "FRS".contains(c));
    change_flags(&dir, folder, &entry, add, remove, changes.as_mut().filter(|_| synced))
}

pub(crate) fn change_flags(
    dir: &Path, folder: &str, entry: &Entry, add: &str, remove: &str, changes: Option<&mut LocalChanges>,
) -> Result<(), String> {
    let mut flags: Vec<char> = entry.flags.chars().filter(|c| !remove.contains(*c)).chain(add.chars()).collect();
    flags.sort_unstable();
    flags.dedup();
    let flags: String = flags.into_iter().collect();
    let separator = crate::store::FLAG_SEPARATOR;
    let target = dir.join("cur").join(format!("{}{separator}{flags}", entry.key));
    let synced = |flags: &str| flags.chars().filter(|c| "FRS".contains(*c)).collect::<String>();
    let action = Action::Flags { add: synced(add), remove: synced(remove) };
    LocalChanges::apply(changes, folder, entry, action, || {
        if target != entry.path { fs::rename(&entry.path, &target) } else { Ok(()) }
    }).map_err(|e| e.to_string())
}

fn find(root: &Path, folder: &str, id: &str) -> Result<(PathBuf, Entry), String> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err("Bad message id".into());
    }
    let dir = folder_dir(root, folder).ok_or_else(|| format!("Unknown folder {folder}"))?;
    let entry = entries(&dir)
        .into_iter()
        .find(|e| e.key == id)
        .ok_or("This message was moved or deleted in another app")?;
    Ok((dir, entry))
}

/// `Inbox` is the Maildir root, anything else is `.Name`. Rejects names that
/// could leave the tree.
pub fn folder_dir(root: &Path, name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') || name.contains("..") {
        return None;
    }
    let dir = if name == "Inbox" { root.to_path_buf() } else { root.join(format!(".{name}")) };
    dir.join("cur").is_dir().then_some(dir)
}

pub fn entries(dir: &Path) -> Vec<Entry> {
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
            let (key, flags) = name.split_once(crate::store::FLAG_SEPARATOR).unwrap_or((&name, ""));
            Some(Entry { path: f.path(), key: key.to_string(), flags: flags.to_string() })
        })
        .collect()
}

fn subject(msg: &Message) -> Option<String> {
    msg.subject().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

pub fn sender(msg: &Message) -> (String, String) {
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
/// The list's preview for an encrypted message (the interface words it).
pub const ENCRYPTED: &str = "\u{1}encrypted";

fn is_encrypted(msg: &Message) -> bool {
    msg.content_type().is_some_and(|c| c.ctype().eq_ignore_ascii_case("multipart") && c.subtype().is_some_and(|s| s.eq_ignore_ascii_case("encrypted")))
        || msg.body_text(0).is_some_and(|t| t.contains("-----BEGIN PGP MESSAGE-----"))
}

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

/// A date as quoted in replies and forwards: `Mon 12 Oct 2026, 14:32`,
/// or `12.10.2026, 14:32` in Polish.
pub fn full_date(ts: i64) -> String {
    let format = if config::polish() { "%d.%m.%Y, %H:%M" } else { "%a %-d %b %Y, %H:%M" };
    local(ts).map(|d| d.format(format).to_string()).unwrap_or_default()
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

    /// Flags change by rename only (a message in `new/` moves to `cur/`), moves
    /// keep the id and flags, only Trash and Junk can be emptied, and replies
    /// join their conversation across folders. One test, since it points
    /// GLASSMAIL_MAILDIR and GLASSMAIL_DATA_DIR at its own folders.
    #[test]
    fn flags_moves_emptying_and_conversations() {
        let root = std::env::temp_dir().join(format!("glassmail-test-{}", std::process::id()));
        let sep = crate::store::FLAG_SEPARATOR;
        for sub in ["cur", "new", "tmp", ".Sent/cur", ".Sent/new", ".Sent/tmp"] {
            fs::create_dir_all(root.join(sub)).unwrap();
        }
        fs::write(root.join("new/1700000000.1_1.host"), "From: Anna Nowak <anna@x.pl>\r\nTo: me@x.pl\r\nMessage-ID: <a@x>\r\nSubject: hi\r\n\r\nbody").unwrap();
        fs::write(
            root.join(format!(".Sent/cur/1700000100.1_2.host{sep}S")),
            "From: me@x.pl\r\nTo: Bob <bob@y.com>, anna@x.pl\r\nMessage-ID: <b@x>\r\nIn-Reply-To: <a@x>\r\nSubject: Re: hi\r\n\r\nreply",
        )
        .unwrap();
        fs::write(root.join(format!("cur/1700000200.1_3.host{sep}")), "From: anna@x.pl\r\nMessage-ID: <c@x>\r\nReferences: <a@x> <b@x>\r\nSubject: Re: hi\r\n\r\nagain").unwrap();
        fs::write(root.join(format!("cur/1700000300.1_4.host{sep}")), "From: Shop <noreply@z.com>\r\nMessage-ID: <d@x>\r\nSubject: other\r\n\r\nalone").unwrap();
        // SAFETY: the only test that touches these variables.
        unsafe {
            std::env::set_var("GLASSMAIL_MAILDIR", &root);
            std::env::set_var("GLASSMAIL_DATA_DIR", root.join("data"));
        }

        let inbox = list("", "Inbox").unwrap();
        let thread = |key: &str| inbox.iter().find(|m| m.id == key).unwrap().thread.clone();
        assert_eq!(thread("1700000000.1_1.host"), thread("1700000200.1_3.host"));
        assert_ne!(thread("1700000000.1_1.host"), thread("1700000300.1_4.host"));
        let talk = conversation("", "Inbox", "1700000200.1_3.host").unwrap();
        assert_eq!(talk.iter().map(|m| m.folder.as_str()).collect::<Vec<_>>(), ["Inbox", "Sent", "Inbox"]);
        // People written to come first; you and no-reply senders don't come at all; the latest name wins.
        let people = contacts(&["Me@x.pl".into()]);
        let pair = |c: &Contact| (c.name.clone(), c.address.clone());
        assert_eq!(
            people.iter().map(pair).collect::<Vec<_>>(),
            [("Anna Nowak".to_string(), "anna@x.pl".to_string()), ("Bob".to_string(), "bob@y.com".to_string())]
        );

        let id = "1700000000.1_1.host";
        let ids = [id.to_string()];
        let name = |dir: &str| fs::read_dir(root.join(dir)).unwrap().flatten().map(|e| e.file_name()).find(|n| n.to_string_lossy().starts_with("1700000000")).unwrap();
        set_flags("", "Inbox", id, "S", "").unwrap();
        assert_eq!(name("cur"), std::ffi::OsString::from(format!("{id}{sep}S")));
        set_flags("", "Inbox", id, "F", "").unwrap();
        assert_eq!(name("cur"), std::ffi::OsString::from(format!("{id}{sep}FS")));
        set_flags("", "Inbox", id, "", "S").unwrap();
        assert_eq!(name("cur"), std::ffi::OsString::from(format!("{id}{sep}F")));
        assert!(set_flags("", "Inbox", id, "T", "").is_err());
        assert!(set_flags("", "../etc", "x", "S", "").is_err());

        move_to("", "Inbox", &ids, "Archive").unwrap();
        assert_eq!(name(".Archive/cur"), std::ffi::OsString::from(format!("{id}{sep}F")));
        assert_eq!(list("", "Archive").unwrap().len(), 1);
        move_to("", "Archive", &ids, "Trash").unwrap();
        assert!(move_to("", "Trash", &ids, "../escape").is_err());
        assert!(empty("", "Inbox").is_err());
        assert_eq!(empty("", "Trash").unwrap(), 1);
        assert!(list("", "Trash").unwrap().is_empty());
        assert!(cache_file().is_file());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn move_keeps_colliding_messages_and_returns_keys_for_undo() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let archive = crate::store::folder(root, "Archive");
        crate::store::ensure(root).unwrap();
        crate::store::ensure(&archive).unwrap();
        let sep = crate::store::FLAG_SEPARATOR;
        fs::write(root.join(format!("cur/same{sep}S")), "moving").unwrap();
        fs::write(archive.join(format!("cur/same{sep}S")), "already here").unwrap();
        fs::write(root.join("new/other"), "second").unwrap();
        fs::write(archive.join(format!("cur/other{sep}F")), "different flags").unwrap();
        let ids = ["same".into(), "other".into()];
        let moved = move_between(root, "Inbox", &ids, "Archive").unwrap();
        assert_ne!(moved[0], ids[0]);
        assert_ne!(moved[1], ids[1]);
        assert_eq!(fs::read_to_string(archive.join(format!("cur/same{sep}S"))).unwrap(), "already here");
        assert_eq!(fs::read_to_string(archive.join(format!("cur/other{sep}F"))).unwrap(), "different flags");
        assert_eq!(fs::read_to_string(archive.join(format!("cur/{}{sep}S", moved[0]))).unwrap(), "moving");
        assert_eq!(fs::read_to_string(archive.join("new").join(&moved[1])).unwrap(), "second");
        assert_eq!(move_between(root, "Archive", &moved, "Inbox").unwrap(), moved);
        assert_eq!(fs::read_to_string(root.join(format!("cur/{}{sep}S", moved[0]))).unwrap(), "moving");
        assert_eq!(fs::read_to_string(root.join("new").join(&moved[1])).unwrap(), "second");
    }

    /// What one account lists: `GLASSMAIL_CONFIG_DIR=… GLASSMAIL_DATA_DIR=… GM_ACCOUNT=… cargo test -- --ignored --nocapture lists_an_account`.
    #[test]
    #[ignore]
    fn lists_an_account() {
        let account = std::env::var("GM_ACCOUNT").unwrap();
        println!("root {:?}", root(&account));
        for m in list(&account, "Inbox").unwrap() {
            println!("{} {} {:?}", m.id, m.from, m.subject);
        }
    }

    /// Smoke test against the real mailbox: `cargo test -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn reads_real_maildir() {
        for b in mailboxes() {
            for f in b.folders {
                let list = list(&b.account, &f.name).unwrap();
                assert_eq!(list.len(), f.total);
                let threads: HashSet<&str> = list.iter().map(|m| m.thread.as_str()).collect();
                println!("{}: {} messages in {} conversations, {} unread", f.name, f.total, threads.len(), f.unread);
                if let Some(first) = list.first() {
                    let full = get(&b.account, &f.name, &first.id).unwrap();
                    println!("  newest: {} | html={} text={} attachments={}", first.date, full.html.is_some(), full.text.is_some(), full.attachments.len());
                }
            }
        }
    }
}
