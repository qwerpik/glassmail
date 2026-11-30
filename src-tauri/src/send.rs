//! Writing mail: new messages, replies and forwards start as a [`Draft`],
//! drafts are kept in Drafts while you type, and sending goes over SMTP with
//! a copy in Sent. Bodies are plain text; attachments are files on disk.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use lettre::{
    Address, Message, SmtpTransport, Transport,
    address::Envelope,
    message::{Attachment, Mailbox, Mailboxes, MultiPart, SinglePart, header::ContentType},
    transport::smtp::{authentication::Credentials, client::Tls},
};
use mail_parser::MessageParser;
use serde::{Deserialize, Serialize};

use crate::{
    config::{self, Account, Config, Security},
    maildir, secrets, tls,
};

/// Servers commonly refuse more than 25 MB; base64 makes files a third bigger.
pub(crate) const MAX_ATTACHMENTS: u64 = 18 * 1024 * 1024;
static MADE: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Draft {
    /// The account it goes out from, by address.
    pub account: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    /// Message-IDs (without `<>`) of the message answered and its ancestors.
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    /// Files to attach, by path.
    #[serde(default)]
    pub attachments: Vec<String>,
    /// Its copy in Drafts, replaced on every save and deleted once it's sent.
    #[serde(default)]
    pub saved: Option<String>,
    /// The message it answers or forwards, marked replied (R) or forwarded (P) once sent.
    #[serde(default)]
    pub origin: Option<Origin>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Origin {
    pub folder: String,
    pub id: String,
    pub flag: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Reply,
    ReplyAll,
    Forward,
}

impl Mode {
    pub fn parse(s: &str) -> Result<Mode, String> {
        match s {
            "reply" => Ok(Mode::Reply),
            "all" => Ok(Mode::ReplyAll),
            "forward" => Ok(Mode::Forward),
            _ => Err(format!("Unknown way to answer: {s}")),
        }
    }
}

/// A new, empty message from `account` (the first account when empty).
pub fn new(account: &str) -> Result<Draft, String> {
    let config = config::get()?;
    let me = sender(&config, account)?;
    Ok(Draft { account: me.address.clone(), body: format!("\n{}", signature(&config)), ..Draft::default() })
}

/// A reply, reply to all, or forward of a stored message.
pub fn answer(account: &str, folder: &str, id: &str, mode: Mode) -> Result<Draft, String> {
    let config = config::get()?;
    let me = sender(&config, account)?;
    let raw = maildir::raw(account, folder, id)?;
    let msg = MessageParser::default().parse(&raw).ok_or("Could not read this message")?;
    let own: HashSet<String> = config.accounts.iter().map(|a| a.address.to_lowercase()).collect();
    let original = Original::read(&msg);
    let mut draft = Draft { account: me.address.clone(), ..Draft::default() };
    let attribution = format!("On {}, {} wrote:", original.date, original.from);
    let quote = quoted(&original.text);
    let sig = signature(&config);
    match mode {
        Mode::Reply | Mode::ReplyAll => {
            draft.subject = prefixed("Re:", &original.subject);
            // Answering your own message (in Sent) goes to whoever it went to.
            let mine = original.from_addr.as_ref().is_some_and(|a| own.contains(&a.to_lowercase()));
            let to: Vec<Mailbox> = if mine { original.to.clone() } else { original.reply_to.clone() };
            let mut taken: HashSet<String> = own.clone();
            draft.to = join(keep_new(to, &mut taken));
            if mode == Mode::ReplyAll {
                let others = original.to.iter().chain(&original.cc).cloned().collect();
                draft.cc = join(keep_new(others, &mut taken));
            }
            draft.in_reply_to = original.message_id.clone();
            draft.references = original.references.clone();
            draft.references.extend(original.message_id.clone());
            draft.body = format!("\n{sig}\n{attribution}\n{quote}");
            draft.origin = Some(Origin { folder: folder.into(), id: id.into(), flag: "R".into() });
        }
        Mode::Forward => {
            draft.subject = prefixed("Fwd:", &original.subject);
            let header = [
                ("From", original.from.clone()),
                ("Date", original.date.clone()),
                ("Subject", original.subject.clone()),
                ("To", join(original.to.clone())),
            ]
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n");
            draft.body = format!("\n{sig}\n---------- Forwarded message ----------\n{header}\n\n{}", original.text.trim_end());
            draft.attachments = extract_attachments(&msg)?;
            draft.origin = Some(Origin { folder: folder.into(), id: id.into(), flag: "P".into() });
        }
    }
    Ok(draft)
}

/// A draft from Drafts, to carry on writing.
pub fn resume(account: &str, id: &str) -> Result<Draft, String> {
    let config = config::get()?;
    let raw = maildir::raw(account, "Drafts", id)?;
    let msg = MessageParser::default().parse(&raw).ok_or("Could not read this draft")?;
    let original = Original::read(&msg);
    let from = original.from_addr.unwrap_or_default();
    let me = config.account(&from).map(|a| a.address.clone()).map_or_else(|| sender(&config, account).map(|a| a.address.clone()), Ok)?;
    let bcc = msg.bcc().map(mailboxes_of).unwrap_or_default();
    let mut references = original.references;
    if original.in_reply_to.as_ref().is_some_and(|r| references.last() == Some(r)) {
        references.pop();
    }
    Ok(Draft {
        account: me,
        to: join(original.to),
        cc: join(original.cc),
        bcc: join(bcc),
        subject: original.subject,
        body: original.text,
        in_reply_to: original.in_reply_to,
        references,
        attachments: extract_attachments(&msg)?,
        saved: Some(id.to_string()),
        origin: None,
    })
}

/// Keeps the draft in Drafts (replacing its last copy) and returns its new id.
pub fn save(draft: &Draft) -> Result<String, String> {
    let config = config::get()?;
    let me = sender(&config, &draft.account)?;
    let message = build(draft, me, true, &message_id(&me.address), SystemTime::now())?;
    let id = maildir::add(&draft.account, "Drafts", &unix_newlines(&message.formatted()), "DS")?;
    if let Some(old) = &draft.saved {
        let _ = maildir::remove_draft(&draft.account, old);
    }
    Ok(id)
}

pub fn discard(account: &str, id: &str) -> Result<(), String> {
    maildir::remove_draft(account, id)
}

/// Sends the draft, keeps a copy in Sent, deletes it from Drafts and marks
/// the message it answers.
pub fn send(draft: &Draft) -> Result<(), String> {
    let config = config::get()?;
    let me = sender(&config, &draft.account)?;
    if draft.to.trim().is_empty() && draft.cc.trim().is_empty() && draft.bcc.trim().is_empty() {
        return Err("Add someone to send it to".into());
    }
    let (id, date) = (message_id(&me.address), SystemTime::now());
    let message = build(draft, me, false, &id, date)?;
    let record = build(draft, me, true, &id, date)?;
    let password = secrets::password(&me.address)?;
    transport(me, &password)?.send(&message).map_err(|e| smtp_error(me, e))?;
    maildir::add(&draft.account, "Sent", &unix_newlines(&record.formatted()), "S")?;
    if let Some(saved) = &draft.saved {
        let _ = maildir::remove_draft(&draft.account, saved);
    }
    if let Some(o) = &draft.origin {
        let _ = maildir::set_flags(&draft.account, &o.folder, &o.id, &o.flag, "");
    }
    Ok(())
}

/// Logs in to the sending server and leaves, to check the settings.
pub fn test(account: &Account, password: &str) -> Result<String, String> {
    match transport(account, password)?.test_connection() {
        Ok(true) => Ok(format!("Sending through {} works.", account.smtp.host)),
        Ok(false) => Err(format!("{} didn't answer", account.smtp.host)),
        Err(e) => Err(smtp_error(account, e)),
    }
}

fn transport(account: &Account, password: &str) -> Result<SmtpTransport, String> {
    let smtp = &account.smtp;
    let parameters = tls::smtp_parameters(&smtp.host).map_err(|e| format!("Can't use {}: {e}", smtp.host))?;
    let tls = match smtp.security {
        Security::Tls => Tls::Wrapper(parameters),
        Security::Starttls => Tls::Required(parameters),
    };
    Ok(SmtpTransport::builder_dangerous(&smtp.host)
        .tls(tls)
        .port(smtp.port)
        .credentials(Credentials::new(account.username.clone(), password.to_string()))
        .timeout(Some(Duration::from_secs(30)))
        .build())
}

fn smtp_error(account: &Account, e: lettre::transport::smtp::Error) -> String {
    let text = e.to_string();
    if e.is_permanent() && text.contains("535") {
        format!("{} didn't accept the password", account.smtp.host)
    } else {
        format!("Sending failed: {text}")
    }
}

/// The account to send from: the named one, else the first. Reading a
/// Maildir without an account means there's nothing to send with.
fn sender<'a>(config: &'a Config, account: &str) -> Result<&'a Account, String> {
    config
        .account(account)
        .or_else(|| config.accounts.first())
        .ok_or_else(|| "Add an account in Settings to send mail".to_string())
}

fn signature(config: &Config) -> String {
    let sig = config.writing.signature.trim_end();
    if sig.is_empty() { String::new() } else { format!("\n-- \n{sig}\n") }
}

/// The message as it goes out. `record`: the copy for Sent or Drafts, which
/// keeps Bcc and may have nobody to send to yet.
fn build(draft: &Draft, me: &Account, record: bool, id: &str, date: SystemTime) -> Result<Message, String> {
    let address: Address = me.address.parse().map_err(|_| format!("“{}” isn't an email address", me.address))?;
    let from = Mailbox::new(Some(me.name.trim().to_string()).filter(|n| !n.is_empty()), address.clone());
    let mut b = Message::builder()
        .from(from)
        .subject(draft.subject.trim())
        .message_id(Some(id.to_string()))
        .date(date)
        .user_agent(format!("glassmail {}", env!("CARGO_PKG_VERSION")));
    let mut recipients = Vec::new();
    for m in mailboxes(&draft.to)? {
        recipients.push(m.email.clone());
        b = b.to(m);
    }
    for m in mailboxes(&draft.cc)? {
        recipients.push(m.email.clone());
        b = b.cc(m);
    }
    for m in mailboxes(&draft.bcc)? {
        recipients.push(m.email.clone());
        b = b.bcc(m);
    }
    if let Some(parent) = &draft.in_reply_to {
        b = b.in_reply_to(format!("<{parent}>"));
    }
    if !draft.references.is_empty() {
        b = b.references(draft.references.iter().map(|r| format!("<{r}>")).collect::<Vec<_>>().join(" "));
    }
    if record {
        b = b.keep_bcc();
        // A draft may have nobody to send to yet; the envelope isn't used.
        b = b.envelope(Envelope::new(Some(address.clone()), if recipients.is_empty() { vec![address] } else { recipients }).map_err(|e| e.to_string())?);
    }
    let text = SinglePart::plain(draft.body.clone());
    if draft.attachments.is_empty() {
        return b.singlepart(text).map_err(|e| e.to_string());
    }
    let mut total = 0;
    let mut parts = MultiPart::mixed().singlepart(text);
    for path in &draft.attachments {
        let path = Path::new(path);
        let bytes = fs::read(path).map_err(|e| format!("Can't attach {}: {e}", path.display()))?;
        total += bytes.len() as u64;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "attachment".into());
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let kind = ContentType::parse(mime.as_ref()).unwrap_or(ContentType::parse("application/octet-stream").map_err(|e| e.to_string())?);
        parts = parts.singlepart(Attachment::new(name).body(bytes, kind));
    }
    if total > MAX_ATTACHMENTS {
        return Err(format!("The attachments come to {} MB; most servers take about 18 MB at most", total / (1024 * 1024)));
    }
    b.multipart(parts).map_err(|e| e.to_string())
}

/// `a@b.c, Ann <ann@d.e>`: a comma-separated list typed into To, Cc or Bcc.
fn mailboxes(list: &str) -> Result<Vec<Mailbox>, String> {
    let list = list.trim().trim_end_matches([',', ';']);
    if list.is_empty() {
        return Ok(Vec::new());
    }
    let parsed: Mailboxes = list.replace(';', ",").parse().map_err(|_| format!("Check the addresses: “{list}”"))?;
    Ok(parsed.into_iter().collect())
}

fn join(list: Vec<Mailbox>) -> String {
    list.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

/// The mailboxes whose address isn't taken yet (by you or an earlier field).
fn keep_new(list: Vec<Mailbox>, taken: &mut HashSet<String>) -> Vec<Mailbox> {
    list.into_iter().filter(|m| taken.insert(m.email.to_string().to_lowercase())).collect()
}

/// "Re: Lunch" for "Lunch", and not "Re: Re: Lunch".
fn prefixed(prefix: &str, subject: &str) -> String {
    let subject = subject.trim();
    if subject.to_lowercase().starts_with(&prefix.to_lowercase()) {
        subject.to_string()
    } else if subject.is_empty() {
        prefix.trim_end_matches(':').to_string()
    } else {
        format!("{prefix} {subject}")
    }
}

/// The text as a quote: every line behind `> `, runs of empty lines as one.
fn quoted(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in text.trim().lines().map(|l| unlink(l.trim_end())) {
        if line.is_empty() && out.last().is_some_and(|l| l == ">") {
            continue;
        }
        out.push(if line.starts_with('>') { format!(">{line}") } else if line.is_empty() { ">".into() } else { format!("> {line}") });
    }
    out.join("\n")
}

/// `[Open](https://x.org)`, as HTML mail reads when made plain text, becomes
/// `Open <https://x.org>`; a link that is its own text stays `https://x.org`.
fn unlink(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|i| open + i) else { break };
        let Some(end) = rest[close + 2..].find(')').map(|i| close + 2 + i) else { break };
        let (text, url) = (&rest[open + 1..close], &rest[close + 2..end]);
        out.push_str(&rest[..open]);
        if text.trim() == url.trim() || text.trim().is_empty() {
            out.push_str(url);
        } else {
            out.push_str(&format!("{text} <{url}>"));
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// What a reply or forward takes from the message it answers.
struct Original {
    from: String,
    from_addr: Option<String>,
    reply_to: Vec<Mailbox>,
    to: Vec<Mailbox>,
    cc: Vec<Mailbox>,
    subject: String,
    date: String,
    text: String,
    message_id: Option<String>,
    in_reply_to: Option<String>,
    references: Vec<String>,
}

impl Original {
    fn read(msg: &mail_parser::Message) -> Original {
        let from = msg.from().map(mailboxes_of).unwrap_or_default();
        let reply_to = msg.reply_to().map(mailboxes_of).filter(|l| !l.is_empty()).unwrap_or_else(|| from.clone());
        let (name, addr) = maildir::sender(msg);
        let text_ids = |v: &mail_parser::HeaderValue| match v {
            mail_parser::HeaderValue::Text(t) => vec![t.trim().to_string()],
            mail_parser::HeaderValue::TextList(l) => l.iter().map(|t| t.trim().to_string()).collect(),
            _ => Vec::new(),
        };
        Original {
            from: match (name.is_empty(), addr.is_empty()) {
                (false, false) => format!("{name} <{addr}>"),
                (true, _) => addr.clone(),
                (false, true) => name,
            },
            from_addr: Some(addr).filter(|a| !a.is_empty()),
            reply_to,
            to: msg.to().map(mailboxes_of).unwrap_or_default(),
            cc: msg.cc().map(mailboxes_of).unwrap_or_default(),
            subject: msg.subject().unwrap_or_default().trim().to_string(),
            date: maildir::full_date(msg.date().map(|d| d.to_timestamp()).unwrap_or_default()),
            text: msg.body_text(0).map(|t| t.replace("\r\n", "\n")).unwrap_or_default(),
            message_id: msg.message_id().map(|i| i.trim().to_string()).filter(|i| !i.is_empty()),
            in_reply_to: text_ids(msg.in_reply_to()).into_iter().next(),
            references: text_ids(msg.references()),
        }
    }
}

fn mailboxes_of(list: &mail_parser::Address) -> Vec<Mailbox> {
    list.iter()
        .filter_map(|a| {
            let email: Address = a.address()?.parse().ok()?;
            Some(Mailbox::new(a.name().map(|n| n.trim().trim_matches('"').to_string()).filter(|n| !n.is_empty()), email))
        })
        .collect()
}

/// A message's attachments as files in the cache, to attach again.
fn extract_attachments(msg: &mail_parser::Message) -> Result<Vec<String>, String> {
    use mail_parser::MimeHeaders;
    let parts: Vec<_> = msg.attachments().filter(|p| p.attachment_name().is_some()).collect();
    if parts.is_empty() {
        return Ok(Vec::new());
    }
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default();
    let dir = config::cache_dir().join(format!("compose/{stamp}-{n}"));
    let mut out = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        // Each file in its own folder, so two attachments can share a name.
        let folder = dir.join(i.to_string());
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let path: PathBuf = folder.join(crate::safe_name(part.attachment_name().unwrap_or("attachment")));
        fs::write(&path, part.contents()).map_err(|e| e.to_string())?;
        out.push(path.to_string_lossy().into_owned());
    }
    Ok(out)
}

/// `<1730301234567.3.glassmail@example.com>`, unique per message.
fn message_id(address: &str) -> String {
    let domain = address.rsplit_once('@').map_or("glassmail.invalid", |(_, d)| d);
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    format!("<{nanos:x}.{}.{n}.glassmail@{domain}>", std::process::id())
}

/// Maildir files use `\n` line ends.
fn unix_newlines(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    for (i, b) in raw.iter().enumerate() {
        if *b == b'\r' && raw.get(i + 1) == Some(&b'\n') {
            continue;
        }
        out.push(*b);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    fn account() -> Account {
        toml::from_str(r#"address = "me@example.com"
name = "Me"
host = "mail.example.com"
port = 995
security = "tls"
username = "me@example.com""#)
        .unwrap()
    }

    #[test]
    fn subjects_quotes_and_recipients() {
        assert_eq!(prefixed("Re:", "Lunch"), "Re: Lunch");
        assert_eq!(prefixed("Re:", "RE: Lunch"), "RE: Lunch");
        assert_eq!(prefixed("Fwd:", ""), "Fwd");
        assert_eq!(quoted("hi\n\n\n> old\nbye\n"), "> hi\n>\n>> old\n> bye");
        assert_eq!(unlink("See [Open Mail](https://x.org) or [https://y.org](https://y.org)."), "See Open Mail <https://x.org> or https://y.org.");
        let mut taken = HashSet::from(["me@example.com".to_string()]);
        let list = mailboxes("Ann <ann@x.org>, me@example.com, ANN@x.org, bob@y.org").unwrap();
        assert_eq!(join(keep_new(list, &mut taken)), "Ann <ann@x.org>, bob@y.org");
        assert!(mailboxes("not an address").is_err());
        assert_eq!(account().guess_smtp().host, "mail.example.com");
    }

    /// Headers a reply needs, Bcc only in the kept copy, and an attachment.
    #[test]
    fn builds_replies_with_attachments() {
        let me = account();
        let file = std::env::temp_dir().join(format!("glassmail-attach-{}.txt", std::process::id()));
        fs::write(&file, "hello file").unwrap();
        let draft = Draft {
            account: me.address.clone(),
            to: "Ann <ann@x.org>".into(),
            bcc: "secret@y.org".into(),
            subject: "Re: Plans".into(),
            body: "Sounds good.\n\nOn Mon, Ann wrote:\n> Friday?".into(),
            in_reply_to: Some("b@x.org".into()),
            references: vec!["a@x.org".into(), "b@x.org".into()],
            attachments: vec![file.to_string_lossy().into_owned()],
            ..Draft::default()
        };
        let sent = String::from_utf8(build(&draft, &me, false, "<id@example.com>", SystemTime::now()).unwrap().formatted()).unwrap();
        let kept = String::from_utf8(build(&draft, &me, true, "<id@example.com>", SystemTime::now()).unwrap().formatted()).unwrap();
        assert!(sent.contains("In-Reply-To: <b@x.org>"));
        assert!(sent.contains("References: <a@x.org> <b@x.org>"));
        assert!(sent.contains("From: Me <me@example.com>"));
        assert!(!sent.contains("secret@y.org"));
        assert!(kept.contains("Bcc: secret@y.org"));
        assert!(sent.contains("filename=\"glassmail-attach-"));
        // An unfinished draft without recipients can still be kept.
        let empty = Draft { account: me.address.clone(), ..Draft::default() };
        assert!(build(&empty, &me, true, "<x@example.com>", SystemTime::now()).is_ok());
        fs::remove_file(file).unwrap();
    }

    /// The SMTP conversation with a stand-in server on this machine.
    #[test]
    fn sends_over_smtp() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut out = stream.try_clone().unwrap();
            let mut lines = BufReader::new(stream);
            out.write_all(b"220 test ESMTP\r\n").unwrap();
            let (mut data, mut rcpt, mut in_data) = (String::new(), Vec::new(), false);
            let mut line = String::new();
            while lines.read_line(&mut line).unwrap() > 0 {
                if in_data {
                    if line == ".\r\n" {
                        in_data = false;
                        out.write_all(b"250 queued\r\n").unwrap();
                    } else {
                        data.push_str(&line);
                    }
                } else {
                    let upper = line.to_uppercase();
                    let reply: &[u8] = if upper.starts_with("EHLO") {
                        b"250 test\r\n"
                    } else if upper.starts_with("RCPT") {
                        rcpt.push(line.trim().to_string());
                        b"250 ok\r\n"
                    } else if upper.starts_with("DATA") {
                        in_data = true;
                        b"354 go on\r\n"
                    } else if upper.starts_with("QUIT") {
                        out.write_all(b"221 bye\r\n").unwrap();
                        break;
                    } else {
                        b"250 ok\r\n"
                    };
                    out.write_all(reply).unwrap();
                }
                line.clear();
            }
            (data, rcpt)
        });
        let me = account();
        let draft = Draft { to: "ann@x.org".into(), bcc: "bob@y.org".into(), subject: "Hello".into(), body: "Hi Ann".into(), ..Draft::default() };
        let message = build(&draft, &me, false, "<t@example.com>", SystemTime::now()).unwrap();
        let transport = SmtpTransport::builder_dangerous("127.0.0.1").port(port).build();
        transport.send(&message).unwrap();
        let (data, rcpt) = server.join().unwrap();
        assert!(data.contains("Subject: Hello"));
        assert!(data.contains("Hi Ann"));
        assert!(!data.contains("bob@y.org"));
        assert_eq!(rcpt, ["RCPT TO:<ann@x.org>", "RCPT TO:<bob@y.org>"]);
    }
}
