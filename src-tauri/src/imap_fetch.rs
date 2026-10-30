//! Checking an IMAP account (Gmail with an app password, among others): copy
//! new messages from Inbox, Sent, Drafts and Junk into the own Maildir.
//! Read-only on the server (EXAMINE, BODY.PEEK): nothing there is marked,
//! moved or deleted.

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpStream, ToSocketAddrs},
    path::PathBuf,
    time::Duration,
};

use imap::types::Flag;
use imap_proto::NameAttribute;
use native_tls::{TlsConnector, TlsStream};
use serde::{Deserialize, Serialize};

use crate::{
    config::{self, Account, Security},
    fetch::{Report, describe},
    store,
};

const TIMEOUT: Duration = Duration::from_secs(30);
/// The first check of a folder copies at most this many of its newest messages.
const FIRST_SYNC: usize = 500;

/// Per server folder: its UIDVALIDITY and the highest UID already copied.
#[derive(Serialize, Deserialize, Default)]
struct State {
    folders: HashMap<String, Seen>,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Seen {
    validity: u32,
    last_uid: u32,
}

type Session = imap::Session<TlsStream<TcpStream>>;

pub fn test(account: &Account, password: &str) -> Result<String, String> {
    let mut session = connect(account, password)?;
    let inbox = session.examine("INBOX").map_err(fail)?;
    session.logout().ok();
    Ok(match inbox.exists {
        1 => "Connected. 1 message is in the Inbox.".into(),
        n => format!("Connected. {n} messages are in the Inbox."),
    })
}

pub fn check(account: &Account, password: &str) -> Result<Report, String> {
    let root = config::mail_dir(account);
    store::ensure(&root).map_err(|e| e.to_string())?;
    let mut state = load(account);
    let mut known = store::Known::read(&root);
    let mut session = connect(account, password)?;
    let mut report = Report::default();

    for (server, local) in folders(&mut session)? {
        let mailbox = session.examine(&server).map_err(fail)?;
        let validity = mailbox.uid_validity.unwrap_or(0);
        // A changed UIDVALIDITY means the server renumbered: start that folder over.
        let before = state.folders.get(&server).copied().filter(|s| s.validity == validity);
        let query = before.map_or("ALL".to_string(), |s| format!("UID {}:*", s.last_uid + 1));
        let mut uids: Vec<u32> = session
            .uid_search(query)
            .map_err(fail)?
            .into_iter()
            .filter(|u| before.is_none_or(|s| *u > s.last_uid))
            .collect();
        uids.sort_unstable();
        if before.is_none() && uids.len() > FIRST_SYNC {
            uids.drain(..uids.len() - FIRST_SYNC);
        }
        let mut last = before.map_or(0, |s| s.last_uid);
        for chunk in uids.chunks(50) {
            let set = chunk.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
            let fetched = session.uid_fetch(&set, "(UID FLAGS BODY.PEEK[])").map_err(fail)?;
            for message in fetched.iter() {
                let (Some(uid), Some(body)) = (message.uid, message.body()) else { continue };
                let raw = unix_newlines(body);
                if known.insert(local, store::key(&raw)) {
                    let flags = maildir_flags(message.flags());
                    let dir = store::folder(&root, local);
                    store::deliver(&dir, &raw, (!flags.is_empty()).then_some(flags.as_str())).map_err(|e| e.to_string())?;
                    // A first check copies history; only later arrivals are news.
                    if before.is_some() && local == "Inbox" && !flags.contains('S') {
                        report.new.push(describe(&raw));
                    }
                }
                last = last.max(uid);
            }
            state.folders.insert(server.clone(), Seen { validity, last_uid: last });
            save(account, &state)?;
        }
        state.folders.insert(server, Seen { validity, last_uid: last });
    }
    save(account, &state)?;
    session.logout().ok();
    Ok(report)
}

fn connect(account: &Account, password: &str) -> Result<Session, String> {
    let host = account.host.as_str();
    let addr = (host, account.port)
        .to_socket_addrs()
        .map_err(|e| format!("Can't find {host}: {e}"))?
        .next()
        .ok_or_else(|| format!("Can't find {host}"))?;
    let tcp = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| format!("Can't reach {host}:{}: {e}", account.port))?;
    tcp.set_read_timeout(Some(TIMEOUT)).ok();
    tcp.set_write_timeout(Some(TIMEOUT)).ok();
    let tls = TlsConnector::new().map_err(|e| e.to_string())?;
    let secure = |tcp| tls.connect(host, tcp).map_err(|e| format!("Secure connection to {host} failed: {e}"));
    let client = match account.security {
        Security::Tls => {
            let mut client = imap::Client::new(secure(tcp)?);
            client.read_greeting().map_err(fail)?;
            client
        }
        Security::Starttls => {
            let mut tcp = tcp;
            starttls(&mut tcp)?;
            // The server greets once, before STARTTLS, so there's none to read now.
            let mut client = imap::Client::new(secure(tcp)?);
            client.greeting_read = true;
            client
        }
    };
    client
        .login(&account.username, password)
        .map_err(|(e, _)| format!("The server didn't accept the password ({e})"))
}

/// The plain part of a STARTTLS connection: the greeting, the command and
/// its OK. After that the stream is ready for the TLS handshake.
fn starttls(tcp: &mut TcpStream) -> Result<(), String> {
    let mut reader = BufReader::new(tcp.try_clone().map_err(|e| e.to_string())?);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    if !line.starts_with("* OK") {
        return Err(format!("IMAP: unexpected greeting {}", line.trim()));
    }
    tcp.write_all(b"a0 STARTTLS\r\n").map_err(|e| e.to_string())?;
    loop {
        line.clear();
        if reader.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Err("IMAP: the server closed the connection".into());
        }
        if let Some(status) = line.strip_prefix("a0 ") {
            return if status.starts_with("OK") { Ok(()) } else { Err(format!("IMAP: STARTTLS refused: {}", status.trim())) };
        }
    }
}

/// Server folders to copy, each with the local folder it goes to: Inbox,
/// then Sent, Drafts and Junk found by their SPECIAL-USE flag or common name.
fn folders(session: &mut Session) -> Result<Vec<(String, &'static str)>, String> {
    let names = session.list(None, Some("*")).map_err(fail)?;
    let mut out = vec![("INBOX".to_string(), "Inbox")];
    let wanted = |a: &NameAttribute| match a {
        NameAttribute::Sent => Some("Sent"),
        NameAttribute::Drafts => Some("Drafts"),
        NameAttribute::Junk => Some("Junk"),
        _ => None,
    };
    for name in names.iter() {
        let attrs = name.attributes();
        if attrs.iter().any(|a| matches!(a, NameAttribute::NoSelect)) {
            continue;
        }
        if let Some(local) = attrs.iter().find_map(wanted)
            && !out.iter().any(|(_, l)| *l == local)
        {
            out.push((name.name().to_string(), local));
        }
    }
    for (common, local) in [("Sent", "Sent"), ("Sent Items", "Sent"), ("Drafts", "Drafts"), ("Junk", "Junk"), ("Spam", "Junk")] {
        if !out.iter().any(|(_, l)| *l == local)
            && let Some(name) = names.iter().find(|n| n.name().eq_ignore_ascii_case(common))
        {
            out.push((name.name().to_string(), local));
        }
    }
    Ok(out)
}

/// IMAP flags as Maildir flag letters, in the order Maildir wants (D F R S).
fn maildir_flags(flags: &[Flag]) -> String {
    [(Flag::Draft, 'D'), (Flag::Flagged, 'F'), (Flag::Answered, 'R'), (Flag::Seen, 'S')]
        .iter()
        .filter(|(flag, _)| flags.contains(flag))
        .map(|(_, letter)| *letter)
        .collect()
}

fn unix_newlines(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    for (i, b) in body.iter().enumerate() {
        if *b == b'\r' && body.get(i + 1) == Some(&b'\n') {
            continue;
        }
        out.push(*b);
    }
    out
}

fn fail(e: imap::Error) -> String {
    format!("IMAP: {e}")
}

fn state_file(account: &Account) -> PathBuf {
    let name: String = account.address.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '@' { c } else { '_' }).collect();
    config::data_dir().join(format!("imap-{name}.json"))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Read-only against the real account (password from the keyring), into a
    /// throwaway store: `GLASSMAIL_DATA_DIR=/tmp/x cargo test -- --ignored --nocapture imap`.
    #[test]
    #[ignore]
    fn imap_reads_the_real_account() {
        assert!(std::env::var_os("GLASSMAIL_DATA_DIR").is_some(), "set GLASSMAIL_DATA_DIR to a scratch folder");
        let mut account = config::get().unwrap().accounts.first().cloned().expect("an account in config.toml");
        account.protocol = config::Protocol::Imap;
        account.port = 993;
        account.security = Security::Tls;
        let password = crate::secrets::password(&account.address).unwrap();
        println!("{}", test(&account, &password).unwrap());
        let mut session = connect(&account, &password).unwrap();
        println!("folders: {:?}", folders(&mut session).unwrap());
        session.logout().ok();
        let first = check(&account, &password).unwrap();
        let again = check(&account, &password).unwrap();
        println!("first check new (not notified): {}, second check new: {}", first.new.len(), again.new.len());
    }
}
