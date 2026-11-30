//! Full-text search: one tantivy index per Maildir, in `index/` in the data
//! folder, brought up to date with the files before each search. Every word
//! must start a word in the sender, subject or body (case and diacritics
//! don't matter); sender hits rank above subject hits, subject above body,
//! newest first within a rank. `from:`, `to:`, `subject:`, `has:attachment`,
//! `is:unread`, `is:flagged`, `after:` and `before:` narrow it down, and
//! `in:all` (or `in:` a folder's name) looks beyond the folder shown.

use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Bound,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use chrono::{Local, NaiveDate, TimeZone};
use mail_parser::{Address, MessageParser, MimeHeaders};
use tantivy::{
    Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term,
    collector::{DocSetCollector, TopDocs},
    directory::MmapDirectory,
    query::{BooleanQuery, BoostQuery, ConstScoreQuery, DisjunctionMaxQuery, Occur, Query, RangeQuery, RegexQuery, TermQuery},
    schema::{FAST, Field, INDEXED, IndexRecordOption, STORED, STRING, Schema, TextFieldIndexing, TextOptions, Value},
    tokenizer::{AsciiFoldingFilter, LowerCaser, SimpleTokenizer, TextAnalyzer, TokenStream},
};

use crate::{config, maildir};

/// Bumped when the schema changes; an index of another version is rebuilt.
const VERSION: &str = "2";
const TOKENIZER: &str = "fold";
const LIMIT: usize = 5000;

#[derive(Clone, Copy)]
struct Fields {
    /// `folder` + U+0001 + file key: what a document is, for updates.
    id: Field,
    folder: Field,
    key: Field,
    from: Field,
    to: Field,
    subject: Field,
    body: Field,
    date: Field,
    attachment: Field,
}

struct Open {
    writer: IndexWriter,
    reader: IndexReader,
    fields: Fields,
    analyzer: TextAnalyzer,
    /// Documents in the index, by `id`.
    ids: HashSet<String>,
    /// Flags of every message as of the last sync, by `id`.
    flags: HashMap<String, String>,
}

static OPEN: LazyLock<Mutex<HashMap<PathBuf, Open>>> = LazyLock::new(Default::default);

/// The messages that match `query`, best first, as (folder, key): in
/// `folder`, unless the query says `in:all` or `in:` another folder.
pub fn search(account: &str, folder: &str, query: &str) -> Result<Vec<(String, String)>, String> {
    let root = maildir::root(account)?;
    let folders: Vec<String> = maildir::folder_dirs(&root).into_iter().map(|(name, _)| name).collect();
    let within = scope(query, folder, &folders);
    let mut all = OPEN.lock().map_err(|e| e.to_string())?;
    if !all.contains_key(&root) {
        all.insert(root.clone(), open(&root).map_err(|e| format!("The search index can't be opened: {e}"))?);
    }
    let open = all.get_mut(&root).ok_or("The search index isn't open")?;
    sync(open, &root).map_err(|e| format!("The search index can't be updated: {e}"))?;
    query_open(open, within.as_deref(), query)
}

/// The folder a search looks in: the one shown, the one `in:` names (its
/// name in any case), or every folder (None) for `in:all`.
fn scope(query: &str, shown: &str, folders: &[String]) -> Option<String> {
    let asked = query.split_whitespace().filter_map(|w| w.split_once(':')).filter(|(k, _)| k.eq_ignore_ascii_case("in")).map(|(_, v)| v).next_back();
    match asked {
        None | Some("") => Some(shown.to_string()),
        Some(v) if ["all", "anywhere", "*"].iter().any(|a| v.eq_ignore_ascii_case(a)) => None,
        Some(v) => Some(folders.iter().find(|f| f.eq_ignore_ascii_case(v)).cloned().unwrap_or_else(|| v.to_string())),
    }
}

fn query_open(open: &mut Open, folder: Option<&str>, query: &str) -> Result<Vec<(String, String)>, String> {
    let parsed = Parsed::read(query, &mut open.analyzer);
    let f = open.fields;
    let mut must: Vec<(Occur, Box<dyn Query>)> = Vec::new();
    if let Some(folder) = folder {
        must.push(filter(TermQuery::new(Term::from_field_text(f.folder, folder), IndexRecordOption::Basic)));
    }
    for word in &parsed.words {
        let sides: Vec<Box<dyn Query>> = [(f.from, 3.0), (f.subject, 2.0), (f.body, 1.0)]
            .into_iter()
            .map(|(field, weight)| Box::new(BoostQuery::new(Box::new(prefix(word, field)), weight)) as Box<dyn Query>)
            .collect();
        must.push((Occur::Must, Box::new(DisjunctionMaxQuery::new(sides))));
    }
    for (words, field) in [(&parsed.from, f.from), (&parsed.to, f.to), (&parsed.subject, f.subject)] {
        must.extend(words.iter().map(|w| filter(prefix(w, field))));
    }
    if parsed.attachment {
        must.push(filter(TermQuery::new(Term::from_field_u64(f.attachment, 1), IndexRecordOption::Basic)));
    }
    if parsed.after.is_some() || parsed.before.is_some() {
        let lower = parsed.after.map_or(Bound::Unbounded, |t| Bound::Included(Term::from_field_i64(f.date, t)));
        let upper = parsed.before.map_or(Bound::Unbounded, |t| Bound::Excluded(Term::from_field_i64(f.date, t)));
        must.push(filter(RangeQuery::new(lower, upper)));
    }
    if must.is_empty() {
        must.push((Occur::Must, Box::new(tantivy::query::AllQuery)));
    }
    let searcher = open.reader.searcher();
    // Flags live in the Maildir, so the index must return all candidates when
    // a flag filter could remove the highest-scoring results.
    let limit = if parsed.unread || parsed.flagged { (searcher.num_docs() as usize).max(1) } else { LIMIT };
    let hits = searcher.search(&BooleanQuery::new(must), &TopDocs::with_limit(limit).order_by_score()).map_err(|e| e.to_string())?;
    let mut found: Vec<(i64, i64, String, String)> = Vec::with_capacity(hits.len());
    for (score, address) in hits {
        let doc: TantivyDocument = searcher.doc(address).map_err(|e| e.to_string())?;
        let text = |field| doc.get_first(field).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let id = text(f.id);
        let flags = open.flags.get(&id).map(String::as_str).unwrap_or_default();
        if (parsed.unread && flags.contains('S')) || (parsed.flagged && !flags.contains('F')) {
            continue;
        }
        let date = doc.get_first(f.date).and_then(|v| v.as_i64()).unwrap_or_default();
        // The folder isn't stored on its own; the id starts with it.
        let folder = id.split_once('\u{1}').map(|(folder, _)| folder.to_string()).unwrap_or_default();
        found.push(((score * 10.0).round() as i64, date, folder, text(f.key)));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    Ok(found.into_iter().take(LIMIT).map(|(_, _, folder, key)| (folder, key)).collect())
}

/// Brings every Maildir's index up to date; run at start, so the first
/// search doesn't wait for a big mailbox.
pub fn warm() {
    for source in maildir::sources() {
        let Ok(mut all) = OPEN.lock() else { return };
        if !all.contains_key(&source.root)
            && let Ok(open) = open(&source.root)
        {
            all.insert(source.root.clone(), open);
        }
        if let Some(open) = all.get_mut(&source.root) {
            let _ = sync(open, &source.root);
        }
    }
}

/// A clause that narrows the results without changing their order.
fn filter(query: impl Query) -> (Occur, Box<dyn Query>) {
    (Occur::Must, Box::new(ConstScoreQuery::new(Box::new(query), 0.0)))
}

/// Words in `field` that start with `word` (already folded: letters and digits).
fn prefix(word: &str, field: Field) -> RegexQuery {
    let pattern: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
    RegexQuery::from_pattern(&format!("{pattern}.*"), field).unwrap_or_else(|_| RegexQuery::from_pattern("", field).expect("empty pattern"))
}

fn analyzer() -> TextAnalyzer {
    TextAnalyzer::builder(SimpleTokenizer::default()).filter(LowerCaser).filter(AsciiFoldingFilter).build()
}

fn open(root: &Path) -> tantivy::Result<Open> {
    let mut h = DefaultHasher::new();
    root.hash(&mut h);
    open_dir(&config::data_dir().join("index").join(format!("{:016x}", h.finish())))
}

fn open_dir(dir: &Path) -> tantivy::Result<Open> {
    let version = dir.join("glassmail-version");
    if fs::read_to_string(&version).ok().as_deref() != Some(VERSION) {
        let _ = fs::remove_dir_all(dir);
    }
    fs::create_dir_all(dir)?;
    fs::write(&version, VERSION)?;

    let mut b = Schema::builder();
    let text = TextOptions::default()
        .set_indexing_options(TextFieldIndexing::default().set_tokenizer(TOKENIZER).set_index_option(IndexRecordOption::Basic));
    let fields = Fields {
        id: b.add_text_field("id", STRING | STORED),
        folder: b.add_text_field("folder", STRING),
        key: b.add_text_field("key", STORED),
        from: b.add_text_field("from", text.clone()),
        to: b.add_text_field("to", text.clone()),
        subject: b.add_text_field("subject", text.clone()),
        body: b.add_text_field("body", text),
        date: b.add_i64_field("date", INDEXED | FAST | STORED),
        attachment: b.add_u64_field("attachment", INDEXED),
    };
    let index = Index::open_or_create(MmapDirectory::open(dir)?, b.build())?;
    index.tokenizers().register(TOKENIZER, analyzer());
    let writer = index.writer_with_num_threads(1, 20_000_000)?;
    let reader = index.reader_builder().reload_policy(ReloadPolicy::Manual).try_into()?;
    let searcher = reader.searcher();
    let mut ids = HashSet::new();
    for address in searcher.search(&tantivy::query::AllQuery, &DocSetCollector)? {
        let doc: TantivyDocument = searcher.doc(address)?;
        if let Some(id) = doc.get_first(fields.id).and_then(|v| v.as_str()) {
            ids.insert(id.to_string());
        }
    }
    Ok(Open { writer, reader, fields, analyzer: analyzer(), ids, flags: HashMap::new() })
}

/// Adds messages that aren't in the index yet and drops ones that are gone.
fn sync(open: &mut Open, root: &Path) -> tantivy::Result<()> {
    let mut present: HashMap<String, (String, maildir::Entry)> = HashMap::new();
    for (folder, dir) in maildir::folder_dirs(root) {
        for e in maildir::entries(&dir) {
            present.insert(format!("{folder}\u{1}{}", e.key), (folder.clone(), e));
        }
    }
    open.flags = present.iter().map(|(id, (_, e))| (id.clone(), e.flags.clone())).collect();
    let gone: Vec<String> = open.ids.iter().filter(|id| !present.contains_key(*id)).cloned().collect();
    let new: Vec<&String> = present.keys().filter(|id| !open.ids.contains(*id)).collect();
    if gone.is_empty() && new.is_empty() {
        return Ok(());
    }
    for id in &gone {
        open.writer.delete_term(Term::from_field_text(open.fields.id, id));
        open.ids.remove(id);
    }
    for id in new {
        let (folder, entry) = &present[id];
        if let Some(doc) = fs::read(&entry.path).ok().and_then(|raw| document(&open.fields, id, folder, &entry.key, &raw)) {
            open.writer.add_document(doc)?;
        }
        open.ids.insert(id.clone());
    }
    open.writer.commit()?;
    open.reader.reload()?;
    Ok(())
}

fn document(f: &Fields, id: &str, folder: &str, key: &str, raw: &[u8]) -> Option<TantivyDocument> {
    let msg = MessageParser::default().parse(raw)?;
    let people = |list: Option<&Address>| {
        list.map(|l| l.iter().map(|a| format!("{} {}", a.name().unwrap_or_default(), a.address().unwrap_or_default())).collect::<Vec<_>>().join(" "))
            .unwrap_or_default()
    };
    // Pictures placed in the text (`cid:`) are part of it, not attachments.
    let names: Vec<&str> = msg.attachments().filter(|p| p.content_id().is_none()).filter_map(|p| p.attachment_name()).collect();
    let mut doc = TantivyDocument::default();
    doc.add_text(f.id, id);
    doc.add_text(f.folder, folder);
    doc.add_text(f.key, key);
    doc.add_text(f.from, people(msg.from()));
    doc.add_text(f.to, format!("{} {}", people(msg.to()), people(msg.cc())));
    doc.add_text(f.subject, msg.subject().unwrap_or_default());
    // Attachment names count as body text, so "invoice" finds invoice.pdf.
    doc.add_text(f.body, format!("{} {}", msg.body_text(0).unwrap_or_default(), names.join(" ")));
    doc.add_i64(f.date, msg.date().map(|d| d.to_timestamp()).unwrap_or_default());
    doc.add_u64(f.attachment, u64::from(!names.is_empty()));
    Some(doc)
}

/// A search as typed: plain words and `key:value` filters.
#[derive(Default, Debug, PartialEq)]
struct Parsed {
    words: Vec<String>,
    from: Vec<String>,
    to: Vec<String>,
    subject: Vec<String>,
    attachment: bool,
    unread: bool,
    flagged: bool,
    after: Option<i64>,
    before: Option<i64>,
}

impl Parsed {
    fn read(query: &str, analyzer: &mut TextAnalyzer) -> Parsed {
        let mut out = Parsed::default();
        let mut fold = |text: &str| {
            let mut words = Vec::new();
            let mut stream = analyzer.token_stream(text);
            while stream.advance() {
                words.push(stream.token().text.clone());
            }
            words
        };
        for part in query.split_whitespace() {
            let (key, value) = part.split_once(':').unwrap_or(("", part));
            match (key.to_lowercase().as_str(), value.to_lowercase().as_str()) {
                ("from", v) if !v.is_empty() => out.from.extend(fold(v)),
                ("to", v) if !v.is_empty() => out.to.extend(fold(v)),
                ("subject", v) if !v.is_empty() => out.subject.extend(fold(v)),
                ("has", "attachment" | "attachments" | "file" | "files") => out.attachment = true,
                ("is", "unread") => out.unread = true,
                ("is", "flagged") => out.flagged = true,
                ("after", v) if day(v).is_some() => out.after = day(v),
                ("before", v) if day(v).is_some() => out.before = day(v),
                // Where to look; `scope` reads it.
                ("in", _) => {}
                _ => out.words.extend(fold(part)),
            }
        }
        out
    }
}

/// `2026`, `2026-10` or `2026-10-30` as a timestamp: the start of that year,
/// month or day, so `before:2026-10` means before October.
fn day(value: &str) -> Option<i64> {
    let mut parts = value.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next().map_or(Some(1), |m| m.parse().ok())?;
    let day: u32 = parts.next().map_or(Some(1), |d| d.parse().ok())?;
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    Local.from_local_datetime(&date.and_hms_opt(0, 0, 0)?).earliest().map(|d| d.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_filters_and_folds_words() {
        let p = Parsed::read("Żółć from:Anna@x.org has:attachment is:unread after:2026-10 re:lunch", &mut analyzer());
        assert_eq!(p.words, ["zolc", "re", "lunch"]);
        assert_eq!(p.from, ["anna", "x", "org"]);
        assert!(p.attachment && p.unread && !p.flagged);
        assert_eq!(p.after, day("2026-10-01"));
        assert!(p.before.is_none());
        assert!(day("2026-13").is_none());
    }

    #[test]
    fn in_picks_the_folder() {
        let folders = ["Inbox".to_string(), "Sent".to_string()];
        assert_eq!(scope("lunch", "Inbox", &folders).as_deref(), Some("Inbox"));
        assert_eq!(scope("lunch in:all", "Inbox", &folders), None);
        assert_eq!(scope("in:sent lunch", "Inbox", &folders).as_deref(), Some("Sent"));
        assert_eq!(scope("in:Nowhere", "Inbox", &folders).as_deref(), Some("Nowhere"));
    }

    #[test]
    fn flag_filters_find_older_hits_across_folders_before_limiting() {
        let scratch = tempfile::tempdir().unwrap();
        let mut open = open_dir(scratch.path()).unwrap();
        for i in 0..=LIMIT {
            let key = i.to_string();
            let (folder, flags, raw): (_, _, &[u8]) = if i == LIMIT {
                ("Archive", "F", b"Subject: Old\nDate: Wed, 21 Oct 2020 10:00:00 +0000\n\nneedle")
            } else {
                ("Inbox", "S", b"Subject: Needle\nDate: Wed, 21 Oct 2026 10:00:00 +0000\n\nmessage")
            };
            let id = format!("{folder}\u{1}{key}");
            open.writer.add_document(document(&open.fields, &id, folder, &key, raw).unwrap()).unwrap();
            open.flags.insert(id, flags.into());
        }
        open.writer.commit().unwrap();
        open.reader.reload().unwrap();
        for query in ["in:all is:flagged", "in:all is:unread", "in:all needle is:unread"] {
            let hits = query_open(&mut open, None, query).unwrap();
            assert_eq!(hits, [("Archive".into(), LIMIT.to_string())], "{query}");
        }
    }

    /// Indexes a small Maildir and finds by sender, body, filters and folder.
    #[test]
    fn finds_mail() {
        let base = std::env::temp_dir().join(format!("glassmail-index-{}", std::process::id()));
        let root = base.join("mail");
        for sub in ["cur", "new", "tmp"] {
            fs::create_dir_all(root.join(sub)).unwrap();
        }
        let sep = crate::store::FLAG_SEPARATOR;
        let path = |name: &str, flags: &str| root.join("cur").join(format!("{name}{sep}{flags}"));
        let mail = |name, flags, text: &str| fs::write(path(name, flags), text).unwrap();
        mail("1.a", "S", "From: Zofia Łęcka <zofia@x.org>\nSubject: Plans\nDate: Mon, 12 Oct 2026 10:00:00 +0000\n\nLet's meet on Friday.");
        mail("2.b", "", "From: Bob <bob@y.org>\nSubject: Zofia's birthday\nDate: Tue, 20 Oct 2026 10:00:00 +0000\n\nCake?");
        mail("3.c", "", "From: Carl <carl@z.org>\nSubject: Notes\nDate: Wed, 21 Oct 2026 10:00:00 +0000\n\nAsk zofia about it.");
        let mut open = open_dir(&base.join("index")).unwrap();
        let mut found = |q: &str| -> Vec<String> {
            sync(&mut open, &root).unwrap();
            query_open(&mut open, Some("Inbox"), q).unwrap().into_iter().map(|(_, key)| key).collect()
        };
        // Sender first, then subject, then body.
        assert_eq!(found("zof"), ["1.a", "2.b", "3.c"]);
        assert_eq!(found("lecka friday"), ["1.a"]);
        assert_eq!(found("is:unread zofia"), ["2.b", "3.c"]);
        assert_eq!(found("before:2026-10-20"), ["1.a"]);
        assert_eq!(found("from:bob"), ["2.b"]);
        fs::remove_file(path("2.b", "")).unwrap();
        assert_eq!(found("zofia"), ["1.a", "3.c"]);
        // in:all reaches other folders; a folder alone finds nothing there.
        fs::create_dir_all(root.join(".Sent/cur")).unwrap();
        fs::write(root.join(".Sent/cur/4.d:2,S"), "From: Me <me@x.org>\nSubject: Re: Plans\nDate: Thu, 22 Oct 2026 10:00:00 +0000\n\nFriday works.").unwrap();
        assert_eq!(found("friday"), ["1.a"]);
        let everywhere: Vec<(String, String)> = query_open(&mut open, None, "friday").unwrap();
        assert_eq!(everywhere, [("Sent".to_string(), "4.d".to_string()), ("Inbox".to_string(), "1.a".to_string())]);
        assert_eq!(query_open(&mut open, None, "").unwrap().len(), 3);
        drop(open);
        fs::remove_dir_all(&base).unwrap();
    }
}
