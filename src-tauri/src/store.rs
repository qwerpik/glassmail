//! Writing into glassmail's own Maildir: delivery through `tmp/` and a rename,
//! as the Maildir spec says, and the message keys that keep fetches and
//! imports from ever storing the same message twice.

use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use mail_parser::MessageParser;

static DELIVERED: AtomicU64 = AtomicU64::new(0);

// Windows reserves ':' for alternate data streams. Keep Unix Maildir names as-is.
#[cfg(windows)]
pub const FLAG_SEPARATOR: &str = "!2,";
#[cfg(not(windows))]
pub const FLAG_SEPARATOR: &str = ":2,";

pub fn ensure(dir: &Path) -> io::Result<()> {
    for sub in ["cur", "new", "tmp"] {
        fs::create_dir_all(dir.join(sub))?;
    }
    Ok(())
}

/// `Inbox` is the root; other folders are `.Name` (Maildir++), with any dot
/// in the name replaced so it can't make a subfolder.
pub fn folder(root: &Path, name: &str) -> PathBuf {
    let name = folder_name(name);
    if name == "Inbox" { root.to_path_buf() } else { root.join(format!(".{name}")) }
}

pub(crate) fn folder_name(name: &str) -> String {
    if name.eq_ignore_ascii_case("inbox") {
        "Inbox".to_string()
    } else {
        name.replace(['.', '/', '\\'], "_")
    }
}

/// Stores a message and returns its key. No flags: it lands in `new/` as just
/// arrived. Flags (`S`, `RS`, …): it goes to `cur/` with them, as an imported
/// message would.
pub fn deliver(dir: &Path, raw: &[u8], flags: Option<&str>) -> io::Result<String> {
    ensure(dir)?;
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let n = DELIVERED.fetch_add(1, Ordering::Relaxed);
    let base = format!("{secs}.{}_{n}.glassmail", std::process::id());
    let tmp = dir.join("tmp").join(&base);
    fs::write(&tmp, raw)?;
    let target = match flags {
        None => dir.join("new").join(&base),
        Some(f) => dir.join("cur").join(format!("{base}{FLAG_SEPARATOR}{f}")),
    };
    fs::rename(tmp, target)?;
    Ok(base)
}

/// What makes two copies the same message: its Message-ID, or for the rare
/// message without one, a hash of its bytes.
pub fn key(raw: &[u8]) -> String {
    message_id(raw)
        .map(|id| format!("id:{id}"))
        .unwrap_or_else(|| {
            let mut h = DefaultHasher::new();
            raw.hash(&mut h);
            format!("hash:{:x}", h.finish())
        })
}

pub(crate) fn message_id(raw: &[u8]) -> Option<String> {
    let head = &raw[..raw.len().min(64 * 1024)];
    MessageParser::default()
        .parse_headers(head)
        .and_then(|m| m.message_id().map(|id| id.trim().to_owned()))
}

/// Avoid reading attachments from disk just to identify a local message.
pub(crate) fn file_key(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut raw = Vec::new();
    (&mut file).take(64 * 1024).read_to_end(&mut raw)?;
    if let Some(id) = message_id(&raw) {
        return Ok(format!("id:{id}"));
    }
    file.read_to_end(&mut raw)?;
    Ok(key(&raw))
}

/// Keys of the messages already stored. Sent and Drafts keep their own sets:
/// mail you send yourself arrives in Inbox with the same Message-ID as its
/// copy in Sent, and both belong there.
#[derive(Default)]
pub struct Known {
    mail: HashSet<String>,
    own: HashMap<String, HashSet<String>>,
}

impl Known {
    pub fn read(root: &Path) -> Known {
        let mut known = Known::default();
        for (folder, dir) in crate::maildir::folder_dirs(root) {
            for e in crate::maildir::entries(&dir) {
                if let Ok(raw) = fs::read(&e.path) {
                    known.insert(&folder, key(&raw));
                }
            }
        }
        known
    }

    /// Adds a key for a message going to `folder`; false when it's already there.
    pub fn insert(&mut self, folder: &str, key: String) -> bool {
        match folder {
            "Sent" | "Drafts" => self.own.entry(folder.to_string()).or_default().insert(key),
            _ => self.mail.insert(key),
        }
    }
}
