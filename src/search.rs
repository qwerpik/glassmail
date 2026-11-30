//! Search as you type. Every word typed must start a word in the sender,
//! subject or preview; case and diacritics don't matter ("zolc" finds
//! "żółć"). `is:unread`, `is:flagged` and `has:attachment` narrow it at once;
//! `in:all` waits for the index. Sender hits rank above subject hits, subject above preview, and
//! messages with the same rank stay newest first.

use crate::api::Summary;

const SENDER: u32 = 3;
const SUBJECT: u32 = 2;
const PREVIEW: u32 = 1;

/// The filters the quick search understands; the index knows the rest.
pub const FLAGS: [&str; 3] = ["is:unread", "is:flagged", "has:attachment"];

pub fn filter(list: &[Summary], query: &str) -> Vec<Summary> {
    let has = |flag: &str| query.split_whitespace().any(|t| t.eq_ignore_ascii_case(flag));
    let (unread, flagged, attachment) = (has(FLAGS[0]), has(FLAGS[1]), has(FLAGS[2]));
    // `in:` is for the index (it looks in other folders); the quick search ignores it.
    let rest: Vec<&str> = query
        .split_whitespace()
        .filter(|t| !FLAGS.iter().any(|f| t.eq_ignore_ascii_case(f)) && !t.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("in:")))
        .collect();
    let query = fold(&rest.join(" "));
    let terms: Vec<&str> = words(&query).collect();
    let list = list.iter().filter(|m| (!unread || m.unread) && (!flagged || m.flagged) && (!attachment || m.attachment));
    if terms.is_empty() {
        return list.cloned().collect();
    }
    let mut hits: Vec<(u32, &Summary)> = list
        .filter_map(|m| {
            let fields = [
                (fold(&m.from), SENDER),
                (fold(m.subject.as_deref().unwrap_or_default()), SUBJECT),
                (fold(&m.snippet), PREVIEW),
            ];
            terms
                .iter()
                .map(|t| fields.iter().filter(|(text, _)| words(text).any(|w| w.starts_with(t))).map(|(_, r)| *r).max())
                .sum::<Option<u32>>()
                .map(|rank| (rank, m))
        })
        .collect();
    // Stable, so equal ranks keep the list's newest-first order.
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    hits.into_iter().map(|(_, m)| m.clone()).collect()
}

fn words(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

/// Lower case without diacritics, for the languages mail here arrives in.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ą' | 'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'ć' | 'č' | 'ç' => 'c',
            'ę' | 'é' | 'è' | 'ë' | 'ê' | 'ě' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ł' => 'l',
            'ń' | 'ñ' | 'ň' => 'n',
            'ó' | 'ö' | 'ô' | 'ò' | 'õ' => 'o',
            'ř' => 'r',
            'ś' | 'š' => 's',
            'ú' | 'ü' | 'ů' | 'ù' | 'û' => 'u',
            'ź' | 'ż' | 'ž' => 'z',
            c => c,
        })
        .collect()
}
