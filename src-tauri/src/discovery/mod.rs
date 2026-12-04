//! Automatic setup only sends the domain during discovery. Credentials go to
//! candidate mail servers once their encrypted connection is established.

mod providers;
#[cfg(test)]
mod tests;

use std::{collections::HashMap, net::IpAddr, sync::Arc, time::Duration};

use hickory_resolver::{
    TokioResolver,
    config::{CLOUDFLARE, ResolverConfig},
    proto::rr::RData,
};
use serde::Serialize;
use tokio::{task::JoinSet, time::timeout};

use crate::{
    config::{Account, Protocol, Security, Smtp},
    fetch, send, tls,
};
use providers::Help;

const PROBE_TIME: Duration = Duration::from_secs(10);
const LOOKUP_TIME: Duration = Duration::from_secs(5);
const MAX_XML: usize = 64 * 1024;
const MAX_ENDPOINTS: usize = 4;
const PASSWORD_ERROR: &str = "didn't accept the password";

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Progress {
    Looking,
    Checking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", content = "provider", rename_all = "snake_case")]
pub(crate) enum Failure {
    Address,
    Password,
    Server,
    Proton,
    SignIn(Help),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Endpoint {
    host: String,
    port: u16,
    security: Security,
    username: String,
}

impl Endpoint {
    fn new(host: &str, port: u16, username: &str) -> Self {
        let security = if matches!(port, 143 | 587) {
            Security::Starttls
        } else {
            Security::Tls
        };
        Self {
            host: host.into(),
            port,
            security,
            username: username.into(),
        }
    }
}

struct Servers {
    protocol: Protocol,
    incoming: Vec<Endpoint>,
    outgoing: Vec<Endpoint>,
    help: Option<Help>,
}

impl Servers {
    fn imap(
        imap: &str,
        smtp: &str,
        smtp_port: u16,
        user: &str,
        smtp_user: &str,
        help: Option<Help>,
    ) -> Self {
        Self {
            protocol: Protocol::Imap,
            incoming: vec![Endpoint::new(imap, 993, user)],
            outgoing: vec![Endpoint::new(smtp, smtp_port, smtp_user)],
            help,
        }
    }

    fn guesses(domain: &str, address: &str) -> Self {
        Self {
            protocol: Protocol::Imap,
            incoming: ["imap", "mail"]
                .into_iter()
                .flat_map(|prefix| {
                    [993, 143]
                        .map(|port| Endpoint::new(&format!("{prefix}.{domain}"), port, address))
                })
                .collect(),
            outgoing: [465, 587]
                .map(|port| Endpoint::new(&format!("smtp.{domain}"), port, address))
                .into(),
            help: None,
        }
    }
}

pub(crate) async fn discover(
    address: &str,
    name: String,
    password: String,
    progress: impl Fn(Progress),
) -> Result<Account, Failure> {
    discover_from(address, name, password, progress, Source::Public).await
}

enum Source {
    Public,
    #[cfg(test)]
    Local {
        imaps: u16,
        smtps: u16,
    },
}

async fn discover_from(
    address: &str,
    name: String,
    password: String,
    progress: impl Fn(Progress),
    source: Source,
) -> Result<Account, Failure> {
    let address = address.trim();
    let (local, domain) = address.rsplit_once('@').ok_or(Failure::Address)?;
    let domain = domain.to_ascii_lowercase();
    if local.is_empty() || !dns_name(&domain) || address.parse::<lettre::Address>().is_err() {
        return Err(Failure::Address);
    }
    if password.is_empty() || password.contains(['\r', '\n', '\0']) {
        return Err(Failure::Password);
    }
    if providers::proton(&domain) {
        return Err(Failure::Proton);
    }
    let mut probes = Probes::new(address, name, password);
    progress(Progress::Looking);
    match source {
        Source::Public => {}
        #[cfg(test)]
        Source::Local { imaps, smtps } => {
            let mut guesses = Servers::guesses(&domain, address);
            // Keep the guessed protocol and usernames, and route both TLS
            // endpoints straight to GreenMail. Never use public DNS here.
            guesses.incoming.truncate(1);
            guesses.outgoing.truncate(1);
            guesses.incoming[0].host = "127.0.0.1".into();
            guesses.incoming[0].port = imaps;
            guesses.outgoing[0].host = "127.0.0.1".into();
            guesses.outgoing[0].port = smtps;
            return probes
                .verify(guesses, &progress)
                .await
                .ok_or_else(|| probes.rejected.unwrap_or(Failure::Server));
        }
    }
    let known = providers::known(&domain, address, local);
    let help = known.as_ref().and_then(|s| s.help);
    if let Some(servers) = known
        && let Some(account) = probes.verify(servers, &progress).await
    {
        return Ok(account);
    }

    progress(Progress::Looking);
    if let Some(client) = client() {
        let ispdb = format!("https://autoconfig.thunderbird.net/v1.1/{domain}");
        if let Some(mut servers) = xml_at(&client, &ispdb, address, local, &domain).await {
            servers.help = help;
            if let Some(account) = probes.verify(servers, &progress).await {
                return Ok(account);
            }
        }

        progress(Progress::Looking);
        let subdomain = format!("https://autoconfig.{domain}/mail/config-v1.1.xml");
        let well_known = format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml");
        let (first, second) = tokio::join!(
            xml_at(&client, &subdomain, address, local, &domain),
            xml_at(&client, &well_known, address, local, &domain),
        );
        let mut published: Vec<_> = [first, second].into_iter().flatten().collect();
        // Both provider URLs belong to the same discovery step.
        if published.iter().any(|s| s.protocol == Protocol::Imap) {
            published.retain(|s| s.protocol == Protocol::Imap);
        }
        for mut servers in published {
            servers.help = help;
            if let Some(account) = probes.verify(servers, &progress).await {
                return Ok(account);
            }
        }
    }

    progress(Progress::Looking);
    for servers in mx(&domain, address).await {
        if let Some(account) = probes.verify(servers, &progress).await {
            return Ok(account);
        }
    }
    if let Some(account) = probes
        .verify(Servers::guesses(&domain, address), &progress)
        .await
    {
        return Ok(account);
    }
    // Outlook can refuse password login before the server asks for a password.
    Err(probes
        .rejected
        .or(help.filter(|h| *h == Help::Microsoft).map(Failure::SignIn))
        .unwrap_or(Failure::Server))
}

/// Check a replacement password with the exact settings already saved.
pub(crate) async fn check_password(mut account: Account, password: String) -> Result<(), Failure> {
    if password.is_empty() || password.contains(['\r', '\n', '\0']) {
        return Err(Failure::Password);
    }
    if account.smtp.host.trim().is_empty() {
        account.smtp = account.guess_smtp();
    }
    let mut servers = Servers {
        protocol: account.protocol,
        incoming: vec![Endpoint {
            host: account.host.clone(),
            port: account.port,
            security: account.security,
            username: account.username.clone(),
        }],
        outgoing: vec![Endpoint {
            host: account.smtp.host.clone(),
            port: account.smtp.port,
            security: account.smtp.security,
            username: if account.smtp.username.is_empty() {
                account.username.clone()
            } else {
                account.smtp.username.clone()
            },
        }],
        help: None,
    };
    servers.help = account
        .address
        .rsplit_once('@')
        .and_then(|(local, domain)| {
            providers::known(&domain.to_ascii_lowercase(), &account.address, local)
        })
        .and_then(|s| s.help)
        .or(match account.host.as_str() {
            "imap.gmail.com" => Some(Help::Google),
            "outlook.office365.com" => Some(Help::Microsoft),
            _ => None,
        });
    let mut probes = Probes::new(&account.address, account.name, password);
    probes
        .verify(servers, &|_| {})
        .await
        .map(|_| ())
        .ok_or_else(|| probes.rejected.unwrap_or(Failure::Server))
}

struct Probes<'a> {
    address: &'a str,
    name: String,
    password: Arc<str>,
    incoming: HashMap<(Protocol, Endpoint), ProbeResult>,
    outgoing: HashMap<(Protocol, Endpoint), ProbeResult>,
    rejected: Option<Failure>,
}

impl<'a> Probes<'a> {
    fn new(address: &'a str, name: String, password: String) -> Self {
        Self {
            address,
            name,
            password: password.into(),
            incoming: HashMap::new(),
            outgoing: HashMap::new(),
            rejected: None,
        }
    }

    fn account(&self, protocol: Protocol, incoming: Endpoint, outgoing: Endpoint) -> Account {
        Account {
            id: None,
            protocol,
            address: self.address.into(),
            name: self.name.trim().into(),
            host: incoming.host,
            port: incoming.port,
            security: incoming.security,
            keep_days: 0,
            sync_to_server: true,
            check_minutes: 5,
            store: String::new(),
            smtp: Smtp {
                host: outgoing.host,
                port: outgoing.port,
                security: outgoing.security,
                username: if outgoing.username == incoming.username {
                    String::new()
                } else {
                    outgoing.username
                },
            },
            username: incoming.username,
            auto_encrypt: None,
        }
    }

    async fn verify(&mut self, servers: Servers, progress: &impl Fn(Progress)) -> Option<Account> {
        let protocol = servers.protocol;
        let password = &self.password;
        let first_in = servers.incoming.first()?;
        let first_out = servers.outgoing.first()?;
        let incoming: Vec<_> = servers
            .incoming
            .iter()
            .take(MAX_ENDPOINTS)
            .map(|e| {
                (
                    e.clone(),
                    self.account(protocol, e.clone(), first_out.clone()),
                )
            })
            .collect();
        let outgoing: Vec<_> = servers
            .outgoing
            .iter()
            .take(MAX_ENDPOINTS)
            .map(|e| {
                (
                    e.clone(),
                    self.account(protocol, first_in.clone(), e.clone()),
                )
            })
            .collect();
        progress(Progress::Checking);
        let (incoming, outgoing) = tokio::join!(
            first_working(
                &mut self.incoming,
                protocol,
                incoming,
                password,
                fetch::test_with_timeout
            ),
            first_working(
                &mut self.outgoing,
                protocol,
                outgoing,
                password,
                send::test_with_timeout
            ),
        );
        match (incoming, outgoing) {
            (Ok(incoming), Ok(outgoing)) => Some(self.account(protocol, incoming, outgoing)),
            (Err(true), _) | (_, Err(true)) => {
                let reason = servers
                    .help
                    .map(Failure::SignIn)
                    .unwrap_or(Failure::Password);
                if self.rejected.is_none() || servers.help.is_some() {
                    self.rejected = Some(reason);
                }
                None
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProbeResult {
    Connected,
    Refused,
    Unavailable,
}

/// Cache attempted endpoints across discovery steps. A failed password check
/// is distinct from a network or server error.
async fn first_working(
    cache: &mut HashMap<(Protocol, Endpoint), ProbeResult>,
    protocol: Protocol,
    candidates: Vec<(Endpoint, Account)>,
    password: &Arc<str>,
    test: fn(&Account, &str, Duration) -> Result<String, String>,
) -> Result<Endpoint, bool> {
    if let Some((endpoint, _)) = candidates
        .iter()
        .find(|(e, _)| cache.get(&(protocol, e.clone())) == Some(&ProbeResult::Connected))
    {
        return Ok(endpoint.clone());
    }
    let mut jobs = JoinSet::new();
    let mut rejected = false;
    for (endpoint, account) in candidates {
        let key = (protocol, endpoint.clone());
        match cache.get(&key) {
            Some(ProbeResult::Refused) => rejected = true,
            Some(_) => {}
            None => {
                // A cancelled or timed-out worker can still be unwinding its
                // blocking socket call. Don't start that endpoint again.
                cache.insert(key.clone(), ProbeResult::Unavailable);
                let password = Arc::clone(password);
                jobs.spawn(async move {
                    let result =
                        tokio::task::spawn_blocking(move || test(&account, &password, PROBE_TIME))
                            .await;
                    let result = match result {
                        Ok(Ok(_)) => ProbeResult::Connected,
                        Ok(Err(e)) if e.contains(PASSWORD_ERROR) => ProbeResult::Refused,
                        _ => ProbeResult::Unavailable,
                    };
                    (key, result)
                });
            }
        }
    }
    let result = timeout(PROBE_TIME, async {
        while let Some(Ok((key, result))) = jobs.join_next().await {
            let endpoint = key.1.clone();
            cache.insert(key, result);
            match result {
                ProbeResult::Connected => return Some(endpoint),
                ProbeResult::Refused => rejected = true,
                ProbeResult::Unavailable => {}
            }
        }
        None
    })
    .await;
    result.ok().flatten().ok_or(rejected)
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls::client_config().ok()?.as_ref().clone())
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(LOOKUP_TIME)
        .build()
        .ok()
}

async fn xml_at(
    client: &reqwest::Client,
    url: &str,
    address: &str,
    local: &str,
    domain: &str,
) -> Option<Servers> {
    let mut response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut xml = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if xml.len() + chunk.len() > MAX_XML {
            return None;
        }
        xml.extend_from_slice(&chunk);
    }
    parse_xml(std::str::from_utf8(&xml).ok()?, address, local, domain)
}

fn parse_xml(xml: &str, address: &str, local: &str, domain: &str) -> Option<Servers> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    let provider = root
        .has_tag_name("clientConfig")
        .then_some(root)?
        .children()
        .find(|n| n.has_tag_name("emailProvider"))?;
    let endpoints = |element: &'static str, kind: &'static str| {
        provider
            .children()
            .filter(move |n| n.has_tag_name(element) && n.attribute("type") == Some(kind))
    };
    let parse = |node: roxmltree::Node<'_, '_>| {
        let text = |tag: &str| {
            node.children()
                .find(|n| n.has_tag_name(tag))?
                .text()
                .map(str::trim)
        };
        let auth: Vec<_> = node
            .children()
            .filter(|n| n.has_tag_name("authentication"))
            .filter_map(|n| n.text())
            .map(str::trim)
            .collect();
        if !auth.is_empty()
            && !auth
                .iter()
                .any(|a| matches!(*a, "password-cleartext" | "plain"))
        {
            return None;
        }
        let expand = |value: &str| {
            value
                .replace("%EMAILDOMAIN%", domain)
                .replace("%EMAILLOCALPART%", local)
                .replace("%EMAILADDRESS%", address)
        };
        let host = expand(text("hostname")?).to_ascii_lowercase();
        let port = text("port")?.parse().ok().filter(|p| *p != 0)?;
        let security = match text("socketType")? {
            "SSL" | "TLS" => Security::Tls,
            "STARTTLS" => Security::Starttls,
            _ => return None,
        };
        let username = expand(text("username").unwrap_or("%EMAILADDRESS%"));
        if !dns_name(&host) || username.is_empty() || username.contains(['\r', '\n', '\0']) {
            return None;
        }
        Some(Endpoint {
            host,
            port,
            security,
            username,
        })
    };
    let (protocol, kind) = if endpoints("incomingServer", "imap").next().is_some() {
        (Protocol::Imap, "imap")
    } else {
        (Protocol::Pop3, "pop3")
    };
    let incoming: Vec<_> = endpoints("incomingServer", kind)
        .filter_map(parse)
        .take(MAX_ENDPOINTS)
        .collect();
    let outgoing: Vec<_> = endpoints("outgoingServer", "smtp")
        .filter_map(parse)
        .take(MAX_ENDPOINTS)
        .collect();
    (!incoming.is_empty() && !outgoing.is_empty()).then_some(Servers {
        protocol,
        incoming,
        outgoing,
        help: None,
    })
}

fn dns_name(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host.parse::<IpAddr>().is_err()
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

async fn mx(domain: &str, address: &str) -> Vec<Servers> {
    let builder = TokioResolver::builder_tokio().unwrap_or_else(|_| {
        TokioResolver::builder_with_config(
            ResolverConfig::udp_and_tcp(&CLOUDFLARE),
            Default::default(),
        )
    });
    let Ok(resolver) = builder.build() else {
        return Vec::new();
    };
    let Ok(Ok(response)) = timeout(LOOKUP_TIME, resolver.mx_lookup(format!("{domain}."))).await
    else {
        return Vec::new();
    };
    let mut records: Vec<_> = response
        .answers()
        .iter()
        .filter_map(|r| match &r.data {
            RData::MX(mx) => Some(mx),
            _ => None,
        })
        .collect();
    records.sort_by_key(|r| r.preference);
    let mut hosts = Vec::new();
    for record in records {
        let exchange = record.exchange.to_ascii().to_ascii_lowercase();
        if let Some(servers) = providers::hosted(exchange.trim_end_matches('.'), address)
            && !hosts
                .iter()
                .any(|s: &Servers| s.incoming == servers.incoming)
        {
            hosts.push(servers);
        }
    }
    hosts
}
