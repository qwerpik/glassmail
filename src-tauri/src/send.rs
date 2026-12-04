//! Writing mail: new messages, replies and forwards start as a [`Draft`],
//! drafts are kept in Drafts while you type, and sending goes over SMTP with
//! a copy in Sent. You write plain text; attachments are files on disk.
//! A reply to (or forward of) an HTML message also goes out as HTML, with
//! the original's formatting and pictures kept inside the quote, as long as
//! the quote is left as it was put in.

mod quote_html;

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use lettre::{
    Address, Message, SmtpTransport, Transport,
    address::Envelope,
    message::{
        Attachment, Mailbox, Mailboxes, MultiPart, SinglePart,
        header::{ContentType, HeaderName, HeaderValue},
    },
    transport::smtp::{authentication::Credentials, client::Tls},
};
use mail_parser::{HeaderForm, MessageParser, MimeHeaders, PartType};
use serde::{Deserialize, Serialize};

use crate::{
    config::{self, Account, Config, Security},
    maildir, secrets, tls,
};

/// Servers commonly refuse more than 25 MB; base64 makes files a third bigger.
pub(crate) const MAX_ATTACHMENTS: u64 = 18 * 1024 * 1024;
static MADE: AtomicU64 = AtomicU64::new(0);
/// Kept in a draft's own copy, so carrying on with it still means to encrypt.
const ENCRYPT_HEADER: &str = "X-Origami-Encrypt";
/// Kept in a draft's own copy, so carrying on with it still knows what it answers.
const ORIGIN_HEADER: &str = "X-Origami-Origin";
/// The same headers in drafts saved before the rename.
const OLD_ORIGIN_HEADER: &str = concat!("X-Glass", "mail-Origin");
const OLD_ENCRYPT_HEADER: &str = concat!("X-Glass", "mail-Encrypt");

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
    #[serde(default, deserialize_with = "saved_location")]
    pub saved: Option<SavedDraft>,
    /// The message it answers or forwards, marked replied (R) or forwarded (P) once sent.
    #[serde(default)]
    pub origin: Option<Origin>,
    /// Send it OpenPGP-encrypted (and signed) to everyone it goes to.
    #[serde(default)]
    pub encrypt: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SavedDraft {
    #[serde(default)]
    pub account: Option<String>,
    pub id: String,
}

fn saved_location<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<SavedDraft>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Location(SavedDraft),
        Id(String),
    }

    Ok(Option::<Saved>::deserialize(deserializer)?.map(|saved| match saved {
        Saved::Location(location) => location,
        Saved::Id(id) => SavedDraft { account: None, id },
    }))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    #[serde(default)]
    pub account: Option<String>,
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
    let account = if account == maildir::ALL { "" } else { account };
    let me = sender(&config, account)?;
    Ok(Draft { account: me.address.clone(), body: format!("\n{}", signature(&config)), ..Draft::default() })
}

/// A reply, reply to all, or forward of a stored message.
pub fn answer(account: &str, folder: &str, id: &str, mode: Mode) -> Result<Draft, String> {
    let config = config::get()?;
    let me = sender(&config, account)?;
    let raw = maildir::readable(account, folder, id)?;
    let msg = MessageParser::default().parse(&raw).ok_or("Could not read this message")?;
    let own: HashSet<String> = config.accounts.iter().map(|a| a.address.to_lowercase()).collect();
    let original = Original::read(&msg);
    let mut draft = Draft { account: me.address.clone(), ..Draft::default() };
    let sig = signature(&config);
    let polish = config.look.language.polish();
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
            draft.body = format!("\n{sig}\n{}", reply_block(&original, polish));
        }
        Mode::Forward => {
            draft.subject = prefixed("Fwd:", &original.subject);
            draft.body = format!("\n{sig}\n{}", forward_block(&original, polish));
            draft.attachments = extract_attachments(&msg, &config::cache_dir())?;
        }
    }
    draft.origin = Some(Origin {
        account: Some(account.into()),
        folder: folder.into(),
        id: id.into(),
        flag: if mode == Mode::Forward { "P".into() } else { "R".into() },
    });
    Ok(draft)
}

/// A draft from Drafts, to carry on writing.
pub fn resume(account: &str, id: &str) -> Result<Draft, String> {
    let config = config::get()?;
    let raw = maildir::readable(account, "Drafts", id)?;
    let msg = MessageParser::default().parse(&raw).ok_or("Could not read this draft")?;
    let original = Original::read(&msg);
    let me = match original.from_addr.filter(|from| !from.is_empty()) {
        Some(from) => from,
        None => sender(&config, account)?.address.clone(),
    };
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
        attachments: extract_attachments(&msg, &config::cache_dir())?,
        saved: Some(SavedDraft { account: Some(account.into()), id: id.into() }),
        origin: Origin::from_message(&msg, account),
        encrypt: msg.header_raw(ENCRYPT_HEADER).or_else(|| msg.header_raw(OLD_ENCRYPT_HEADER)).is_some_and(|v| v.trim() == "yes"),
    })
}

impl Origin {
    /// Encode each field so UTF-8 data and header folding round-trip.
    fn write(&self) -> Result<String, String> {
        let json = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let encoded = URL_SAFE_NO_PAD.encode(json);
        let mut header = "v2".to_string();
        for chunk in encoded.as_bytes().chunks(60) {
            header.push(' ');
            header.extend(chunk.iter().copied().map(char::from));
        }
        Ok(header)
    }

    fn read(text: &str) -> Option<Origin> {
        let text = text.trim();
        let origin = if let Some(encoded) = text.strip_prefix("v2 ") {
            let bytes = URL_SAFE_NO_PAD.decode(encoded.split_ascii_whitespace().collect::<String>()).ok()?;
            serde_json::from_slice::<Origin>(&bytes).ok()?
        } else {
            let mut parts = text.splitn(3, ' ');
            Origin { account: None, flag: parts.next()?.into(), id: parts.next()?.into(), folder: parts.next()?.into() }
        };
        matches!(origin.flag.as_str(), "R" | "P").then_some(origin)
    }

    fn from_message(message: &mail_parser::Message, saved_account: &str) -> Option<Self> {
        let mut headers = message.header_as(ORIGIN_HEADER, HeaderForm::Text);
        if headers.is_empty() {
            headers = message.header_as(OLD_ORIGIN_HEADER, HeaderForm::Text);
        }
        let mut origin = Self::read(headers.first()?.as_text()?)?;
        origin.account.get_or_insert_with(|| saved_account.to_string());
        Some(origin)
    }

    fn account<'a>(&'a self, draft: &'a Draft) -> &'a str {
        self.account.as_deref().or_else(|| draft.saved.as_ref()?.account.as_deref()).unwrap_or(&draft.account)
    }
}

impl SavedDraft {
    fn remove(&self, draft: &Draft) -> Result<(), String> {
        maildir::remove_draft(self.account.as_deref().unwrap_or(&draft.account), &self.id)
    }
}

/// Keeps the draft in Drafts (replacing its last copy) and returns its location.
pub fn save(draft: &Draft) -> Result<SavedDraft, String> {
    let config = config::get()?;
    let me = sender(&config, &draft.account)?;
    let quote = html_quote(draft);
    // Keep a downloaded draft's identity until it is sent, even after edits.
    let id = draft.saved.as_ref().and_then(|saved| {
        let address = saved.account.as_deref().unwrap_or(&draft.account);
        if !config.account(address).is_some_and(Account::syncs_imap) {
            return None;
        }
        let raw = maildir::raw(address, "Drafts", &saved.id).ok()?;
        crate::store::message_id(&raw).map(|id| format!("<{id}>"))
    }).unwrap_or_else(|| message_id(&me.address));
    let message = build(draft, me, Kind::Draft, &id, SystemTime::now(), quote.as_ref())?;
    let id = maildir::add(&me.address, "Drafts", &unix_newlines(&message.formatted()), "DS")?;
    if let Some(old) = &draft.saved {
        let _ = old.remove(draft);
    }
    Ok(SavedDraft { account: Some(me.address.clone()), id })
}

pub fn discard(account: &str, id: &str) -> Result<(), String> {
    maildir::remove_draft(account, id)
}

/// Sends the draft, keeps a copy in Sent, deletes it from Drafts and marks
/// the message it answers.
pub fn send(draft: &Draft) -> Result<SendOutcome, String> {
    let config = config::get()?;
    let me = sender(&config, &draft.account)?;
    if draft.to.trim().is_empty() && draft.cc.trim().is_empty() && draft.bcc.trim().is_empty() {
        return Err("Add someone to send it to".into());
    }
    let (id, date) = (message_id(&me.address), SystemTime::now());
    let quote = html_quote(draft);
    let message = build(draft, me, Kind::Send, &id, date, quote.as_ref())?;
    let record = build(draft, me, Kind::Sent, &id, date, quote.as_ref())?;
    let password = secrets::password(&me.address)?;
    transport(me, &password)?.send(&message).map_err(|e| smtp_error(me, e))?;
    Ok(finish_send(draft, &me.address, &record))
}

#[derive(Serialize)]
pub struct SendOutcome {
    pub warnings: Vec<String>,
}

fn finish_send(draft: &Draft, account: &str, record: &Message) -> SendOutcome {
    let mut warnings = Vec::new();
    if let Err(e) = maildir::add(account, "Sent", &unix_newlines(&record.formatted()), "S") {
        warnings.push(format!("Sent, but the copy couldn't be saved in Sent: {e}"));
    }
    if let Some(saved) = &draft.saved
        && let Err(e) = maildir::remove_sent_draft(saved.account.as_deref().unwrap_or(&draft.account), &saved.id)
    {
        warnings.push(format!("Sent, but the old draft couldn't be removed: {e}"));
    }
    if let Some(o) = &draft.origin {
        let _ = maildir::set_flags(o.account(draft), &o.folder, &o.id, &o.flag, "");
    }
    SendOutcome { warnings }
}

/// Logs in to the sending server and leaves, to check the settings.
pub fn test(account: &Account, password: &str) -> Result<String, String> {
    test_with_timeout(account, password, Duration::from_secs(30))
}

pub fn test_with_timeout(account: &Account, password: &str, timeout: Duration) -> Result<String, String> {
    match transport_with_timeout(account, password, timeout)?.test_connection() {
        Ok(true) => Ok(format!("Sending through {} works.", account.smtp.host)),
        Ok(false) => Err(format!("{} didn't answer", account.smtp.host)),
        Err(e) => Err(smtp_error(account, e)),
    }
}

fn transport(account: &Account, password: &str) -> Result<SmtpTransport, String> {
    transport_with_timeout(account, password, Duration::from_secs(30))
}

fn transport_with_timeout(account: &Account, password: &str, timeout: Duration) -> Result<SmtpTransport, String> {
    let smtp = &account.smtp;
    let username = if smtp.username.is_empty() { &account.username } else { &smtp.username };
    let parameters = tls::smtp_parameters(&smtp.host).map_err(|e| format!("Can't use {}: {e}", smtp.host))?;
    let tls = match smtp.security {
        Security::Tls => Tls::Wrapper(parameters),
        Security::Starttls => Tls::Required(parameters),
    };
    Ok(SmtpTransport::builder_dangerous(&smtp.host)
        .tls(tls)
        .port(smtp.port)
        .credentials(Credentials::new(username.clone(), password.to_string()))
        .timeout(Some(timeout))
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

/// The account to send from. Only an empty choice may use the first account.
fn sender<'a>(config: &'a Config, account: &str) -> Result<&'a Account, String> {
    if account.is_empty() {
        return config.accounts.first().ok_or_else(|| "Add an account in Settings to send mail".to_string());
    }
    config.account(account).ok_or_else(|| format!("The sending account is no longer configured: {account}"))
}

fn signature(config: &Config) -> String {
    let sig = config.writing.signature.trim_end();
    if sig.is_empty() { String::new() } else { format!("\n-- \n{sig}\n") }
}

/// Which copy of a message `build` makes.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// What the server gets.
    Send,
    /// The copy in Sent: keeps Bcc.
    Sent,
    /// The copy in Drafts: keeps Bcc, may have nobody to send to yet, and
    /// remembers the message it answers.
    Draft,
}

/// The message as it goes out, or as it's kept (see [`Kind`]).
fn build(draft: &Draft, me: &Account, kind: Kind, id: &str, date: SystemTime, quote: Option<&HtmlQuote>) -> Result<Message, String> {
    let record = kind != Kind::Send;
    let address: Address = me.address.parse().map_err(|_| format!("“{}” isn't an email address", me.address))?;
    let from = Mailbox::new(Some(me.name.trim().to_string()).filter(|n| !n.is_empty()), address.clone());
    let mut b = Message::builder()
        .from(from)
        .subject(draft.subject.trim())
        .message_id(Some(id.to_string()))
        .date(date)
        .user_agent(format!("Origami {}", env!("CARGO_PKG_VERSION")));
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
    if kind == Kind::Draft
        && let Some(origin) = &draft.origin
    {
        b = b.raw_header(HeaderValue::new(HeaderName::new_from_ascii_str(ORIGIN_HEADER), origin.write()?));
    }
    if record {
        b = b.keep_bcc();
        // A draft may have nobody to send to yet; the envelope isn't used.
        b = b.envelope(Envelope::new(Some(address.clone()), if recipients.is_empty() { vec![address] } else { recipients }).map_err(|e| e.to_string())?);
    }
    if kind == Kind::Draft && draft.encrypt {
        b = b.raw_header(HeaderValue::new(HeaderName::new_from_ascii_str(ENCRYPT_HEADER), "yes".into()));
    }
    // Everyone learns the account's key from its mail (autocrypt.org).
    if let Some(autocrypt) = crate::openpgp::autocrypt_header(me) {
        b = b.raw_header(HeaderValue::new(HeaderName::new_from_ascii_str("Autocrypt"), autocrypt));
    }
    // Drafts stay readable here; what goes out (and its copy in Sent) is encrypted.
    let seal = draft.encrypt && kind != Kind::Draft;
    let text = SinglePart::plain(draft.body.clone());
    let html = quote.and_then(|q| q.around(&draft.body));
    if draft.attachments.is_empty() {
        let body = match html {
            Some(html) => Body::Multi(html.with_plain(text)),
            None => Body::Single(text),
        };
        return finish(b, body, seal, me, &everyone(draft)?);
    }
    let mut total = 0;
    let mut parts = match html {
        Some(html) => MultiPart::mixed().multipart(html.with_plain(text)),
        None => MultiPart::mixed().singlepart(text),
    };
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
    finish(b, Body::Multi(parts), seal, me, &everyone(draft)?)
}

/// A message body: one part, or several.
enum Body {
    Single(SinglePart),
    Multi(MultiPart),
}

/// Everyone a draft goes to (To, Cc and Bcc), by address.
fn everyone(draft: &Draft) -> Result<Vec<String>, String> {
    let mut all = Vec::new();
    for list in [&draft.to, &draft.cc, &draft.bcc] {
        all.extend(mailboxes(list)?.into_iter().map(|m| m.email.to_string()));
    }
    Ok(all)
}

/// The message with its body, or with the body encrypted as PGP/MIME (RFC 3156).
fn finish(b: lettre::message::MessageBuilder, body: Body, seal: bool, me: &Account, recipients: &[String]) -> Result<Message, String> {
    if !seal {
        return match body {
            Body::Single(p) => b.singlepart(p),
            Body::Multi(p) => b.multipart(p),
        }
        .map_err(|e| e.to_string());
    }
    let entity = match &body {
        Body::Single(p) => p.formatted(),
        Body::Multi(p) => p.formatted(),
    };
    let armored = crate::openpgp::encrypt(me, recipients, &entity)?;
    b.multipart(crate::openpgp::pgp_mime(armored)?).map_err(|e| e.to_string())
}

/// What a reply puts under your text: who wrote, then their words quoted.
fn reply_block(o: &Original, polish: bool) -> String {
    format!("{}\n{}", attribution(o, polish), quoted(&o.text))
}

/// "On Mon 12 Oct 2026, 14:32, Ann <ann@x.org> wrote:"
fn attribution(o: &Original, polish: bool) -> String {
    if polish { format!("W dniu {} {} pisze:", o.date, o.from) } else { format!("On {}, {} wrote:", o.date, o.from) }
}

/// The forwarded message's headline, under the usual line.
fn forward_head(o: &Original, polish: bool) -> String {
    let name = |en: &'static str, pl_name: &'static str| if polish { pl_name } else { en };
    let header = [
        (name("From", "Od"), o.from.clone()),
        (name("Date", "Data"), o.date.clone()),
        (name("Subject", "Temat"), o.subject.clone()),
        (name("To", "Do"), join(o.to.clone())),
    ]
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n");
    let line = if polish { "---------- Przekazana wiadomość ----------" } else { "---------- Forwarded message ----------" };
    format!("{line}\n{header}")
}

fn forward_block(o: &Original, polish: bool) -> String {
    format!("{}\n\n{}", forward_head(o, polish), o.text.trim_end())
}

/// The quote of an HTML message, to send as HTML: `plain` is the quote as it
/// stands in the text (found there unchanged, it's swapped for `html`).
struct HtmlQuote {
    plain: String,
    html: String,
    /// Pictures the original carries (`cid:` links), as (Content-ID, bytes, type).
    inline: Vec<(String, Vec<u8>, String)>,
}

/// How your own words look in the HTML: as Origami shows plain text.
const TEXT: &str = "font-family:sans-serif;font-size:14px;line-height:1.5";

/// A finished HTML body and its pictures.
struct HtmlBody {
    html: String,
    inline: Vec<(String, Vec<u8>, String)>,
}

impl HtmlQuote {
    /// The whole message as HTML, if the quote is still there as it was put in.
    fn around(&self, body: &str) -> Option<HtmlBody> {
        let at = body.find(&self.plain)?;
        let (before, after) = (&body[..at], &body[at + self.plain.len()..]);
        let html = format!(
            "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"></head><body>\n<div style=\"{TEXT}\">{}</div>\n<br>\n{}\n<div style=\"{TEXT}\">{}</div>\n</body></html>\n",
            escape(before.trim_end_matches('\n')),
            self.html,
            escape(after.trim_start_matches('\n')),
        );
        Some(HtmlBody { html, inline: self.inline.clone() })
    }
}

impl HtmlBody {
    /// multipart/alternative with the plain text, the HTML (with its pictures) last.
    fn with_plain(self, text: SinglePart) -> MultiPart {
        let html = SinglePart::html(self.html);
        if self.inline.is_empty() {
            return MultiPart::alternative().singlepart(text).singlepart(html);
        }
        let boundary = uuid::Uuid::new_v4();
        let content_type = ContentType::parse(&format!("multipart/related; boundary=\"{boundary}\"; type=\"text/html\""))
            .expect("generated UUID is a valid MIME boundary");
        let mut related = MultiPart::builder().header(content_type).singlepart(html);
        for (cid, bytes, mime) in self.inline {
            let kind = ContentType::parse(&mime).unwrap_or(ContentType::TEXT_PLAIN);
            related = related.singlepart(Attachment::new_inline(cid).body(bytes, kind));
        }
        MultiPart::alternative().singlepart(text).multipart(related)
    }
}

/// The HTML quote for a reply or forward of an HTML message, read from the
/// message it answers (None for plain mail, or when it's gone).
fn html_quote(draft: &Draft) -> Option<HtmlQuote> {
    let origin = draft.origin.as_ref()?;
    let raw = maildir::readable(origin.account(draft), &origin.folder, &origin.id).ok()?;
    let msg = MessageParser::default().parse(&raw)?;
    quote_of(&msg, &origin.flag, config::polish())
}

fn quote_of(msg: &mail_parser::Message, flag: &str, polish: bool) -> Option<HtmlQuote> {
    let quote_html::CleanQuote { html: inner, mut cids } = clean_html(msg)?;
    let original = Original::read(msg);
    let (plain, html) = if flag == "P" {
        let head = forward_head(&original, polish).lines().map(escape).collect::<Vec<_>>().join("<br>\n");
        (forward_block(&original, polish), format!("<div>{head}</div>\n<br>\n<div>{inner}</div>"))
    } else {
        let line = attribution(&original, polish);
        let html = format!(
            "<div>{}</div>\n<blockquote type=\"cite\" style=\"margin:0 0 0 .8ex;border-left:2px solid #ccc;padding-left:1ex\">{inner}</blockquote>",
            escape(&line)
        );
        (reply_block(&original, polish), html)
    };
    let inline = msg
        .attachments()
        .filter_map(|part| {
            let (cid, mime) = cid_image(part)?;
            cids.remove(cid).then(|| (cid.to_string(), part.contents().to_vec(), mime))
        })
        .collect();
    Some(HtmlQuote { plain, html, inline })
}

fn clean_html(msg: &mail_parser::Message) -> Option<quote_html::CleanQuote> {
    match &msg.html_part(0)?.body {
        PartType::Html(html) => Some(quote_html::clean(html)),
        _ => None,
    }
}

fn cid_image<'a>(part: &'a mail_parser::MessagePart) -> Option<(&'a str, String)> {
    let cid = part.content_id()?.trim_matches(['<', '>']);
    let ct = part.content_type()?;
    let mime = format!("{}/{}", ct.ctype(), ct.subtype()?).to_ascii_lowercase();
    (!cid.is_empty() && quote_html::raster(&mime)).then_some((cid, mime))
}

fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Text as HTML: `<`, `>`, `&` and quotes escaped, line breaks kept.
fn escape(text: &str) -> String {
    escape_markup(text).replace('\n', "<br>\n")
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
fn extract_attachments(msg: &mail_parser::Message, cache: &Path) -> Result<Vec<String>, String> {
    let cids = clean_html(msg).map(|quote| quote.cids).unwrap_or_default();
    let parts: Vec<_> = msg.attachments().filter(|p| {
        p.attachment_name().is_some() && cid_image(p).is_none_or(|(cid, _)| !cids.contains(cid))
    }).collect();
    if parts.is_empty() {
        return Ok(Vec::new());
    }
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default();
    let dir = cache.join(format!("compose/{stamp}-{n}"));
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

/// `<1730301234567.3.origami@example.com>`, unique per message.
fn message_id(address: &str) -> String {
    let domain = address.rsplit_once('@').map_or("origami.invalid", |(_, d)| d);
    let n = MADE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    format!("<{nanos:x}.{}.{n}.origami@{domain}>", std::process::id())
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

    #[test]
    fn explicitly_missing_sender_does_not_choose_another_account() {
        let mut config = Config::default();
        config.accounts.push(account());
        assert_eq!(sender(&config, "").unwrap().address, "me@example.com");
        assert!(sender(&config, "removed@example.com").is_err());
    }

    #[test]
    fn legacy_draft_locations_still_deserialize() {
        let draft: Draft = serde_json::from_str(r#"{
            "account": "me@example.com", "to": "", "cc": "", "bcc": "", "subject": "", "body": "",
            "saved": "old-draft", "origin": {"folder": "Inbox", "id": "original", "flag": "R"}
        }"#).unwrap();
        assert_eq!(draft.saved.as_ref().unwrap().id, "old-draft");
        assert_eq!(draft.origin.as_ref().unwrap().account(&draft), "me@example.com");
    }

    /// Headers a reply needs, Bcc only in the kept copy, and an attachment.
    #[test]
    fn builds_replies_with_attachments() {
        let me = account();
        let file = std::env::temp_dir().join(format!("origami-attach-{}.txt", std::process::id()));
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
        let sent = String::from_utf8(build(&draft, &me, Kind::Send, "<id@example.com>", SystemTime::now(), None).unwrap().formatted()).unwrap();
        let kept = String::from_utf8(build(&draft, &me, Kind::Sent, "<id@example.com>", SystemTime::now(), None).unwrap().formatted()).unwrap();
        assert!(sent.contains("In-Reply-To: <b@x.org>"));
        assert!(sent.contains("References: <a@x.org> <b@x.org>"));
        assert!(sent.contains("From: Me <me@example.com>"));
        assert!(!sent.contains("secret@y.org"));
        assert!(kept.contains("Bcc: secret@y.org"));
        assert!(sent.contains("filename=\"origami-attach-"));
        // An unfinished draft without recipients can still be kept.
        let empty = Draft { account: me.address.clone(), ..Draft::default() };
        assert!(build(&empty, &me, Kind::Draft, "<x@example.com>", SystemTime::now(), None).is_ok());
        fs::remove_file(file).unwrap();
    }

    /// A reply to HTML mail keeps the original's HTML in the quote, and falls
    /// back to plain text once the quote is changed.
    #[test]
    fn replies_to_html_as_html() {
        let me = account();
        let raw = "From: Ann <ann@x.org>\nTo: me@example.com\nSubject: Plans\nMessage-ID: <b@x.org>\nDate: Mon, 12 Oct 2026 10:00:00 +0000\nMIME-Version: 1.0\nContent-Type: multipart/alternative; boundary=\"z\"\n\n--z\nContent-Type: text/plain\n\nFriday?\n--z\nContent-Type: text/html\n\n<html><head><style>p{color:red}</style><script>x()</script></head><body><p><b>Friday</b>?</p><script>y()</script></body></html>\n--z--\n";
        let msg = MessageParser::default().parse(raw.as_bytes()).unwrap();
        let quote = quote_of(&msg, "R", config::Language::En.polish()).unwrap();
        assert!(quote.plain.ends_with("wrote:\n> Friday?"));
        let pl = quote_of(&msg, "R", config::Language::Pl.polish()).unwrap();
        assert!(pl.plain.starts_with("W dniu ") && pl.plain.ends_with("pisze:\n> Friday?"));
        assert!(quote.html.contains("<blockquote type=\"cite\"") && quote.html.contains("<p><b>Friday</b>?</p>") && !quote.html.contains("y()"));
        let draft = Draft {
            account: me.address.clone(),
            to: "ann@x.org".into(),
            subject: "Re: Plans".into(),
            body: format!("Yes <3\n\n{}", quote.plain),
            origin: Some(Origin {
                account: Some("original-owner@example.com".into()),
                folder: "Ważne".into(),
                id: "1.a".into(),
                flag: "R".into(),
            }),
            ..Draft::default()
        };
        let sent = String::from_utf8(build(&draft, &me, Kind::Send, "<i@example.com>", SystemTime::now(), Some(&quote)).unwrap().formatted()).unwrap();
        assert!(sent.contains("multipart/alternative") && sent.contains("text/html"));
        let parsed = MessageParser::default().parse(sent.as_bytes()).unwrap();
        let html = parsed.html_part(0).map(|p| String::from_utf8_lossy(p.contents()).into_owned()).unwrap_or_default();
        assert!(html.contains("Yes &lt;3") && html.contains("<b>Friday</b>"));
        assert!(!sent.contains(ORIGIN_HEADER));
        let kept = String::from_utf8(build(&draft, &me, Kind::Draft, "<i@example.com>", SystemTime::now(), Some(&quote)).unwrap().formatted()).unwrap();
        assert!(kept.contains("X-Origami-Origin: v2"));
        let back = MessageParser::default().parse(kept.as_bytes()).unwrap();
        assert_eq!(Origin::from_message(&back, "saved-owner@example.com"), draft.origin);
        let changed = Draft { body: "Yes\n> Friday? (cut)".into(), ..draft };
        let plain = String::from_utf8(build(&changed, &me, Kind::Send, "<i@example.com>", SystemTime::now(), Some(&quote)).unwrap().formatted()).unwrap();
        assert!(!plain.contains("text/html"));
    }

    #[test]
    fn origin_decodes_legacy_folded_folder_name() {
        let raw = b"X-Origami-Origin: P old-id\r\n\t=?UTF-8?B?V2HFvG5l?=\r\n\r\nDraft";
        let message = MessageParser::default().parse(raw).unwrap();
        assert_eq!(Origin::from_message(&message, "saved-owner@example.com"), Some(Origin {
            account: Some("saved-owner@example.com".into()), folder: "Ważne".into(), id: "old-id".into(), flag: "P".into(),
        }));
    }

    #[test]
    fn html_quote_keeps_layout_and_embedded_rasters_and_removes_active_content() {
        let html = r#"<html><head><style>@import 'https://spy.example/'</style></head>
        <body onload="track()"><table style="background:url(https://spy.example/)">
        <tr><td colspan="2"><b>Safe</b><a href="jav&#x61;script:boom()" onclick="track()">click</a>
        <a href="https://example.com/">ordinary link</a>
        <img src="https://spy.example/1" alt="Remote &lt;image&gt;" srcset="https://spy.example/2">
        <img src="//spy.example/3" alt="Protocol-relative">
        <img src="CID:image%40example" onerror="track()">
        <img src="data:image/png;base64,AA==">
        <img src="data:image/svg+xml;base64,AA==" alt="SVG">
        <script>script-text</script><iframe src="https://spy.example/">frame-text</iframe>
        <form action="https://spy.example/"><button>form-text</button></form>
        <svg><foreignObject><p>foreign-text</p></foreignObject></svg></td></tr></table></body>"#;
        let quote = quote_html::clean(html);
        assert!(quote.html.contains("<td colspan=\"2\"><b>Safe</b><a>click</a>"));
        assert!(quote.html.contains(r#"<a href="https://example.com/">ordinary link</a>"#));
        assert!(quote.html.contains("Remote &lt;image&gt;") && quote.html.contains("Protocol-relative"));
        assert!(quote.html.contains(r#"<img src="cid:image%40example">"#));
        assert!(quote.html.contains(r#"<img src="data:image/png;base64,AA==">"#));
        assert_eq!(quote.cids, HashSet::from(["image@example".to_string()]));
        for unsafe_value in ["spy.example", "onload", "onerror", "onclick", "style", "javascript", "image/svg", "script-text", "frame-text", "form-text", "foreign-text"] {
            assert!(!quote.html.contains(unsafe_value), "unexpected {unsafe_value}: {}", quote.html);
        }
    }

    #[test]
    fn style_end_after_body_marker_cannot_panic() {
        let quote = quote_html::clean("<head><style>body{color:red}<body>oops</style></head><body><p>Ważne</p>");
        assert_eq!(quote.html, "<p>Ważne</p>");
        assert_eq!(quote_html::clean("<p>unfinished <b>HTML").html, "<p>unfinished <b>HTML</b></p>");
    }

    #[test]
    fn forwarded_html_has_typed_related_body_and_no_duplicate_inline_attachment() {
        let raw = b"From: Ann <ann@x.org>\nSubject: Plans\nMIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=m\n\n\
            --m\nContent-Type: multipart/related; boundary=r; type=\"text/html\"\n\n\
            --r\nContent-Type: text/html\n\n<p>Friday<img src=\"cid:picture@x\"></p>\n\
            --r\nContent-Type: image/png; name=picture.png\nContent-Disposition: inline; filename=picture.png\nContent-ID: <picture@x>\nContent-Transfer-Encoding: base64\n\nAA==\n--r--\n\
            --m\nContent-Type: text/plain; name=agenda.txt\nContent-Disposition: attachment; filename=agenda.txt\n\nAn agenda\n--m--\n";
        let message = MessageParser::default().parse(raw).unwrap();
        let quote = quote_of(&message, "P", config::Language::En.polish()).unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let attachments = extract_attachments(&message, scratch.path()).unwrap();
        assert_eq!(attachments.len(), 1);
        let draft = Draft { to: "other@example.com".into(), body: quote.plain.clone(), attachments, ..Draft::default() };
        let sent = build(&draft, &account(), Kind::Send, "<forward@example.com>", SystemTime::now(), Some(&quote)).unwrap().formatted();
        let rebuilt = MessageParser::default().parse(&sent).unwrap();
        let related = rebuilt.parts.iter().find_map(|p| {
            p.content_type().filter(|ct| ct.ctype() == "multipart" && ct.subtype() == Some("related"))
        }).unwrap();
        assert_eq!(related.attribute("type"), Some("text/html"));
        assert_eq!(rebuilt.parts.iter().filter(|p| p.content_type().is_some_and(|t| t.ctype() == "image")).count(), 1);
        assert_eq!(rebuilt.attachments().filter_map(|p| p.attachment_name()).collect::<Vec<_>>(), ["agenda.txt"]);
        assert_eq!(rebuilt.parts.iter().filter_map(MimeHeaders::content_id).collect::<Vec<_>>(), ["picture@x"]);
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
        let message = build(&draft, &me, Kind::Send, "<t@example.com>", SystemTime::now(), None).unwrap();
        let transport = SmtpTransport::builder_dangerous("127.0.0.1").port(port).build();
        transport.send(&message).unwrap();
        let (data, rcpt) = server.join().unwrap();
        assert!(data.contains("Subject: Hello"));
        assert!(data.contains("Hi Ann"));
        assert!(!data.contains("bob@y.org"));
        assert_eq!(rcpt, ["RCPT TO:<ann@x.org>", "RCPT TO:<bob@y.org>"]);
    }
}
