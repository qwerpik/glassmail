//! An account's durable operation queue. The mutex only covers disk work.

use std::{
    collections::VecDeque,
    fs, io,
    path::Path,
    sync::{Mutex, MutexGuard},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    config::{self, Account},
    fetch::MailboxIdentity,
    maildir::Entry,
    store,
};

use super::Location;

pub(super) static LOCAL: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Action {
    Flags { add: String, remove: String },
    Move { to: Location },
    Delete,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Operation {
    pub from: Location,
    pub identity: String,
    pub action: Action,
    pub copy: Option<CopyProgress>,
    #[serde(default)]
    pub local_pending: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CopyProgress {
    pub server: String,
    pub validity: u32,
    /// UIDs up to this point were present before the first COPY attempt.
    pub previous_uid: u32,
    pub copied: bool,
    #[serde(default)]
    pub uid: Option<u32>,
}

pub(super) type Queue = VecDeque<Operation>;

#[derive(Serialize, Deserialize)]
struct Bound<T> {
    mailbox: MailboxIdentity,
    value: T,
}

pub(super) fn read<T: DeserializeOwned + Default>(
    data: &Path,
    account: &Account,
    file: &str,
) -> io::Result<T> {
    let path = path(data, account, file)?;
    match fs::read(&path) {
        Ok(bytes) => {
            let bound: Bound<T> = serde_json::from_slice(&bytes)
                .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))?;
            Ok(if bound.mailbox == account.into() {
                bound.value
            } else {
                T::default()
            })
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}

/// If the app stopped between journaling and renaming, check the last
/// operation against the Maildir before allowing any server writes.
pub(super) fn load_queue(data: &Path, account: &Account) -> io::Result<Queue> {
    let mut queue: Queue = read(data, account, "queue.json")?;
    if let Some(first) = queue.iter().position(|op| op.local_pending) {
        let root = data.join(&account.store);
        let at = |location: &Location| {
            crate::maildir::folder_dir(&root, &location.folder).and_then(|dir| {
                crate::maildir::entries(&dir)
                    .into_iter()
                    .find(|e| e.key == location.key)
            })
        };
        for mut op in queue.split_off(first) {
            let source = at(&op.from);
            let applied = match &op.action {
                Action::Flags { add, remove } => source.is_some_and(|entry| {
                    add.chars().all(|c| entry.flags.contains(c))
                        && remove
                            .chars()
                            .all(|c| add.contains(c) || !entry.flags.contains(c))
                }),
                Action::Move { to } => {
                    source.is_none()
                        && at(to).is_some_and(|entry| {
                            store::file_key(&entry.path)
                                .is_ok_and(|identity| identity == op.identity)
                        })
                }
                Action::Delete => source.is_none(),
            };
            if applied {
                op.local_pending = false;
                queue.push_back(op);
            }
        }
        write(data, account, "queue.json", &queue)?;
    }
    Ok(queue)
}

pub(super) fn write<T: Serialize>(
    data: &Path,
    account: &Account,
    file: &str,
    value: &T,
) -> io::Result<()> {
    let path = path(data, account, file)?;
    fs::create_dir_all(path.parent().expect("sync directory"))?;
    let tmp = path.with_extension("tmp");
    let bytes = serde_json::to_vec(&Bound {
        mailbox: account.into(),
        value,
    })?;
    {
        use io::Write;
        let mut out = fs::File::create(&tmp)?;
        out.write_all(&bytes)?;
        out.sync_all()?;
    }
    fs::rename(tmp, path)
}

fn path(data: &Path, account: &Account, file: &str) -> io::Result<std::path::PathBuf> {
    let id = account
        .id
        .ok_or_else(|| io::Error::other("Missing account id"))?;
    Ok(data.join("imap-sync").join(id.to_string()).join(file))
}

pub(super) fn lock() -> io::Result<MutexGuard<'static, ()>> {
    LOCAL
        .lock()
        .map_err(|_| io::Error::other("IMAP sync lock poisoned"))
}

pub(crate) struct LocalChanges {
    _guard: MutexGuard<'static, ()>,
    account: Account,
    data: std::path::PathBuf,
    queue: Queue,
    changed: bool,
}

impl LocalChanges {
    pub(crate) fn for_address(address: &str) -> Result<Option<Self>, String> {
        if std::env::var_os("GLASSMAIL_MAILDIR").is_some() {
            return Ok(None);
        }
        let config = config::get()?;
        let account = if address.is_empty() {
            config.accounts.first()
        } else {
            config.account(address)
        };
        account.cloned().map_or(Ok(None), |account| {
            Self::new(config::data_dir(), account).map_err(|e| e.to_string())
        })
    }

    pub(super) fn new(data: std::path::PathBuf, account: Account) -> io::Result<Option<Self>> {
        if !account.syncs_imap() {
            return Ok(None);
        }
        let guard = lock()?;
        let queue = load_queue(&data, &account)?;
        Ok(Some(Self {
            _guard: guard,
            account,
            data,
            queue,
            changed: false,
        }))
    }

    /// Journal before touching the Maildir, so a crash cannot lose the server
    /// operation. A failed local change rolls back the tail before releasing the lock.
    pub(crate) fn apply(
        changes: Option<&mut Self>,
        folder: &str,
        entry: &Entry,
        action: Action,
        change: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let Some(changes) = changes else {
            return change();
        };
        let identity = store::file_key(&entry.path)?;
        changes.queue.push_back(Operation {
            from: Location {
                folder: folder.into(),
                key: entry.key.clone(),
            },
            identity,
            action,
            copy: None,
            local_pending: true,
        });
        if let Err(e) = changes.save() {
            changes.queue.pop_back();
            return Err(e);
        }
        if let Err(e) = change() {
            changes.queue.pop_back();
            changes.save()?;
            return Err(e);
        }
        changes
            .queue
            .back_mut()
            .expect("operation journaled")
            .local_pending = false;
        changes.changed = true;
        Ok(())
    }

    /// One queue write covers an entire Empty Trash/Junk action.
    pub(crate) fn delete_files(
        changes: Option<&mut Self>,
        folder: &str,
        entries: &[Entry],
    ) -> io::Result<()> {
        let Some(changes) = changes.filter(|_| !entries.is_empty()) else {
            return entries
                .iter()
                .try_for_each(|entry| fs::remove_file(&entry.path));
        };
        let additions: Vec<_> = entries
            .iter()
            .map(|entry| {
                Ok(Operation {
                    from: Location {
                        folder: folder.into(),
                        key: entry.key.clone(),
                    },
                    identity: store::file_key(&entry.path)?,
                    action: Action::Delete,
                    copy: None,
                    local_pending: true,
                })
            })
            .collect::<io::Result<_>>()?;
        let first = changes.queue.len();
        changes.queue.extend(additions);
        if let Err(e) = changes.save() {
            changes.queue.truncate(first);
            return Err(e);
        }
        changes.changed = true;
        for (index, entry) in entries.iter().enumerate() {
            if let Err(e) = fs::remove_file(&entry.path) {
                changes.queue.truncate(first + index);
                return Err(e);
            }
            changes.queue[first + index].local_pending = false;
        }
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        write(&self.data, &self.account, "queue.json", &self.queue)
    }
}

impl Drop for LocalChanges {
    fn drop(&mut self) {
        if self.changed {
            if let Err(e) = self.save() {
                eprintln!(
                    "IMAP sync: could not confirm local change for {}: {e}",
                    self.account.address
                );
            }
            if let Some(id) = self.account.id {
                crate::request_check(crate::CheckRequest::Account(id));
            }
        }
    }
}
