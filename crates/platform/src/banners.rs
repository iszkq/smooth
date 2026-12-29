//! Per-sender Windows banner preferences. Do not turn off notifications or change their history.
use crate::util;
use std::io;
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND};
use windows::Win32::System::Registry::*;

const SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const BANNER: &str = "ShowBanner";

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn missing(code: windows::Win32::Foundation::WIN32_ERROR) -> bool {
    code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND
}

fn open(id: &str, access: REG_SAM_FLAGS) -> io::Result<Option<Key>> {
    if id.encode_utf16().count() > 512 || id.contains(['\0', '/']) || id.split('\\').any(|part| matches!(part, "" | "." | "..")) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut key = HKEY::default();
    let code = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(format!("{SETTINGS}\\{id}")), None, access, &mut key) };
    if missing(code) {
        Ok(None)
    } else if code.is_err() {
        Err(io::Error::from_raw_os_error(code.0 as i32))
    } else {
        Ok(Some(Key(key)))
    }
}

impl Key {
    fn dword(&self, name: &str) -> io::Result<Option<u32>> {
        let (mut kind, mut word, mut size) = (REG_VALUE_TYPE(0), [0u8; 4], 4u32);
        let code = unsafe { RegQueryValueExW(self.0, &HSTRING::from(name), None, Some(&mut kind), Some(word.as_mut_ptr()), Some(&mut size)) };
        if missing(code) {
            return Ok(None);
        }
        if code == ERROR_MORE_DATA || (code.is_ok() && (kind != REG_DWORD || size != 4)) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if code.is_err() {
            return Err(io::Error::from_raw_os_error(code.0 as i32));
        }
        Ok(Some(u32::from_le_bytes(word)))
    }

    fn banner(&self, value: Option<u32>) -> io::Result<()> {
        let name = HSTRING::from(BANNER);
        let code = unsafe {
            match value {
                Some(v) => RegSetValueExW(self.0, &name, None, REG_DWORD, Some(&v.to_le_bytes())),
                None => RegDeleteValueW(self.0, &name),
            }
        };
        if code.is_ok() || (value.is_none() && missing(code)) {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code.0 as i32))
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Preference {
    /// No sender entry, notifications disabled, or no notification history.
    Unavailable,
    Hidden,
    /// The setting may be absent (Windows' default), or explicitly on.
    Shown(Option<u32>),
}

fn preference(key: &Key) -> io::Result<Preference> {
    if key.dword("Enabled")? == Some(0) || key.dword("ShowInActionCenter")? == Some(0) {
        return Ok(Preference::Unavailable);
    }
    match key.dword(BANNER)? {
        Some(0) => Ok(Preference::Hidden),
        v @ (None | Some(1)) => Ok(Preference::Shown(v)),
        Some(_) => Err(io::ErrorKind::InvalidData.into()),
    }
}

pub fn get(id: &str) -> io::Result<Preference> {
    open(id, KEY_QUERY_VALUE)?.as_ref().map_or(Ok(Preference::Unavailable), preference)
}

/// Recheck after the recovery record is written: if the preference changed, leave it alone.
pub fn suppress(id: &str, original: Option<u32>) -> io::Result<bool> {
    let Some(key) = open(id, KEY_QUERY_VALUE | KEY_SET_VALUE)? else { return Ok(false) };
    if preference(&key)? != Preference::Shown(original) {
        return Ok(false);
    }
    key.banner(Some(0))?;
    Ok(true)
}

/// Only undo our zero. A different value means the user or Windows already changed it.
pub fn restore(id: &str, original: Option<u32>) -> io::Result<()> {
    if !matches!(original, None | Some(1)) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if let Some(key) = open(id, KEY_QUERY_VALUE | KEY_SET_VALUE)? {
        match key.dword(BANNER) {
            Ok(Some(0)) => key.banner(original)?,
            Err(e) if e.kind() != io::ErrorKind::InvalidData => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

pub fn senders(extra: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut ids = util::reg_keys(HKEY_CURRENT_USER, SETTINGS);
    ids.extend(extra);
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.to_ascii_lowercase()) && get(id).is_ok_and(|v| v != Preference::Unavailable));
    ids
}
