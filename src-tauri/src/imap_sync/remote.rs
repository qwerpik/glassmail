use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Read, Write},
};

use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
use imap_proto::{
    Capability, MailboxDatum, NameAttribute, Response, ResponseCode, UidSetMember,
    parser::parse_response,
};
use serde::{Deserialize, Serialize};

use crate::{
    imap_fetch::{fail, maildir_flags, unix_newlines},
    store,
};

#[derive(Clone, Debug)]
pub(super) struct Folder {
    pub server: String,
    pub local: String,
    pub all_mail: bool,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Extensions {
    pub moves: bool,
    pub uidplus: bool,
    pub condstore: bool,
    pub gmail: bool,
    pub(super) special_use: bool,
}

impl Extensions {
    pub fn read(session: &mut imap::Session<impl Read + Write>) -> Result<Self, String> {
        let caps = session.capabilities().map_err(fail)?;
        let has = |want: &str| {
            caps.iter()
                .any(|c| matches!(c, Capability::Atom(s) if s.eq_ignore_ascii_case(want)))
        };
        Ok(Self {
            moves: has("MOVE") || has("IMAP4rev2"),
            uidplus: has("UIDPLUS") || has("IMAP4rev2"),
            condstore: has("CONDSTORE") || has("QRESYNC"),
            gmail: has("X-GM-EXT-1"),
            special_use: has("SPECIAL-USE"),
        })
    }

    pub fn folders(
        self,
        session: &mut imap::Session<impl Read + Write>,
        previous: &HashMap<String, Snapshot>,
    ) -> Result<Vec<Folder>, String> {
        let list = r#"LIST "" "*""#;
        let (raw, _) = if self.special_use {
            match session.run(format!("{list} RETURN (SPECIAL-USE)")) {
                Err(imap::Error::Bad(_) | imap::Error::No(_)) => session.run(list),
                result => result,
            }
        } else {
            session.run(list)
        }
        .map_err(fail)?;
        let mut names = Vec::new();
        for response in responses(&raw)? {
            if let Response::MailboxData(MailboxDatum::List {
                name_attributes,
                name,
                ..
            }) = response
                && !name_attributes
                    .iter()
                    .any(|a| matches!(a, NameAttribute::NoSelect))
                && !name.eq_ignore_ascii_case("INBOX")
            {
                let role = name_attributes.iter().find_map(|attr| match attr {
                    NameAttribute::All => Some("All"),
                    NameAttribute::Archive => Some("Archive"),
                    NameAttribute::Drafts => Some("Drafts"),
                    NameAttribute::Trash => Some("Trash"),
                    NameAttribute::Junk => Some("Junk"),
                    NameAttribute::Sent => Some("Sent"),
                    NameAttribute::Flagged => Some("Starred"),
                    NameAttribute::Extension(a) if a.eq_ignore_ascii_case("\\Important") => {
                        Some("Important")
                    }
                    _ => None,
                });
                let name = name.into_owned();
                let fallback = fallback_role(&name, self.gmail);
                names.push((name, role, fallback));
            }
        }
        names.sort_by(|a, b| {
            a.1.is_none()
                .cmp(&b.1.is_none())
                .then_with(|| {
                    previous
                        .contains_key(&b.0)
                        .cmp(&previous.contains_key(&a.0))
                })
                .then_with(|| a.0.cmp(&b.0))
        });
        let mut out = vec![Folder {
            server: "INBOX".into(),
            local: "Inbox".into(),
            all_mail: false,
        }];
        let reserved_names: HashSet<_> =
            ["Inbox", "All", "Archive", "Drafts", "Trash", "Junk", "Sent"]
                .map(str::to_lowercase)
                .into_iter()
                .collect();
        let mut used = reserved_names.clone();
        used.extend(
            previous
                .values()
                .map(|snapshot| snapshot.local.to_lowercase()),
        );
        let gmail_archive = self.gmail
            && names
                .iter()
                .any(|(_, role, fallback)| role.or(*fallback) == Some("All"));
        for (server, role, fallback) in names {
            let role = role.or(fallback);
            if self.gmail && matches!(role, Some("Starred" | "Important")) {
                continue;
            }
            let all_mail = role == Some("All") && gmail_archive;
            let reserved = match role {
                Some("All") if all_mail => Some("Archive"),
                Some("All") => Some("All"),
                Some("Archive") if gmail_archive => None,
                Some(role @ ("Archive" | "Drafts" | "Trash" | "Junk" | "Sent")) => Some(role),
                _ => None,
            };
            let local =
                if let Some(role) = reserved.filter(|role| !out.iter().any(|f| f.local == *role)) {
                    role.to_owned()
                } else if let Some(old) = previous.get(&server).filter(|old| {
                    !old.local.is_empty()
                        && !reserved_names.contains(&old.local.to_lowercase())
                        && !out
                            .iter()
                            .any(|folder| folder.local.eq_ignore_ascii_case(&old.local))
                }) {
                    old.local.clone()
                } else {
                    let base = store::folder_name(&decode_name(&server))
                        .replace(['#', ':', '*', '?', '"', '<', '>', '|'], "_");
                    let base = base
                        .trim_matches(|c: char| c.is_control() || c.is_whitespace() || c == '.');
                    let base = if base.is_empty() { "Folder" } else { base };
                    let mut unique = base.to_owned();
                    let mut n = 2;
                    while !used.insert(unique.to_lowercase()) {
                        unique = format!("{base} ({n})");
                        n += 1;
                    }
                    unique
                };
            out.push(Folder {
                server,
                local,
                all_mail,
            });
        }
        // Prefer normal labels to Gmail's All Mail when the same message appears in both.
        out.sort_by_key(|folder| folder.all_mail);
        Ok(out)
    }
}

fn fallback_role(name: &str, gmail: bool) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    let name = if gmail {
        lower
            .strip_prefix("[gmail]/")
            .or_else(|| lower.strip_prefix("[google mail]/"))
            .unwrap_or(&lower)
    } else {
        &lower
    };
    match name {
        "sent" | "sent items" | "sent mail" | "sent messages" => Some("Sent"),
        "draft" | "drafts" => Some("Drafts"),
        "trash" | "deleted items" | "deleted messages" | "bin" => Some("Trash"),
        "spam" | "junk" | "junk email" | "junk e-mail" => Some("Junk"),
        "archive" | "archives" => Some("Archive"),
        "all" | "all mail" | "all messages" => Some("All"),
        "starred" => Some("Starred"),
        "important" => Some("Important"),
        _ => None,
    }
}

/// Persist metadata separately from Maildir keys so flags for unchanged UIDs
/// can be reused after a CHANGEDSINCE fetch.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Snapshot {
    #[serde(default)]
    pub local: String,
    pub validity: u32,
    pub modseq: Option<u64>,
    pub last_uid: u32,
    pub messages: BTreeMap<u32, Message>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Message {
    pub identity: String,
    pub flags: String,
}

pub(super) fn snapshot(
    session: &mut imap::Session<impl Read + Write>,
    folder: &str,
    before: Option<&Snapshot>,
    ext: Extensions,
) -> Result<Snapshot, String> {
    let (validity, modseq, exists) = if ext.condstore {
        let (raw, _) = session
            .run(format!("EXAMINE {} (CONDSTORE)", quote(folder)?))
            .map_err(fail)?;
        let (mut validity, mut modseq, mut exists) = (None, None, 0);
        for response in responses(&raw)? {
            match response {
                Response::Data {
                    code: Some(ResponseCode::UidValidity(n)),
                    ..
                } => validity = Some(n),
                Response::Data {
                    code: Some(ResponseCode::HighestModSeq(n)),
                    ..
                } => modseq = Some(n),
                Response::MailboxData(MailboxDatum::Exists(n)) => exists = n,
                _ => {}
            }
        }
        (required_validity(validity, folder)?, modseq, exists)
    } else {
        let mailbox = session.examine(folder).map_err(fail)?;
        (
            required_validity(mailbox.uid_validity, folder)?,
            None,
            mailbox.exists,
        )
    };
    let before = before.filter(|old| old.validity == validity);
    let mut messages = before.map(|old| old.messages.clone()).unwrap_or_default();
    if exists == 0 {
        messages.clear();
    } else {
        // CHANGEDSINCE does not report expunges in a CONDSTORE-only session.
        let uids = session.uid_search("ALL").map_err(fail)?;
        messages.retain(|uid, _| uids.contains(uid));
        let since = before
            .and_then(|old| old.modseq)
            .zip(modseq)
            .filter(|(old, current)| old <= current)
            .map(|(old, _)| old);
        let mut flags = BTreeMap::new();
        if since.is_none_or(|old| Some(old) != modseq) {
            let query = since.map_or_else(
                || "(FLAGS)".into(),
                |old| format!("(FLAGS) (CHANGEDSINCE {old})"),
            );
            let fetched = session.uid_fetch("1:*", query).map_err(fail)?;
            for item in fetched.iter() {
                if let Some(uid) = item.uid {
                    flags.insert(uid, maildir_flags(item.flags()));
                }
            }
        }
        for (uid, message) in &mut messages {
            if let Some(flags) = flags.remove(uid) {
                message.flags = flags;
            }
        }
        let unknown: Vec<_> = uids
            .into_iter()
            .filter(|uid| !messages.contains_key(uid))
            .collect();
        messages.extend(read_identities(session, &unknown)?);
    }
    Ok(Snapshot {
        local: String::new(),
        validity,
        modseq,
        last_uid: before.map_or(0, |old| old.last_uid),
        messages,
    })
}

pub(super) fn read_identities(
    session: &mut imap::Session<impl Read + Write>,
    uids: &[u32],
) -> Result<BTreeMap<u32, Message>, String> {
    let mut messages = BTreeMap::new();
    for chunk in uids.chunks(100) {
        let mut missing_id = Vec::new();
        let fetched = session
            .uid_fetch(
                uid_set(chunk),
                "(UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
            )
            .map_err(fail)?;
        for item in fetched.iter() {
            let (Some(uid), Some(header)) = (item.uid, item.header()) else {
                continue;
            };
            if !chunk.contains(&uid) {
                continue;
            }
            if let Some(id) = store::message_id(header) {
                messages.insert(
                    uid,
                    Message {
                        identity: format!("id:{id}"),
                        flags: maildir_flags(item.flags()),
                    },
                );
            } else {
                missing_id.push(uid);
            }
        }
        if !missing_id.is_empty() {
            for (uid, raw, flags) in bodies(session, &missing_id)? {
                messages.insert(
                    uid,
                    Message {
                        identity: store::key(&raw),
                        flags,
                    },
                );
            }
        }
    }
    Ok(messages)
}

pub(super) fn bodies(
    session: &mut imap::Session<impl Read + Write>,
    uids: &[u32],
) -> Result<Vec<(u32, Vec<u8>, String)>, String> {
    let fetched = session
        .uid_fetch(uid_set(uids), "(UID FLAGS BODY.PEEK[])")
        .map_err(fail)?;
    Ok(fetched
        .iter()
        .filter_map(|item| {
            let (uid, body) = (item.uid?, item.body()?);
            uids.contains(&uid)
                .then(|| (uid, unix_newlines(body), maildir_flags(item.flags())))
        })
        .collect())
}

pub(super) fn matching(
    session: &mut imap::Session<impl Read + Write>,
    identity: &str,
) -> Result<Vec<u32>, String> {
    let query = if let Some(id) = identity
        .strip_prefix("id:")
        .filter(|id| id.is_ascii() && !id.chars().any(char::is_control))
    {
        format!("HEADER Message-ID {}", quote(id)?)
    } else {
        "ALL".into()
    };
    let uids: Vec<_> = session
        .uid_search(query)
        .map_err(fail)?
        .into_iter()
        .collect();
    Ok(read_identities(session, &uids)?
        .into_iter()
        .filter_map(|(uid, item)| (item.identity == identity).then_some(uid))
        .collect())
}

pub(super) fn required_validity(validity: Option<u32>, folder: &str) -> Result<u32, String> {
    validity
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("IMAP: missing UIDVALIDITY for {folder}"))
}

pub(super) fn remove(
    session: &mut imap::Session<impl Read + Write>,
    uid: u32,
    uidplus: bool,
) -> Result<(), String> {
    if !uidplus {
        ensure_expunge(session, uid)?;
    }
    let set = uid.to_string();
    session
        .uid_store(&set, "+FLAGS.SILENT (\\Deleted)")
        .map_err(fail)?;
    if uidplus {
        session.uid_expunge(&set).map_err(fail)?;
    } else {
        ensure_expunge(session, uid)?;
        session.expunge().map_err(fail)?;
    }
    Ok(())
}

fn ensure_expunge(session: &mut imap::Session<impl Read + Write>, uid: u32) -> Result<(), String> {
    if session
        .uid_search("DELETED")
        .map_err(fail)?
        .iter()
        .any(|&other| other != uid)
    {
        return Err(
            "IMAP: cannot expunge while another client has messages marked for deletion".into(),
        );
    }
    Ok(())
}

pub(super) fn flag_names(letters: &str) -> String {
    [('F', "\\Flagged"), ('R', "\\Answered"), ('S', "\\Seen")]
        .into_iter()
        .filter_map(|(letter, name)| letters.contains(letter).then_some(name))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A COPYUID may come in the tagged COPY result or as an untagged OK during MOVE.
pub(super) fn copy_uid(raw: &[u8], source: u32) -> Option<(u32, u32)> {
    responses(raw).ok()?.into_iter().find_map(|response| {
        let code = match response {
            Response::Data { code, .. } | Response::Done { code, .. } => code?,
            _ => return None,
        };
        match code {
            ResponseCode::CopyUid(validity, from, to) => match (from.as_slice(), to.as_slice()) {
                ([UidSetMember::Uid(uid)], [UidSetMember::Uid(dest)]) if *uid == source => {
                    Some((validity, *dest))
                }
                _ => None,
            },
            _ => None,
        }
    })
}

fn responses(mut raw: &[u8]) -> Result<Vec<Response<'_>>, String> {
    let mut out = Vec::new();
    while !raw.is_empty() {
        let (next, response) =
            parse_response(raw).map_err(|_| "IMAP: could not read server response")?;
        out.push(response);
        raw = next;
    }
    Ok(out)
}

pub(super) fn quote(text: &str) -> Result<String, String> {
    if text.chars().any(char::is_control) {
        return Err("IMAP: invalid mailbox or search name".into());
    }
    Ok(format!(
        "\"{}\"",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

fn uid_set(uids: &[u32]) -> String {
    uids.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

pub(super) fn encode_name(name: &str) -> String {
    let mut out = String::new();
    let mut units = Vec::new();
    let flush = |units: &mut Vec<u8>| {
        let encoded = STANDARD_NO_PAD.encode(&*units).replace('/', ",");
        units.clear();
        format!("&{encoded}-")
    };
    for c in name.chars() {
        if (' '..='~').contains(&c) {
            if !units.is_empty() {
                out.push_str(&flush(&mut units));
            }
            out.push(c);
            if c == '&' {
                out.push('-');
            }
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                units.extend(unit.to_be_bytes());
            }
        }
    }
    if !units.is_empty() {
        out.push_str(&flush(&mut units));
    }
    out
}

fn decode_name(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some((prefix, encoded)) = rest.split_once('&') {
        let Some((encoded, next)) = encoded.split_once('-') else {
            break;
        };
        out.push_str(prefix);
        if encoded.is_empty() {
            out.push('&');
        } else if let Ok(bytes) = STANDARD_NO_PAD.decode(encoded.replace(',', "/"))
            && bytes.len().is_multiple_of(2)
            && let Ok(decoded) = String::from_utf16(
                &bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_be_bytes)
                    .collect::<Vec<_>>(),
            )
        {
            out.push_str(&decoded);
        } else {
            out.push('&');
            out.push_str(encoded);
            out.push('-');
        }
        rest = next;
    }
    out.push_str(rest);
    out
}
