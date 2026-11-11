//! Address suggestions while typing To, Cc or Bcc: the people in your mail
//! (`contacts` in `src-tauri/src/maildir.rs`) that the address being typed
//! (the part after the last comma) could be, best first.

use crate::api::Contact;
use crate::search::fold;

/// How many suggestions show at once.
const SHOWN: usize = 6;

/// What's being typed: the text after the last comma or semicolon.
fn typed(field: &str) -> &str {
    field.rsplit([',', ';']).next().unwrap_or_default().trim_start()
}

/// The people `field`'s last address could be, leaving out ones already in it.
pub fn matches(contacts: &[Contact], field: &str) -> Vec<Contact> {
    let q = fold(typed(field).trim());
    if q.is_empty() {
        return Vec::new();
    }
    let done = fold(&field[..field.len() - typed(field).len()]);
    contacts
        .iter()
        .filter(|c| {
            let (name, address) = (fold(&c.name), fold(&c.address));
            !done.contains(&address)
                && (address.starts_with(&q) || name.starts_with(&q) || name.split_whitespace().any(|w| w.starts_with(&q)))
        })
        .take(SHOWN)
        .cloned()
        .collect()
}

/// `Ann <ann@x.pl>`, quoting a name that has commas or brackets in it.
pub fn format(c: &Contact) -> String {
    match c.name.trim() {
        "" => c.address.clone(),
        name if name.contains([',', ';', '"', '<', '>', '@', '(', ')', '[', ']', ':']) => {
            format!("\"{}\" <{}>", name.replace('"', ""), c.address)
        }
        name => format!("{name} <{}>", c.address),
    }
}

/// `field` with its last address replaced by `c`, ready for the next one.
pub fn accept(field: &str, c: &Contact) -> String {
    let kept = &field[..field.len() - typed(field).len()];
    let kept = kept.trim_end();
    if kept.is_empty() { format!("{}, ", format(c)) } else { format!("{kept} {}, ", format(c)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(name: &str, address: &str) -> Contact {
        Contact { name: name.into(), address: address.into() }
    }

    #[test]
    fn suggests_by_any_name_word_or_address_and_skips_ones_already_there() {
        let people = [c("Anna Żółkowska", "anna@x.pl"), c("Bob", "bob@y.com"), c("", "zofia@z.pl")];
        let names = |field: &str| matches(&people, field).into_iter().map(|c| c.address).collect::<Vec<_>>();
        assert_eq!(names("zol"), ["anna@x.pl"]);
        assert_eq!(names("zo"), ["anna@x.pl", "zofia@z.pl"]);
        assert_eq!(names("Bob <bob@y.com>, b"), Vec::<String>::new());
        assert_eq!(names("anna@x.pl, "), Vec::<String>::new());
    }

    #[test]
    fn accepting_replaces_what_was_typed() {
        assert_eq!(accept("an", &c("Anna", "anna@x.pl")), "Anna <anna@x.pl>, ");
        assert_eq!(accept("bob@y.com, an", &c("Anna", "anna@x.pl")), "bob@y.com, Anna <anna@x.pl>, ");
        assert_eq!(accept("z", &c("Nowak, Jan", "jan@x.pl")), "\"Nowak, Jan\" <jan@x.pl>, ");
        assert_eq!(accept("z", &c("", "zofia@z.pl")), "zofia@z.pl, ");
    }
}
