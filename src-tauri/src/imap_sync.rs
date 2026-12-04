//! Two-way IMAP synchronization. Replay the local journal before reconciling
//! the server inventory, so an offline change wins over older remote state.

mod journal;
mod remote;

use std::{
    collections::{HashMap, HashSet},
    io::{self, Read, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{
    config::Account,
    fetch::{Report, describe},
    imap_fetch::{self, FIRST_SYNC, fail},
    maildir::{self, Entry},
    store,
};

pub(crate) use journal::{Action, LocalChanges};
use journal::{CopyProgress, Operation, Queue};
use remote::{Extensions, Folder, Snapshot};

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub(crate) struct Location {
    pub folder: String,
    pub key: String,
}

#[derive(Clone, Eq, Hash, PartialEq, Serialize, Deserialize)]
struct RemoteKey {
    folder: String,
    validity: u32,
    uid: u32,
}

#[derive(Clone, Serialize, Deserialize)]
struct Link {
    local: Location,
    remote: RemoteKey,
    identity: String,
    /// The local file was kept after its server copy disappeared.
    #[serde(default)]
    detached: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    folders: HashMap<String, Snapshot>,
    links: Vec<Link>,
}

struct Sync<'a> {
    account: &'a Account,
    data: &'a Path,
    root: &'a Path,
    ext: Extensions,
    folders: Vec<Folder>,
    state: State,
    enabled: &'a dyn Fn() -> bool,
}

pub(super) fn check(
    session: &mut imap::Session<impl Read + Write>,
    account: &Account,
    data: &Path,
    root: &Path,
    enabled: &dyn Fn() -> bool,
) -> Result<Report, String> {
    let ext = Extensions::read(session)?;
    check_with_extensions(session, account, data, root, enabled, ext)
}

fn check_with_extensions(
    session: &mut imap::Session<impl Read + Write>,
    account: &Account,
    data: &Path,
    root: &Path,
    enabled: &dyn Fn() -> bool,
    ext: Extensions,
) -> Result<Report, String> {
    let state: State = journal::read(data, account, "map.json").map_err(sync_error)?;
    let folders = ext.folders(session, &state.folders)?;
    let mut sync = Sync {
        account,
        data,
        root,
        ext,
        folders,
        state,
        enabled,
    };

    // On upgrade (or after editing the server), map existing messages before
    // sending queued changes. Pending actions also carry their own identity
    // since a move or delete may already have removed the source file.
    if sync.state.folders.is_empty() && sync.queue_len()? > 0 {
        let inventory = sync.inventory(session)?;
        let _guard = journal::lock().map_err(sync_error)?;
        let local = LocalMail::read(root, &sync.state.links)?;
        sync.state.links = match_local(&inventory, &local, &sync.state.links);
        sync.save_map()?;
    }
    sync.replay(session)?;
    if !enabled() || sync.queue_len()? > 0 {
        return Ok(Report::default());
    }

    let inventory = sync.inventory(session)?;
    let mut report = Report::default();
    let local = LocalMail::read(root, &sync.state.links)?;
    let mut downloads = {
        let _guard = journal::lock().map_err(sync_error)?;
        if !enabled() || !sync.queue()?.is_empty() {
            return Ok(report);
        }
        sync.reconcile(&inventory, &local)?
    };

    // Download outside the local mutation lock and check for a new journal
    // entry before every delivery batch.
    for (folder, snapshot) in &inventory {
        let Some(uids) = downloads.remove(&folder.server) else {
            continue;
        };
        let mailbox = session.examine(&folder.server).map_err(fail)?;
        if mailbox.uid_validity != Some(snapshot.validity) {
            return Err(format!(
                "IMAP: mailbox changed while checking mail: {}",
                folder.server
            ));
        }
        let is_news = sync
            .state
            .folders
            .get(&folder.server)
            .is_some_and(|s| s.validity == snapshot.validity);
        for chunk in uids.chunks(25) {
            let bodies = remote::bodies(session, chunk)?;
            let _guard = journal::lock().map_err(sync_error)?;
            if !enabled() || !sync.queue()?.is_empty() {
                sync.save_map()?;
                return Ok(report);
            }
            for (uid, raw, flags) in bodies {
                let key = store::deliver(
                    &store::folder(root, &folder.local),
                    &raw,
                    (!flags.is_empty()).then_some(flags.as_str()),
                )
                .map_err(sync_error)?;
                sync.state.links.push(Link {
                    local: Location {
                        folder: folder.local.clone(),
                        key,
                    },
                    remote: remote_key(folder, snapshot, uid),
                    identity: store::key(&raw),
                    detached: false,
                });
                if is_news && folder.local == "Inbox" && !flags.contains('S') {
                    report.new.push(describe(&raw));
                }
            }
        }
        sync.save_map()?;
    }

    for (folder, mut snapshot) in inventory {
        snapshot.last_uid = snapshot.last_uid.max(
            snapshot
                .messages
                .last_key_value()
                .map_or(0, |(&uid, _)| uid),
        );
        sync.state.folders.insert(folder.server, snapshot);
    }
    sync.state
        .folders
        .retain(|name, _| sync.folders.iter().any(|f| f.server == *name));
    sync.save_map()?;
    imap_fetch::save_checkpoints(
        data,
        account,
        sync.state
            .folders
            .iter()
            .map(|(name, snapshot)| (name.as_str(), snapshot.validity, snapshot.last_uid)),
    )?;
    Ok(report)
}

type Inventory = Vec<(Folder, Snapshot)>;

impl Sync<'_> {
    fn queue(&self) -> Result<Queue, String> {
        journal::load_queue(self.data, self.account).map_err(sync_error)
    }

    fn queue_len(&self) -> Result<usize, String> {
        let _guard = journal::lock().map_err(sync_error)?;
        Ok(self.queue()?.len())
    }

    fn save_map(&self) -> Result<(), String> {
        journal::write(self.data, self.account, "map.json", &self.state).map_err(sync_error)
    }

    fn inventory(
        &self,
        session: &mut imap::Session<impl Read + Write>,
    ) -> Result<Inventory, String> {
        let checkpoint: imap_fetch::State = crate::fetch::load_state(self.data, self.account);
        let mut inventory = Vec::new();
        for folder in &self.folders {
            let old = self.state.folders.get(&folder.server);
            let mut snapshot = remote::snapshot(session, &folder.server, old, self.ext)?;
            snapshot.local.clone_from(&folder.local);
            if let Some(last) = checkpoint.last_uid(&folder.server, snapshot.validity) {
                snapshot.last_uid = snapshot.last_uid.max(last);
            }
            inventory.push((folder.clone(), snapshot));
        }
        Ok(inventory)
    }

    fn replay(&mut self, session: &mut imap::Session<impl Read + Write>) -> Result<(), String> {
        for _ in 0..self.queue_len()? {
            if !(self.enabled)() {
                break;
            }
            let Some(op) = ({
                let _guard = journal::lock().map_err(sync_error)?;
                self.queue()?.pop_front()
            }) else {
                break;
            };
            let result = self.apply(session, &op)?;
            if matches!(result, Applied::Suspended) {
                break;
            }
            if matches!(result, Applied::Gone) {
                eprintln!(
                    "IMAP: dropping queued change for {} in {}: message is gone or ambiguous",
                    self.account.address, op.from.folder
                );
            }
            self.update_links(&op, result);
            self.save_map()?;
            self.update_queue(|queue| {
                queue.pop_front();
            })?;
        }
        Ok(())
    }

    fn update_queue(&self, update: impl FnOnce(&mut Queue)) -> Result<(), String> {
        let _guard = journal::lock().map_err(sync_error)?;
        let mut queue = self.queue()?;
        update(&mut queue);
        journal::write(self.data, self.account, "queue.json", &queue).map_err(sync_error)
    }

    fn update_links(&mut self, op: &Operation, result: Applied) {
        let prior = self
            .state
            .links
            .iter()
            .find(|link| link.local == op.from && link.identity == op.identity)
            .cloned();
        self.state
            .links
            .retain(|link| link.local != op.from || link.identity != op.identity);
        let link = match (&op.action, result) {
            (Action::Move { to }, Applied::Moved(remote)) => Some(Link {
                local: to.clone(),
                remote,
                identity: op.identity.clone(),
                detached: false,
            }),
            (Action::Move { to }, _) => prior.map(|mut link| {
                link.local = to.clone();
                link
            }),
            (Action::Flags { .. }, Applied::Present(remote)) => Some(Link {
                local: op.from.clone(),
                remote,
                identity: op.identity.clone(),
                detached: false,
            }),
            (Action::Flags { .. }, _) => prior,
            (Action::Delete, _) => None,
        };
        if let Some(link) = link {
            self.state.links.retain(|other| {
                other.local != link.local
                    && (link.detached || other.detached || other.remote != link.remote)
            });
            self.state.links.push(link);
        }
    }

    fn apply(
        &mut self,
        session: &mut imap::Session<impl Read + Write>,
        op: &Operation,
    ) -> Result<Applied, String> {
        let Some(source) = self
            .folders
            .iter()
            .find(|f| f.local == op.from.folder)
            .cloned()
        else {
            return Ok(Applied::Gone);
        };
        let selected = match session.select(&source.server) {
            Ok(mailbox) => mailbox,
            Err(e @ imap::Error::No(_)) => {
                let folders = self.ext.folders(session, &self.state.folders)?;
                if folders.iter().all(|folder| folder.server != source.server) {
                    self.folders = folders;
                    return Ok(Applied::Gone);
                }
                return Err(fail(e));
            }
            Err(e) => return Err(fail(e)),
        };
        let validity = remote::required_validity(selected.uid_validity, &source.server)?;
        let hint = self
            .state
            .links
            .iter()
            .find(|link| {
                link.local == op.from
                    && link.identity == op.identity
                    && link.remote.folder == source.server
                    && link.remote.validity == validity
            })
            .map(|link| link.remote.uid);
        let uid = if let Some(uid) = hint {
            // Within one UIDVALIDITY a UID cannot be reused. If it is gone,
            // another copy with the same Message-ID is a different message.
            let fetched = session
                .uid_fetch(uid.to_string(), "(FLAGS)")
                .map_err(fail)?;
            fetched
                .iter()
                .any(|message| message.uid == Some(uid))
                .then_some(uid)
        } else {
            let matching = remote::matching(session, &op.identity)?;
            (matching.len() == 1).then(|| matching[0])
        };
        if let Action::Move { to } = &op.action {
            return self.move_remote(session, &source, validity, uid, op, to);
        }
        let Some(uid) = uid else {
            return Ok(Applied::Gone);
        };
        if !(self.enabled)() {
            return Ok(Applied::Suspended);
        }
        if selected.is_read_only {
            return Err(format!("IMAP: mailbox is read-only: {}", source.server));
        }
        match &op.action {
            Action::Flags { add, remove } => {
                let remove = remote::flag_names(remove);
                if !remove.is_empty() {
                    session
                        .uid_store(uid.to_string(), format!("-FLAGS.SILENT ({remove})"))
                        .map_err(fail)?;
                }
                let add = remote::flag_names(add);
                if !add.is_empty() {
                    session
                        .uid_store(uid.to_string(), format!("+FLAGS.SILENT ({add})"))
                        .map_err(fail)?;
                }
            }
            Action::Delete => remote::remove(session, uid, self.ext.uidplus)?,
            Action::Move { .. } => unreachable!(),
        }
        Ok(Applied::Present(RemoteKey {
            folder: source.server,
            validity,
            uid,
        }))
    }

    fn move_remote(
        &mut self,
        session: &mut imap::Session<impl Read + Write>,
        source: &Folder,
        validity: u32,
        uid: Option<u32>,
        op: &Operation,
        to: &Location,
    ) -> Result<Applied, String> {
        if !(self.enabled)() {
            return Ok(Applied::Suspended);
        }
        let dest = if let Some(folder) = self.folders.iter().find(|f| f.local == to.folder) {
            folder.clone()
        } else if uid.is_some() {
            let server = remote::encode_name(&to.folder);
            session.create(&server).map_err(fail)?;
            let folder = Folder {
                server,
                local: to.folder.clone(),
                all_mail: false,
            };
            self.folders.push(folder.clone());
            folder
        } else {
            return Ok(Applied::Gone);
        };
        let mailbox = session.examine(&dest.server).map_err(fail)?;
        let dest_validity = remote::required_validity(mailbox.uid_validity, &dest.server)?;
        let matching = remote::matching(session, &op.identity)?;
        let destination = |uid| {
            Applied::Moved(RemoteKey {
                folder: dest.server.clone(),
                validity: dest_validity,
                uid,
            })
        };
        let saved = op
            .copy
            .as_ref()
            .filter(|c| c.server == dest.server && c.validity == dest_validity);
        let mut recovered = None;
        if let Some(saved) = saved {
            if let Some(uid) = saved.uid.filter(|uid| matching.contains(uid)) {
                recovered = Some(uid);
            } else {
                let mut new = matching
                    .iter()
                    .copied()
                    .filter(|uid| *uid > saved.previous_uid);
                recovered = new.next();
                if new.next().is_some() {
                    return Err(format!(
                        "IMAP: several copies of the moved message in {}",
                        dest.server
                    ));
                }
                if recovered.is_none() && saved.copied && self.ext.gmail && matching.len() == 1 {
                    // Gmail COPY can add a label that is already present.
                    recovered = matching.first().copied();
                }
            }
        }
        let Some(uid) = uid else {
            let mapped = self
                .state
                .links
                .iter()
                .find(|link| {
                    link.local == *to
                        && link.identity == op.identity
                        && link.remote.folder == dest.server
                        && link.remote.validity == dest_validity
                        && matching.contains(&link.remote.uid)
                })
                .map(|link| link.remote.uid);
            return Ok(mapped
                .or(recovered)
                .or_else(|| (matching.len() == 1).then(|| matching[0]))
                .map(destination)
                .unwrap_or(Applied::Gone));
        };

        // Pin the destination UID range before COPY. On a lost reply we can
        // find the copy on the next check and finish deleting its source.
        let mut progress = saved.cloned().unwrap_or(CopyProgress {
            server: dest.server.clone(),
            validity: dest_validity,
            previous_uid: mailbox
                .uid_next
                .map(|n| n.saturating_sub(1))
                .unwrap_or_else(|| matching.iter().copied().max().unwrap_or(0)),
            copied: false,
            uid: None,
        });
        let archive = self.ext.gmail && source.local == "Inbox" && dest.all_mail;
        let copy_only =
            self.ext.gmail && source.all_mail && !matches!(dest.local.as_str(), "Trash" | "Junk");
        let native_move = self.ext.moves && !copy_only;
        if !archive && saved.is_none() {
            self.update_queue(|queue| queue[0].copy = Some(progress.clone()))?;
        }
        let current = session.select(&source.server).map_err(fail)?;
        if current.uid_validity != Some(validity) {
            return Err(format!(
                "IMAP: mailbox changed while moving a message: {}",
                source.server
            ));
        }
        if current.is_read_only && !copy_only {
            return Err(format!("IMAP: mailbox is read-only: {}", source.server));
        }
        if !(self.enabled)() {
            return Ok(Applied::Suspended);
        }
        if archive {
            session
                .run_command_and_check_ok(format!("UID STORE {uid} -X-GM-LABELS (\\Inbox)"))
                .map_err(fail)?;
            return Ok(matching
                .first()
                .copied()
                .map(destination)
                .unwrap_or(Applied::UnmappedMove));
        }
        let mut copy_uid = None;
        if recovered.is_none() {
            let command = if native_move { "MOVE" } else { "COPY" };
            let (raw, _) = session
                .run(format!(
                    "UID {command} {uid} {}",
                    remote::quote(&dest.server)?
                ))
                .map_err(fail)?;
            copy_uid = remote::copy_uid(&raw, uid);
            if !native_move {
                progress.copied = true;
                progress.uid = copy_uid
                    .filter(|(validity, _)| *validity == dest_validity)
                    .map(|(_, uid)| uid);
                self.update_queue(|queue| queue[0].copy = Some(progress))?;
            }
        }
        if (!native_move || recovered.is_some()) && !copy_only {
            if !(self.enabled)() {
                return Ok(Applied::Suspended);
            }
            remote::remove(session, uid, self.ext.uidplus)?;
        }
        if let Some((validity, uid)) = copy_uid {
            return Ok(Applied::Moved(RemoteKey {
                folder: dest.server,
                validity,
                uid,
            }));
        }
        let mailbox = session.examine(&dest.server).map_err(fail)?;
        let validity = remote::required_validity(mailbox.uid_validity, &dest.server)?;
        let found = remote::matching(session, &op.identity)?;
        let uid = (validity == dest_validity)
            .then_some(recovered)
            .flatten()
            .or_else(|| (found.len() == 1).then(|| found[0]))
            .or_else(|| {
                (validity == dest_validity)
                    .then(|| found.into_iter().find(|uid| !matching.contains(uid)))
                    .flatten()
            });
        Ok(uid
            .map(|uid| {
                Applied::Moved(RemoteKey {
                    folder: dest.server,
                    validity,
                    uid,
                })
            })
            .unwrap_or(Applied::UnmappedMove))
    }

    fn reconcile(
        &mut self,
        inventory: &Inventory,
        local: &LocalMail,
    ) -> Result<HashMap<String, Vec<u32>>, String> {
        let visible = visible_messages(inventory, &self.state.links);
        let mut links = match_local(inventory, local, &self.state.links);
        let mut claimed: HashSet<_> = links.iter().map(|link| link.local.clone()).collect();
        let mut linked: HashSet<_> = links.iter().map(|link| link.remote.clone()).collect();
        let mut missing: HashMap<&str, Vec<&Link>> = HashMap::new();
        for old in &self.state.links {
            if !claimed.contains(&old.local) && local.entries.contains_key(&old.local) {
                missing.entry(&old.identity).or_default().push(old);
            }
        }

        for (folder, remote, message) in &visible {
            if linked.contains(remote) {
                continue;
            }
            if let Some(old) = missing
                .get_mut(message.identity.as_str())
                .and_then(Vec::pop)
            {
                let ids = [old.local.key.clone()];
                let new_key =
                    maildir::move_between(self.root, &old.local.folder, &ids, &folder.local)?
                        .remove(0);
                let local = Location {
                    folder: folder.local.clone(),
                    key: new_key,
                };
                claimed.insert(local.clone());
                linked.insert(remote.clone());
                links.push(Link {
                    local,
                    remote: remote.clone(),
                    identity: message.identity.clone(),
                    detached: false,
                });
            }
        }
        for old in missing.into_values().flatten() {
            let mut retained = old.clone();
            if !old.detached && old.local.folder != "Trash" {
                let key = maildir::move_between(
                    self.root,
                    &old.local.folder,
                    std::slice::from_ref(&old.local.key),
                    "Trash",
                )?
                .remove(0);
                retained.local = Location {
                    folder: "Trash".into(),
                    key,
                };
            }
            // A move into a mailbox we already checked can look like an
            // expunge for one pass. Keep the identity so we can recover it.
            retained.detached = true;
            links.push(retained);
        }

        let locations: HashMap<_, _> = links
            .iter()
            .filter(|link| !link.detached)
            .map(|link| (&link.remote, &link.local))
            .collect();
        let snapshots: HashMap<_, _> = inventory
            .iter()
            .map(|(folder, snap)| (&folder.server, snap))
            .collect();
        let mut downloads: HashMap<String, Vec<u32>> = HashMap::new();
        // Re-read directory entries after moves to use the current file paths.
        let updated = LocalMail::entries(self.root);
        for (folder, remote, message) in visible {
            if let Some(loc) = locations.get(&remote) {
                if let Some(entry) = updated.get(*loc) {
                    let add: String = "FRS"
                        .chars()
                        .filter(|c| message.flags.contains(*c) && !entry.flags.contains(*c))
                        .collect();
                    let remove: String = "FRS"
                        .chars()
                        .filter(|c| !message.flags.contains(*c) && entry.flags.contains(*c))
                        .collect();
                    if !add.is_empty() || !remove.is_empty() {
                        maildir::change_flags(
                            &store::folder(self.root, &folder.local),
                            &folder.local,
                            entry,
                            &add,
                            &remove,
                            None,
                        )?;
                    }
                }
            } else if remote.uid > snapshots[&folder.server].last_uid {
                downloads
                    .entry(folder.server.clone())
                    .or_default()
                    .push(remote.uid);
            }
        }
        for (name, uids) in &mut downloads {
            if snapshots[name].last_uid == 0
                && !self
                    .state
                    .folders
                    .get(name)
                    .is_some_and(|s| s.validity == snapshots[name].validity)
                && uids.len() > FIRST_SYNC
            {
                uids.drain(..uids.len() - FIRST_SYNC);
            }
        }
        self.state.links = links;
        self.save_map()?;
        Ok(downloads)
    }
}

enum Applied {
    Present(RemoteKey),
    Moved(RemoteKey),
    UnmappedMove,
    Gone,
    Suspended,
}

fn remote_key(folder: &Folder, snapshot: &Snapshot, uid: u32) -> RemoteKey {
    RemoteKey {
        folder: folder.server.clone(),
        validity: snapshot.validity,
        uid,
    }
}

fn visible_messages<'a>(
    inventory: &'a Inventory,
    old: &[Link],
) -> Vec<(&'a Folder, RemoteKey, &'a remote::Message)> {
    // All Mail also holds Inbox and labeled messages. Keep an explicitly
    // archived copy if it still exists and hasn't returned to Inbox.
    let mut labeled = HashSet::new();
    let mut inbox = HashSet::new();
    for (folder, snapshot) in inventory.iter().filter(|(folder, _)| !folder.all_mail) {
        for message in snapshot.messages.values() {
            labeled.insert(message.identity.as_str());
            if matches!(folder.local.as_str(), "Inbox" | "Trash" | "Junk") {
                inbox.insert(message.identity.as_str());
            }
        }
    }
    let archived: HashSet<_> = old
        .iter()
        .filter(|link| link.local.folder == "Archive")
        .map(|link| link.identity.as_str())
        .collect();
    let mut visible = Vec::new();
    for (folder, snapshot) in inventory {
        for (&uid, message) in &snapshot.messages {
            let identity = message.identity.as_str();
            if !folder.all_mail
                || !labeled.contains(identity)
                || (archived.contains(identity) && !inbox.contains(identity))
            {
                visible.push((folder, remote_key(folder, snapshot, uid), message));
            }
        }
    }
    visible
}

fn match_local(inventory: &Inventory, local: &LocalMail, old: &[Link]) -> Vec<Link> {
    let by_uid: HashMap<_, _> = old
        .iter()
        .filter(|link| !link.detached)
        .map(|link| (&link.remote, link))
        .collect();
    let mut free = local.by_identity();
    let mut used = HashSet::new();
    let visible = visible_messages(inventory, old);
    let mut links = Vec::new();
    let mut unmatched = Vec::new();
    // Preserve known keys first, even if a folder has duplicate Message-IDs.
    for (folder, remote, message) in visible {
        if let Some(link) = by_uid.get(&remote)
            && link.local.folder == folder.local
            && link.identity == message.identity
            && local.entries.contains_key(&link.local)
            && used.insert(link.local.clone())
        {
            links.push((*link).clone());
        } else {
            unmatched.push((folder, remote, message));
        }
    }
    for (folder, remote, message) in unmatched {
        if let Some(keys) = free.get_mut(&(folder.local.as_str(), message.identity.as_str())) {
            while let Some(key) = keys.pop() {
                let local = Location {
                    folder: folder.local.clone(),
                    key: key.to_owned(),
                };
                if used.insert(local.clone()) {
                    links.push(Link {
                        local,
                        remote,
                        identity: message.identity.clone(),
                        detached: false,
                    });
                    break;
                }
            }
        }
    }
    links
}

struct LocalMail {
    entries: HashMap<Location, Entry>,
    identities: HashMap<Location, String>,
}

impl LocalMail {
    fn entries(root: &Path) -> HashMap<Location, Entry> {
        maildir::folder_dirs(root)
            .into_iter()
            .flat_map(|(folder, dir)| {
                maildir::entries(&dir).into_iter().map(move |entry| {
                    (
                        Location {
                            folder: folder.clone(),
                            key: entry.key.clone(),
                        },
                        entry,
                    )
                })
            })
            .collect()
    }

    fn read(root: &Path, old: &[Link]) -> Result<Self, String> {
        let entries = Self::entries(root);
        let known: HashMap<_, _> = old
            .iter()
            .map(|link| (&link.local, &link.identity))
            .collect();
        let mut identities = HashMap::new();
        for (location, entry) in &entries {
            let identity = if let Some(identity) = known.get(location) {
                (*identity).clone()
            } else {
                match store::file_key(&entry.path) {
                    Ok(identity) => identity,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(sync_error(e)),
                }
            };
            identities.insert(location.clone(), identity);
        }
        Ok(Self {
            entries,
            identities,
        })
    }

    fn by_identity(&self) -> HashMap<(&str, &str), Vec<&str>> {
        let mut identities: HashMap<_, Vec<_>> = HashMap::new();
        for (location, identity) in &self.identities {
            identities
                .entry((location.folder.as_str(), identity.as_str()))
                .or_default()
                .push(location.key.as_str());
        }
        for keys in identities.values_mut() {
            keys.sort_unstable_by(|a, b| b.cmp(a));
        }
        identities
    }
}

fn sync_error(e: io::Error) -> String {
    format!("IMAP sync: {e}")
}

#[cfg(test)]
mod tests;
