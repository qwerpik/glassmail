use std::{fs, net::TcpStream, time::Duration};

use imap::types::Flag;

use super::*;
use crate::{config::Protocol, maildir};

fn account() -> Account {
    let mut account: Account = toml::from_str(
        r#"
        protocol = "imap"
        address = "glassmail@localhost"
        host = "127.0.0.1"
        port = 3143
        security = "tls"
        username = "glassmail"
    "#,
    )
    .unwrap();
    account.id = Some(uuid::Uuid::new_v4());
    account
}

fn raw(id: &str) -> Vec<u8> {
    format!("From: sender@localhost\r\nTo: glassmail@localhost\r\nMessage-ID: <{id}@localhost>\r\nSubject: fixture\r\n\r\nTest message.\r\n").into_bytes()
}

fn entry(root: &Path, folder: &str, id: &str) -> Entry {
    let expected = format!("id:{id}@localhost");
    maildir::entries(&store::folder(root, folder))
        .into_iter()
        .find(|e| store::key(&fs::read(&e.path).unwrap()) == expected)
        .unwrap_or_else(|| panic!("message {id} missing from local {folder}"))
}

fn flags(
    account: &Account,
    data: &Path,
    root: &Path,
    folder: &str,
    id: &str,
    add: &str,
    remove: &str,
) {
    let mut changes = LocalChanges::new(data.into(), account.clone()).unwrap();
    maildir::change_flags(
        &store::folder(root, folder),
        folder,
        &entry(root, folder, id),
        add,
        remove,
        changes.as_mut(),
    )
    .unwrap();
}

fn move_local(account: &Account, data: &Path, root: &Path, id: &str, from: &str, to: &str) {
    let mut changes = LocalChanges::new(data.into(), account.clone()).unwrap();
    maildir::move_with_changes(
        root,
        from,
        &[entry(root, from, id).key],
        to,
        changes.as_mut(),
    )
    .unwrap();
}

fn connect() -> imap::Session<TcpStream> {
    let port: u16 = std::env::var("GLASSMAIL_TEST_IMAP_PORT")
        .expect("start the test GreenMail server first")
        .parse()
        .unwrap();
    let socket =
        TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(5)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut client = imap::Client::new(socket);
    let greeting = client.read_greeting().unwrap();
    assert!(
        greeting
            .windows(b"GreenMail".len())
            .any(|bytes| bytes == b"GreenMail")
    );
    client
        .login("glassmail", "glassmail")
        .unwrap_or_else(|(e, _)| panic!("{e}"))
}

fn append(server: &mut imap::Session<TcpStream>, folder: &str, id: &str) {
    server.append(folder, &raw(id)).finish().unwrap();
}

fn remote_uid(server: &mut imap::Session<TcpStream>, folder: &str, id: &str) -> Option<u32> {
    server.examine(folder).unwrap();
    let matches = remote::matching(server, &format!("id:{id}@localhost")).unwrap();
    assert!(matches.len() <= 1, "duplicate {id} in {folder}");
    matches.first().copied()
}

fn remote_flags(server: &mut imap::Session<TcpStream>, folder: &str, id: &str) -> String {
    let uid = remote_uid(server, folder, id).unwrap();
    let fetch = server.uid_fetch(uid.to_string(), "(FLAGS)").unwrap();
    imap_fetch::maildir_flags(fetch.iter().next().unwrap().flags())
}

#[test]
fn pop_and_copy_only_actions_never_touch_the_queue() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path();
    let root = data.join("mail");
    let imap = account();
    assert!(imap.syncs_imap(), "old IMAP config defaults to two-way");
    for account in [
        Account {
            protocol: Protocol::Pop3,
            ..imap.clone()
        },
        Account {
            sync_to_server: false,
            ..imap
        },
    ] {
        store::deliver(&root, &raw("local"), None).unwrap();
        flags(&account, data, &root, "Inbox", "local", "FRS", "");
        assert_eq!(entry(&root, "Inbox", "local").flags, "FRS");
        move_local(&account, data, &root, "local", "Inbox", "Trash");
        let mut changes = LocalChanges::new(data.into(), account.clone()).unwrap();
        assert_eq!(
            maildir::empty_with_changes(&root, "Trash", changes.as_mut()).unwrap(),
            1
        );
        let draft =
            store::deliver(&store::folder(&root, "Drafts"), &raw("draft"), Some("DS")).unwrap();
        maildir::remove_sent_draft_with_changes(&root, &draft, changes.as_mut()).unwrap();
        assert!(!data.join("imap-sync").exists());
    }
}

#[test]
fn queue_survives_reopen_and_uses_account_id() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path();
    let root = data.join("mail");
    let account = account();
    store::deliver(&root, &raw("first"), None).unwrap();
    flags(&account, data, &root, "Inbox", "first", "S", "");
    move_local(&account, data, &root, "first", "Inbox", "Archive");
    let renamed = Account {
        address: "new-address@localhost".into(),
        ..account.clone()
    };
    let queue: Queue = journal::read(data, &renamed, "queue.json").unwrap();
    assert_eq!(queue.len(), 2);
    assert!(matches!(queue[0].action, Action::Flags { .. }));
    let Action::Move { to } = &queue[1].action else {
        panic!("move missing")
    };
    assert_eq!(to.key, entry(&root, "Archive", "first").key);
    let other_server = Account {
        username: "other".into(),
        ..account
    };
    assert!(
        journal::read::<Queue>(data, &other_server, "queue.json")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn interrupted_empty_only_replays_locally_deleted_messages() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path();
    let account = account();
    let trash = store::folder(&data.join(&account.store), "Trash");
    let deleted = store::deliver(&trash, &raw("deleted"), None).unwrap();
    let preserved = store::deliver(&trash, &raw("preserved"), None).unwrap();
    let queue: Queue = [(&deleted, "deleted"), (&preserved, "preserved")]
        .into_iter()
        .map(|(key, id)| Operation {
            from: Location {
                folder: "Trash".into(),
                key: key.clone(),
            },
            identity: format!("id:{id}@localhost"),
            action: Action::Delete,
            copy: None,
            local_pending: true,
        })
        .collect();
    journal::write(data, &account, "queue.json", &queue).unwrap();
    fs::remove_file(trash.join("new").join(&deleted)).unwrap();
    let recovered = {
        let _guard = journal::lock().unwrap();
        journal::load_queue(data, &account).unwrap()
    };
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].from.key, deleted);
    assert!(!recovered[0].local_pending);
    assert!(trash.join("new").join(preserved).exists());
}

/// Requires a fresh local GreenMail instance. See README for the exact command.
#[test]
#[ignore = "requires a local GreenMail server"]
fn imap_round_trip() {
    let scratch = tempfile::tempdir().unwrap();
    let data = scratch.path();
    let root = data.join("mail");
    store::ensure(&root).unwrap();
    let account = account();
    let mut server = connect();
    let mut checker = connect();
    for folder in ["Archive", "Trash", "Spam", "Drafts", "Resettable"] {
        server.create(folder).unwrap();
    }
    for id in ["one", "two", "three", "four", "five"] {
        append(&mut server, "INBOX", id);
    }
    append(&mut server, "Drafts", "draft");
    append(&mut server, "Spam", "spam");
    append(&mut server, "Resettable", "renumber");

    // Exercise first-sync migration, including an action queued before there
    // are any UID mappings.
    let old = store::deliver(&root, &imap_fetch::unix_newlines(&raw("one")), None).unwrap();
    flags(&account, data, &root, "Inbox", "one", "S", "");
    let report = check(&mut checker, &account, data, &root, &|| true).unwrap();
    assert!(report.new.is_empty());
    assert_eq!(maildir::entries(&root).len(), 5);
    assert_eq!(entry(&root, "Inbox", "one").key, old);
    assert_eq!(remote_flags(&mut server, "INBOX", "one"), "S");

    // Offline UI actions take effect now, in order, and persist across connections.
    checker.logout().unwrap();
    flags(&account, data, &root, "Inbox", "one", "FR", "");
    move_local(&account, data, &root, "one", "Inbox", "Archive");
    flags(&account, data, &root, "Archive", "one", "", "S");
    move_local(&account, data, &root, "two", "Inbox", "Trash");
    move_local(&account, data, &root, "three", "Inbox", "Projekt Łódź");
    {
        let mut changes = LocalChanges::new(data.into(), account.clone()).unwrap();
        let draft = entry(&root, "Drafts", "draft");
        maildir::remove_sent_draft_with_changes(&root, &draft.key, changes.as_mut()).unwrap();
    }
    assert_eq!(entry(&root, "Archive", "one").flags, "FR");
    assert_eq!(entry(&root, "Trash", "two").flags, "");
    assert_eq!(remote_flags(&mut server, "INBOX", "one"), "S");
    assert!(check(&mut checker, &account, data, &root, &|| true).is_err());
    assert_eq!(
        journal::read::<Queue>(data, &account, "queue.json")
            .unwrap()
            .len(),
        6
    );

    let mut checker = connect();
    check(&mut checker, &account, data, &root, &|| true).unwrap();
    assert_eq!(remote_flags(&mut server, "Archive", "one"), "FR");
    assert!(remote_uid(&mut server, "INBOX", "one").is_none());
    assert!(remote_uid(&mut server, "Trash", "two").is_some());
    assert!(remote_uid(&mut server, &remote::encode_name("Projekt Łódź"), "three").is_some());
    assert!(remote_uid(&mut server, "Drafts", "draft").is_none());

    // Switch off MOVE and UIDPLUS for the legacy path on the same local server.
    let mut legacy = Extensions::read(&mut checker).unwrap();
    legacy.moves = false;
    legacy.uidplus = false;
    move_local(&account, data, &root, "one", "Archive", "Inbox");
    {
        let mut changes = LocalChanges::new(data.into(), account.clone()).unwrap();
        assert_eq!(
            maildir::empty_with_changes(&root, "Trash", changes.as_mut()).unwrap(),
            1
        );
        assert_eq!(
            maildir::empty_with_changes(&root, "Junk", changes.as_mut()).unwrap(),
            1
        );
    }
    check_with_extensions(&mut checker, &account, data, &root, &|| true, legacy).unwrap();
    assert_eq!(remote_flags(&mut server, "INBOX", "one"), "FR");
    assert!(remote_uid(&mut server, "Archive", "one").is_none());
    assert!(remote_uid(&mut server, "Trash", "two").is_none());
    assert!(remote_uid(&mut server, "Spam", "spam").is_none());

    // Reconnect after a COPY succeeded but its acknowledgement was lost.
    // The known destination UID range prevents a second copy.
    let uid = remote_uid(&mut server, "INBOX", "five").unwrap();
    let archive = server.examine("Archive").unwrap();
    move_local(&account, data, &root, "five", "Inbox", "Archive");
    let mut queue: Queue = journal::read(data, &account, "queue.json").unwrap();
    queue[0].copy = Some(CopyProgress {
        server: "Archive".into(),
        validity: archive.uid_validity.unwrap(),
        previous_uid: archive.uid_next.unwrap() - 1,
        copied: false,
        uid: None,
    });
    journal::write(data, &account, "queue.json", &queue).unwrap();
    server.select("INBOX").unwrap();
    server.uid_copy(uid.to_string(), "Archive").unwrap();
    legacy.uidplus = true;
    check_with_extensions(&mut checker, &account, data, &root, &|| true, legacy).unwrap();
    assert!(remote_uid(&mut server, "INBOX", "five").is_none());
    assert!(remote_uid(&mut server, "Archive", "five").is_some());

    // Server-side move and flag changes are reflected in the same local file.
    let uid = remote_uid(&mut server, "INBOX", "four").unwrap();
    server.select("INBOX").unwrap();
    server
        .uid_store(uid.to_string(), "+FLAGS.SILENT (\\Seen \\Flagged)")
        .unwrap();
    check(&mut checker, &account, data, &root, &|| true).unwrap();
    let key = entry(&root, "Inbox", "four").key;
    assert_eq!(entry(&root, "Inbox", "four").flags, "FS");
    server.uid_mv(uid.to_string(), "Archive").unwrap();
    check(&mut checker, &account, data, &root, &|| true).unwrap();
    assert_eq!(entry(&root, "Archive", "four").key, key);

    // A vanished message drops its queued change and the local bytes go to Trash.
    flags(&account, data, &root, "Archive", "four", "R", "");
    let uid = remote_uid(&mut server, "Archive", "four").unwrap();
    server.select("Archive").unwrap();
    remote::remove(&mut server, uid, true).unwrap();
    check(&mut checker, &account, data, &root, &|| true).unwrap();
    assert_eq!(entry(&root, "Trash", "four").key, key);
    assert_eq!(
        fs::read(entry(&root, "Trash", "four").path).unwrap(),
        imap_fetch::unix_newlines(&raw("four"))
    );
    assert!(
        journal::read::<Queue>(data, &account, "queue.json")
            .unwrap()
            .is_empty()
    );

    // Change UIDVALIDITY by recreating the mailbox. The old UID is now a
    // different message and must not receive the queued flag.
    let old_uid = remote_uid(&mut server, "Resettable", "renumber").unwrap();
    let prior = server.examine("Resettable").unwrap().uid_validity;
    flags(&account, data, &root, "Resettable", "renumber", "F", "");
    std::thread::sleep(Duration::from_secs(1));
    server.delete("Resettable").unwrap();
    server.create("Resettable").unwrap();
    assert_ne!(server.examine("Resettable").unwrap().uid_validity, prior);
    append(&mut server, "Resettable", "decoy");
    server
        .append("Resettable", &raw("renumber"))
        .flag(Flag::Seen)
        .finish()
        .unwrap();
    assert_eq!(
        remote_uid(&mut server, "Resettable", "decoy"),
        Some(old_uid)
    );
    check(&mut checker, &account, data, &root, &|| true).unwrap();
    assert_eq!(remote_flags(&mut server, "Resettable", "decoy"), "");
    assert_eq!(remote_flags(&mut server, "Resettable", "renumber"), "FS");
    assert_eq!(entry(&root, "Resettable", "renumber").flags, "FS");
}

struct Script {
    input: io::Cursor<Vec<u8>>,
    output: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
}

impl Read for Script {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Script {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.lock().unwrap().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn scripted(
    replies: &str,
) -> (
    imap::Session<Script>,
    std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
) {
    let output = std::sync::Arc::default();
    let script = Script {
        input: io::Cursor::new(format!("* OK ready\r\na1 OK logged in\r\n{replies}").into_bytes()),
        output: std::sync::Arc::clone(&output),
    };
    let mut client = imap::Client::new(script);
    client.read_greeting().unwrap();
    (
        client
            .login("glassmail", "glassmail")
            .unwrap_or_else(|(e, _)| panic!("{e}")),
        output,
    )
}

#[test]
fn special_use_and_condstore_follow_advertised_capabilities() {
    let replies = concat!(
        "* CAPABILITY IMAP4rev1 UIDPLUS MOVE CONDSTORE SPECIAL-USE X-GM-EXT-1\r\na2 OK capabilities\r\n",
        "* LIST (\\All) \"/\" \"[Gmail]/Everything\"\r\n",
        "* LIST (\\Trash) \"/\" \"[Gmail]/Kosz\"\r\n",
        "* LIST (\\Junk) \"/\" \"[Gmail]/Niechciane\"\r\n",
        "* LIST (\\Sent) \"/\" \"[Gmail]/Wyslane\"\r\n",
        "* LIST (\\Drafts) \"/\" \"[Gmail]/Szkice\"\r\n",
        "* LIST (\\Flagged) \"/\" \"[Gmail]/Starred\"\r\n",
        "* LIST (\\Noselect) \"/\" \"[Gmail]\"\r\na3 OK list\r\n",
        "* 1 EXISTS\r\n* OK [UIDVALIDITY 25] valid\r\n* OK [HIGHESTMODSEQ 7] updates\r\na4 OK examine\r\n",
        "* SEARCH 81\r\na5 OK search\r\n",
        "* 1 FETCH (UID 81 FLAGS (\\Seen) MODSEQ (7))\r\na6 OK fetch\r\n",
    );
    let (mut session, commands) = scripted(replies);
    let ext = Extensions::read(&mut session).unwrap();
    assert!(ext.moves && ext.uidplus && ext.condstore && ext.gmail);
    let folders = ext.folders(&mut session, &HashMap::new()).unwrap();
    assert!(
        folders
            .iter()
            .any(|f| f.server == "[Gmail]/Everything" && f.local == "Archive" && f.all_mail)
    );
    assert!(
        folders
            .iter()
            .any(|f| f.server == "[Gmail]/Kosz" && f.local == "Trash")
    );
    assert!(
        folders
            .iter()
            .any(|f| f.server == "[Gmail]/Niechciane" && f.local == "Junk")
    );
    assert!(
        folders
            .iter()
            .any(|f| f.server == "[Gmail]/Wyslane" && f.local == "Sent")
    );
    assert!(
        folders
            .iter()
            .any(|f| f.server == "[Gmail]/Szkice" && f.local == "Drafts")
    );
    assert_eq!(folders.len(), 6);

    let before = Snapshot {
        validity: 25,
        modseq: Some(5),
        messages: [
            (
                81,
                remote::Message {
                    identity: "id:one@localhost".into(),
                    flags: String::new(),
                },
            ),
            (
                82,
                remote::Message {
                    identity: "id:gone@localhost".into(),
                    flags: String::new(),
                },
            ),
        ]
        .into(),
        ..Snapshot::default()
    };
    let after = remote::snapshot(&mut session, "INBOX", Some(&before), ext).unwrap();
    assert_eq!(after.modseq, Some(7));
    assert_eq!(after.messages[&81].flags, "S");
    assert!(!after.messages.contains_key(&82));
    let wire = String::from_utf8(commands.lock().unwrap().clone()).unwrap();
    assert!(wire.contains("a3 LIST \"\" \"*\" RETURN (SPECIAL-USE)\r\n"));
    assert!(wire.contains("a4 EXAMINE \"INBOX\" (CONDSTORE)\r\n"));
    assert!(wire.contains("a6 UID FETCH 1:* (FLAGS) (CHANGEDSINCE 5)\r\n"));
}

#[test]
fn gmail_archive_removes_the_inbox_label() {
    let header = "Message-ID: <one@localhost>\r\n\r\n";
    let replies = format!(
        concat!(
            "* OK [UIDVALIDITY 50] valid\r\na2 OK [READ-WRITE] select\r\n",
            "* 1 FETCH (UID 6 FLAGS ())\r\na3 OK fetch\r\n",
            "* OK [UIDVALIDITY 60] valid\r\n* OK [UIDNEXT 10] next\r\na4 OK examine\r\n",
            "* SEARCH 9\r\na5 OK search\r\n",
            "* 1 FETCH (UID 9 FLAGS () BODY[HEADER.FIELDS (MESSAGE-ID)] {{{len}}}\r\n{header})\r\na6 OK header\r\n",
            "* OK [UIDVALIDITY 50] valid\r\na7 OK [READ-WRITE] select\r\n",
            "a8 OK store\r\n",
        ),
        len = header.len(),
        header = header
    );
    let (mut session, commands) = scripted(&replies);
    let scratch = tempfile::tempdir().unwrap();
    let account = account();
    let inbox = Location {
        folder: "Inbox".into(),
        key: "key".into(),
    };
    let archive = Location {
        folder: "Archive".into(),
        key: "key".into(),
    };
    let identity = "id:one@localhost".to_owned();
    let mut sync = Sync {
        account: &account,
        data: scratch.path(),
        root: scratch.path(),
        ext: Extensions {
            gmail: true,
            moves: true,
            uidplus: true,
            ..Extensions::default()
        },
        folders: vec![
            Folder {
                server: "INBOX".into(),
                local: "Inbox".into(),
                all_mail: false,
            },
            Folder {
                server: "[Gmail]/All Mail".into(),
                local: "Archive".into(),
                all_mail: true,
            },
        ],
        state: State {
            links: vec![Link {
                local: inbox.clone(),
                remote: RemoteKey {
                    folder: "INBOX".into(),
                    validity: 50,
                    uid: 6,
                },
                identity: identity.clone(),
                detached: false,
            }],
            ..State::default()
        },
        enabled: &|| true,
    };
    let result = sync
        .apply(
            &mut session,
            &Operation {
                from: inbox,
                identity,
                action: Action::Move { to: archive },
                copy: None,
                local_pending: false,
            },
        )
        .unwrap();
    assert!(matches!(
        result,
        Applied::Moved(RemoteKey {
            validity: 60,
            uid: 9,
            ..
        })
    ));
    let wire = String::from_utf8(commands.lock().unwrap().clone()).unwrap();
    assert!(wire.ends_with("a8 UID STORE 6 -X-GM-LABELS (\\Inbox)\r\n"));
    assert!(!wire.contains("EXPUNGE"));
    assert!(!wire.contains("UID COPY"));
}
