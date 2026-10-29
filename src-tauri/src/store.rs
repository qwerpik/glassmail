//! Writing into glassmail's own Maildir: delivery through `tmp/` and a rename,
//! as the Maildir spec says, and the message keys that keep fetches and
//! imports from ever storing the same message twice.

use std::{
    collections::HashSet,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use mail_parser::MessageParser;

static DELIVERED: AtomicU64 = AtomicU64::new(0);

pub fn ensure(dir: &Path) -> io::Result<()> {
    for sub in ["cur", "new", "tmp"] {
        fs::create_dir_all(dir.join(sub))?;
    }
    Ok(())
}

/// `Inbox` is the root; other folders are `.Name` (Maildir++), with any dot
/// in the name replaced so it can't make a subfolder.
pub fn folder(root: &Path, name: &str) -> PathBuf {
    if name.eq_ignore_ascii_case("inbox") {
        root.to_path_buf()
    } else {
        root.join(format!(".{}", name.replace(['.', '/', '\\'], "_")))
    }
}

/// Stores a message. No flags: it lands in `new/` as just arrived. Flags
/// (`S`, `RS`, …): it goes to `cur/` with them, as an imported message would.
pub fn deliver(dir: &Path, raw: &[u8], flags: Option<&str>) -> io::Result<()> {
    ensure(dir)?;
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
    let n = DELIVERED.fetch_add(1, Ordering::Relaxed);
    let base = format!("{secs}.{}_{n}.glassmail", std::process::id());
    let tmp = dir.join("tmp").join(&base);
    fs::write(&tmp, raw)?;
    let target = match flags {
        None => dir.join("new").join(&base),
        Some(f) => dir.join("cur").join(format!("{base}:2,{f}")),
    };
    fs::rename(tmp, target)
}

/// What makes two copies the same message: its Message-ID, or for the rare
/// message without one, a hash of its bytes.
pub fn key(raw: &[u8]) -> String {
    let head = &raw[..raw.len().min(64 * 1024)];
    MessageParser::default()
        .parse_headers(head)
        .and_then(|m| m.message_id().map(|id| format!("id:{}", id.trim())))
        .unwrap_or_else(|| {
            let mut h = DefaultHasher::new();
            raw.hash(&mut h);
            format!("hash:{:x}", h.finish())
        })
}

/// Keys of every message already stored, in every folder.
pub fn keys(root: &Path) -> HashSet<String> {
    let mut dirs = vec![root.to_path_buf()];
    if let Ok(entries) = fs::read_dir(root) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') && !name.contains('#') && e.path().join("cur").is_dir() {
                dirs.push(e.path());
            }
        }
    }
    dirs.iter()
        .flat_map(|d| ["cur", "new"].map(|sub| d.join(sub)))
        .filter_map(|d| fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .filter(|f| !f.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|f| fs::read(f.path()).ok())
        .map(|raw| key(&raw))
        .collect()
}
