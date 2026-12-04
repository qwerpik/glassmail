//! Settings published by common mail providers. Password advice follows the
//! service, including when it hosts mail for someone else's domain.

use serde::Serialize;

use super::{Endpoint, Servers};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Help {
    Google,
    Microsoft,
    Yahoo,
    Apple,
}

pub(super) fn proton(domain: &str) -> bool {
    matches!(
        domain,
        "proton.me" | "protonmail.com" | "protonmail.ch" | "pm.me"
    )
}

pub(super) fn known(domain: &str, address: &str, local: &str) -> Option<Servers> {
    let full = address;
    let (imap, smtp, port, incoming_user, outgoing_user, help) = match domain {
        "gmail.com" | "googlemail.com" => (
            "imap.gmail.com",
            "smtp.gmail.com",
            465,
            full,
            full,
            Some(Help::Google),
        ),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => (
            "outlook.office365.com",
            "smtp-mail.outlook.com",
            587,
            full,
            full,
            Some(Help::Microsoft),
        ),
        "yahoo.com" | "yahoo.co.uk" | "yahoo.de" | "yahoo.fr" | "ymail.com" | "rocketmail.com" => (
            "imap.mail.yahoo.com",
            "smtp.mail.yahoo.com",
            465,
            full,
            full,
            Some(Help::Yahoo),
        ),
        "icloud.com" | "me.com" | "mac.com" => (
            "imap.mail.me.com",
            "smtp.mail.me.com",
            587,
            local,
            full,
            Some(Help::Apple),
        ),
        "gmx.com" | "gmx.us" | "gmx.co.uk" | "gmx.fr" => {
            ("imap.gmx.com", "mail.gmx.com", 465, full, full, None)
        }
        "gmx.de" | "gmx.net" | "gmx.at" | "gmx.ch" => {
            ("imap.gmx.net", "mail.gmx.net", 465, full, full, None)
        }
        "web.de" => ("imap.web.de", "smtp.web.de", 465, local, local, None),
        "mail.ru" | "inbox.ru" | "list.ru" | "bk.ru" | "internet.ru" => {
            ("imap.mail.ru", "smtp.mail.ru", 465, full, full, None)
        }
        "yandex.com" | "yandex.ru" | "ya.ru" | "yandex.by" | "yandex.kz" => {
            ("imap.yandex.com", "smtp.yandex.com", 465, full, full, None)
        }
        "zoho.com" | "zohomail.com" => ("imap.zoho.com", "smtp.zoho.com", 465, full, full, None),
        "fastmail.com" | "fastmail.fm" | "fastmail.net" | "fastmail.org" => (
            "imap.fastmail.com",
            "smtp.fastmail.com",
            465,
            full,
            full,
            None,
        ),
        "aol.com" | "aim.com" => ("imap.aol.com", "smtp.aol.com", 465, full, full, None),
        "wp.pl" => ("imap.wp.pl", "smtp.wp.pl", 465, local, local, None),
        "o2.pl" | "go2.pl" | "tlen.pl" => ("poczta.o2.pl", "poczta.o2.pl", 465, local, local, None),
        "onet.pl" | "poczta.onet.pl" | "op.pl" | "vp.pl" | "onet.eu" | "autograf.pl"
        | "buziaczek.pl" => (
            "imap.poczta.onet.pl",
            "smtp.poczta.onet.pl",
            465,
            full,
            full,
            None,
        ),
        "interia.pl" | "interia.eu" | "poczta.fm" | "opoczta.pl" | "vip.interia.pl" | "int.pl"
        | "interiowo.pl" => (
            "poczta.interia.pl",
            "poczta.interia.pl",
            465,
            full,
            full,
            None,
        ),
        "cock.li"
        | "airmail.cc"
        | "firemail.cc"
        | "mail.cock.li"
        | "420blaze.it"
        | "aaathats3as.com"
        | "cocaine.ninja"
        | "cock.email"
        | "cumallover.me"
        | "dicksinhisan.us"
        | "getbackinthe.kitchen"
        | "horsefucker.org"
        | "loves.dicksinhisan.us"
        | "national.shitposting.agency"
        | "nigge.rs"
        | "tfwno.gf"
        | "waifu.club"
        | "wants.dicksinhisan.us"
        | "whoresin.space"
        | "yiff.fi" => ("mail.cock.li", "mail.cock.li", 465, full, full, None),
        _ => return None,
    };
    let mut servers = Servers::imap(imap, smtp, port, incoming_user, outgoing_user, help);
    if matches!(help, Some(Help::Apple)) {
        servers.incoming.push(Endpoint::new(imap, 993, full));
    }
    Some(servers)
}

pub(super) fn hosted(exchange: &str, address: &str) -> Option<Servers> {
    let (imap, smtp, port, help) = if exchange == "smtp.google.com"
        || ["aspmx.l.google.com", "aspmx.googlemail.com"]
            .iter()
            .any(|d| under(exchange, d))
        || exchange.starts_with("aspmx") && under(exchange, "googlemail.com")
    {
        ("imap.gmail.com", "smtp.gmail.com", 465, Some(Help::Google))
    } else if under(exchange, "mail.protection.outlook.com") {
        (
            "outlook.office365.com",
            "smtp.office365.com",
            587,
            Some(Help::Microsoft),
        )
    } else if under(exchange, "messagingengine.com") {
        ("imap.fastmail.com", "smtp.fastmail.com", 465, None)
    } else {
        match [
            "zoho.com",
            "zoho.eu",
            "zoho.in",
            "zoho.com.au",
            "zoho.jp",
            "zohocloud.ca",
            "zoho.sa",
        ]
        .into_iter()
        .find(|zone| under(exchange, zone))?
        {
            "zoho.com" => ("imappro.zoho.com", "smtppro.zoho.com", 465, None),
            "zoho.eu" => ("imappro.zoho.eu", "smtppro.zoho.eu", 465, None),
            "zoho.in" => ("imappro.zoho.in", "smtppro.zoho.in", 465, None),
            "zoho.com.au" => ("imappro.zoho.com.au", "smtppro.zoho.com.au", 465, None),
            "zoho.jp" => ("imappro.zoho.jp", "smtppro.zoho.jp", 465, None),
            "zohocloud.ca" => ("imappro.zohocloud.ca", "smtppro.zohocloud.ca", 465, None),
            _ => ("imappro.zoho.sa", "smtppro.zoho.sa", 465, None),
        }
    };
    Some(Servers::imap(imap, smtp, port, address, address, help))
}

/// Match on a DNS label boundary.
fn under(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.'))
}
