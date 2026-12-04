use std::{cell::RefCell, fs};

use super::*;

const ONET: &str = include_str!("fixtures/ispdb-onet.xml");
const PROVIDER: &str = include_str!("fixtures/provider.xml");

#[test]
fn ispdb_prefers_imap_and_keeps_encrypted_sending_options() {
    let found = parse_xml(ONET, "ola@op.pl", "ola", "op.pl").unwrap();
    assert_eq!(found.protocol, Protocol::Imap);
    assert_eq!(
        found.incoming,
        [Endpoint::new("imap.poczta.onet.pl", 993, "ola@op.pl")]
    );
    assert_eq!(
        found.outgoing,
        [
            Endpoint::new("smtp.poczta.onet.pl", 465, "ola@op.pl"),
            Endpoint::new("smtp.poczta.onet.pl", 587, "ola@op.pl"),
        ]
    );
}

#[test]
fn provider_xml_supports_pop_only_and_distinct_usernames() {
    let found = parse_xml(PROVIDER, "ola@example.test", "ola", "example.test").unwrap();
    assert_eq!(found.protocol, Protocol::Pop3);
    assert_eq!(
        found.incoming,
        [Endpoint::new("mail.example.test", 995, "ola")]
    );
    assert_eq!(
        found.outgoing,
        [Endpoint::new("smtp.example.test", 587, "ola@example.test")]
    );
}

#[test]
fn rejects_broken_or_unsupported_xml() {
    let parse = |xml: &str| parse_xml(xml, "ola@op.pl", "ola", "op.pl");
    assert!(parse("<not-mail/>").is_none());
    assert!(parse(&ONET.replace("password-cleartext", "OAuth2")).is_none());
    assert!(parse(&ONET.replace("imap.poczta.onet.pl", "127.0.0.1")).is_none());
    assert!(parse(&ONET.replace("smtp.poczta.onet.pl", "smtp.onet.pl/path")).is_none());
    assert!(parse(&ONET.replace("993", "0")).is_none());
}

#[test]
fn mx_only_selects_fixed_hosts_of_recognized_services() {
    let hosted = |name| providers::hosted(name, "ola@example.test").unwrap();
    assert_eq!(hosted("alt1.aspmx.l.google.com").help, Some(Help::Google));
    assert_eq!(
        hosted("example-test.mail.protection.outlook.com").help,
        Some(Help::Microsoft)
    );
    assert_eq!(
        hosted("mx2.messagingengine.com").incoming[0].host,
        "imap.fastmail.com"
    );
    assert_eq!(hosted("mx2.zoho.eu").incoming[0].host, "imappro.zoho.eu");
    assert!(providers::hosted("aspmx.l.google.com.example.test", "ola@example.test").is_none());
}

#[tokio::test]
async fn proton_names_skip_discovery() {
    let result = discover("someone@pm.me", String::new(), "fixture".into(), |_| {
        panic!("looked up Proton")
    })
    .await;
    assert!(matches!(result, Err(Failure::Proton)));
}

#[tokio::test]
#[ignore = "requires local GreenMail over TLS and scratch directories, see README"]
async fn easy_setup_round_trip() {
    const ADDRESS: &str = "glassmail@example.test";
    const PASSWORD: &str = "glassmail-fixture";
    for key in ["GLASSMAIL_CONFIG_DIR", "GLASSMAIL_DATA_DIR"] {
        let path = std::env::var_os(key).expect("set up scratch directories first");
        assert!(std::path::Path::new(&path).starts_with(std::env::temp_dir()));
    }
    let test_port = |name| {
        std::env::var(name)
            .expect("set the port of the local test server")
            .parse()
            .unwrap()
    };
    let source = || Source::Local {
        imaps: test_port("GLASSMAIL_TEST_IMAPS_PORT"),
        smtps: test_port("GLASSMAIL_TEST_SMTPS_PORT"),
    };
    let rejected = discover_from(ADDRESS, "Test".into(), "wrong".into(), |_| {}, source()).await;
    assert!(matches!(rejected, Err(Failure::Password)));

    let states = RefCell::new(Vec::new());
    let account = discover_from(
        ADDRESS,
        "Test".into(),
        PASSWORD.into(),
        |s| states.borrow_mut().push(s),
        source(),
    )
    .await
    .unwrap();
    assert!(matches!(
        &states.into_inner()[..],
        [Progress::Looking, Progress::Checking]
    ));
    assert_eq!(account.address, ADDRESS);
    assert_eq!(account.name, "Test");
    assert_eq!(account.protocol, Protocol::Imap);
    assert_eq!(account.host, "127.0.0.1");
    assert_eq!(account.smtp.host, "127.0.0.1");
    assert_eq!(account.check_minutes, 5);
    assert!(account.sync_to_server);

    let config_file = crate::config::config_dir().join("config.toml");
    assert!(!config_file.exists());
    let mut stored = None;
    crate::persist_setup(
        crate::SetupRequest {
            account: Some(account),
            password: Some(PASSWORD.into()),
            evolution: None,
            maildir: None,
            import: Vec::new(),
            stop_evolution: false,
            theme: crate::config::Theme::default(),
        },
        |address, password| {
            // Exercise the normal setup persistence without touching the keyring.
            stored = Some((address.to_string(), password.to_string()));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(stored, Some((ADDRESS.into(), PASSWORD.into())));
    let text = fs::read_to_string(config_file).unwrap();
    assert!(!text.contains(PASSWORD));
    let saved: crate::config::Config = toml::from_str(&text).unwrap();
    let saved = saved.account(ADDRESS).unwrap();
    assert!(saved.id.is_some());
    assert!(crate::config::mail_dir(saved).join("cur").is_dir());
    check_password(saved.clone(), PASSWORD.into())
        .await
        .unwrap();
    let mut wrong_sending_user = saved.clone();
    wrong_sending_user.smtp.username = "someone-else@example.test".into();
    assert!(
        check_password(wrong_sending_user, PASSWORD.into())
            .await
            .is_err()
    );
}
