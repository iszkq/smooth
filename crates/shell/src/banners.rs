//! Temporary ownership of selected native banner preferences. The file lock also covers other sessions.
use smooth_core::store;
use smooth_platform::{banners, util};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::PathBuf;

use banners::Preference;

type Record = BTreeMap<String, Option<u32>>;
const JOURNAL: &str = "windows-banners.json";

pub struct Session {
    path: PathBuf,
    owned: Record,
    _lock: File,
}

impl Session {
    pub fn open() -> io::Result<Self> {
        let dir = util::data_dir();
        fs::create_dir_all(&dir)?;
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(dir.join("windows-banners.lock"))?;
        lock.try_lock()?;
        let path = dir.join(JOURNAL);
        let owned = match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Record::new(),
            Err(e) => return Err(e),
        };
        let mut s = Self { path, owned, _lock: lock };
        // Finish interrupted work before treating any setting as freshly selected.
        s.sync(&[])?;
        Ok(s)
    }

    pub fn sync(&mut self, selected: &[String]) -> io::Result<()> {
        let path = &self.path;
        sync(&mut self.owned, selected, banners::get, banners::suppress, banners::restore, |r| store::save(path, r))
    }
}

fn sync(
    owned: &mut Record,
    selected: &[String],
    get: impl Fn(&str) -> io::Result<Preference>,
    suppress: impl Fn(&str, Option<u32>) -> io::Result<bool>,
    restore: impl Fn(&str, Option<u32>) -> io::Result<()>,
    save: impl Fn(&Record) -> io::Result<()>,
) -> io::Result<()> {
    let want: HashSet<_> = selected.iter().map(|id| id.to_ascii_lowercase()).collect();
    let mut result = Ok(());
    let mut next = owned.clone();
    next.retain(|id, was| {
        if want.contains(&id.to_ascii_lowercase()) {
            return true;
        }
        match restore(id, *was) {
            Ok(()) => false,
            Err(e) => {
                result = Err(e);
                true
            }
        }
    });
    let mut pending = Vec::new();
    let mut have: HashSet<_> = next.keys().map(|id| id.to_ascii_lowercase()).collect();
    for id in selected.iter().filter(|id| have.insert(id.to_ascii_lowercase())) {
        match get(id) {
            Ok(Preference::Shown(value)) => pending.push((id.clone(), value)),
            Ok(_) => {}
            Err(e) => result = Err(e),
        }
    }
    next.extend(pending.iter().cloned());
    if next != *owned {
        // Never touch a preference unless its original state is already durable.
        save(&next)?;
        *owned = next;
    }
    let mut cleaned = owned.clone();
    for (id, original) in pending {
        match suppress(&id, original) {
            Ok(true) => {}
            Ok(false) => {
                cleaned.remove(&id);
            }
            Err(e) => {
                // The registry operation failed before a successful write. Allow a retry.
                cleaned.remove(&id);
                result = Err(e);
            }
        }
    }
    if cleaned != *owned {
        save(&cleaned)?;
        *owned = cleaned;
    }
    result
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.owned.is_empty() {
            let _ = self.sync(&[]);
        }
    }
}

/// Only the default data directory manages the user's Windows settings. The normal process
/// holds the lock while in charge; the guard or the next start can recover after it ends.
pub fn recover() -> io::Result<()> {
    if std::env::var_os("SMOOTH_HOME").is_none() {
        match util::data_dir().join(JOURNAL).try_exists() {
            Ok(true) => {
                Session::open()?;
            }
            Ok(false) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct System {
        settings: RefCell<Record>,
        journal: RefCell<Record>,
        write_fails: bool,
        restore_fails: bool,
        save_fails: bool,
    }

    impl System {
        fn sync(&self, owned: &mut Record, ids: &[&str]) -> io::Result<()> {
            sync(
                owned,
                &ids.iter().map(|i| i.to_string()).collect::<Vec<_>>(),
                |id| {
                    Ok(match self.settings.borrow().get(id) {
                        Some(Some(0)) => Preference::Hidden,
                        Some(v) => Preference::Shown(*v),
                        None => Preference::Unavailable,
                    })
                },
                |id, was| {
                    assert_eq!(self.journal.borrow().get(id), Some(&was));
                    if self.write_fails {
                        return Err(io::ErrorKind::PermissionDenied.into());
                    }
                    self.settings.borrow_mut().insert(id.into(), Some(0));
                    Ok(true)
                },
                |id, was| {
                    if self.restore_fails {
                        return Err(io::ErrorKind::PermissionDenied.into());
                    }
                    let mut settings = self.settings.borrow_mut();
                    if settings.get(id) == Some(&Some(0)) {
                        settings.insert(id.into(), was);
                    }
                    Ok(())
                },
                |r| {
                    if self.save_fails {
                        return Err(io::ErrorKind::PermissionDenied.into());
                    }
                    self.journal.replace(r.clone());
                    Ok(())
                },
            )
        }
    }

    #[test]
    fn clear_restores_only_our_changes_including_an_implicit_default() {
        let s = System::default();
        let start = Record::from([("Chat".into(), None), ("Mail".into(), Some(1)), ("Calendar".into(), Some(0))]);
        s.settings.replace(start.clone());
        let mut owned = Record::new();
        s.sync(&mut owned, &["Chat", "CHAT", "Mail", "Calendar", "NoEntry"]).unwrap();
        assert_eq!(owned, Record::from([("Chat".into(), None), ("Mail".into(), Some(1))]));
        assert!(s.settings.borrow().values().all(|v| *v == Some(0)));
        s.sync(&mut owned, &["CHAT"]).unwrap();
        assert_eq!(s.settings.borrow()["Mail"], Some(1));
        s.sync(&mut owned, &[]).unwrap();
        assert_eq!(*s.settings.borrow(), start);
        assert!(s.journal.borrow().is_empty());
    }

    #[test]
    fn a_user_change_is_not_overwritten_when_recovering_after_exit() {
        let s = System::default();
        s.settings.borrow_mut().insert("Chat".into(), None);
        s.sync(&mut Record::new(), &["Chat"]).unwrap();
        s.settings.borrow_mut().insert("Chat".into(), Some(1));
        let mut recovered = s.journal.borrow().clone();
        s.sync(&mut recovered, &[]).unwrap();
        assert_eq!(s.settings.borrow()["Chat"], Some(1));
        assert!(recovered.is_empty());
    }

    #[test]
    fn failures_keep_recovery_possible_and_never_write_without_a_backup() {
        let mut s = System { save_fails: true, ..Default::default() };
        s.settings.borrow_mut().insert("Chat".into(), Some(1));
        let mut owned = Record::new();
        assert!(s.sync(&mut owned, &["Chat"]).is_err());
        assert_eq!(s.settings.borrow()["Chat"], Some(1));
        s.save_fails = false;
        s.write_fails = true;
        assert!(s.sync(&mut owned, &["Chat"]).is_err());
        assert!(owned.is_empty());
        s.write_fails = false;
        s.sync(&mut owned, &["Chat"]).unwrap();
        s.restore_fails = true;
        assert!(s.sync(&mut owned, &[]).is_err());
        assert_eq!(s.journal.borrow()["Chat"], Some(1));
        s.restore_fails = false;
        s.sync(&mut owned, &[]).unwrap();
        assert_eq!(s.settings.borrow()["Chat"], Some(1));
    }
}
