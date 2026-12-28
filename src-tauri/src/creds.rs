//! Passwords and tokens, kept in the operating system's credential store and nowhere else.
//!
//! Windows caps one credential at 2,560 bytes and Microsoft tokens can be larger, so a secret is
//! split over numbered entries. Every entry starts with the id of the write that made it and the
//! entry count, so a write that was cut short reads as missing instead of as a broken secret.

use std::collections::HashMap;
use std::sync::Mutex;

use keyring_core::{Entry, Error, Result};
use zeroize::Zeroizing;

const SERVICE: &str = "Talaria";
const CHUNK: usize = 2560 - HEADER;
const HEADER: usize = 9; // 8 bytes write id, 1 byte entry count
const MAX_CHUNKS: usize = 16;

/// Every store call holds this lock, whatever its key. Windows loses a delete that overlaps a write
/// to a different entry: the call succeeds and the secret comes back.
static LOCK: Mutex<()> = Mutex::new(());

pub fn init() -> Result<()> {
    #[cfg(windows)]
    keyring_core::set_default_store(windows_native_keyring_store::Store::new()?);
    // macOS and Linux need their own store crate here; until then every call returns NoDefaultStore.
    Ok(())
}

fn entry(key: &str, n: usize) -> Result<Entry> {
    // Local: the secret stays on this PC. The store's default would roam it with a domain profile.
    let local = HashMap::from([("persistence", "Local")]);
    Entry::new_with_modifiers(SERVICE, &format!("{key}/{n}"), &local)
}

fn read(key: &str, n: usize) -> Result<Option<Zeroizing<Vec<u8>>>> {
    match entry(key, n)?.get_secret() {
        Ok(v) if v.len() >= HEADER => Ok(Some(Zeroizing::new(v))),
        Ok(_) | Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Deletes entries from `n` up to the first gap.
fn delete_from(key: &str, mut n: usize) -> Result<()> {
    loop {
        match entry(key, n)?.delete_credential() {
            Ok(()) => n += 1,
            Err(Error::NoEntry) => return Ok(()),
            Err(e) => return Err(e),
        }
    }
}

pub fn set(key: &str, secret: &str) -> Result<()> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let count = secret.len().div_ceil(CHUNK).max(1);
    if count > MAX_CHUNKS {
        return Err(Error::TooLong("secret".into(), (MAX_CHUNKS * CHUNK) as u32));
    }
    let last = read(key, 0)?.map_or(0, |v| u64::from_le_bytes(v[..8].try_into().unwrap()));
    for n in 0..count {
        let part = &secret.as_bytes()[n * CHUNK..secret.len().min((n + 1) * CHUNK)];
        let mut blob = Zeroizing::new(Vec::with_capacity(HEADER + part.len()));
        blob.extend_from_slice(&last.wrapping_add(1).to_le_bytes());
        blob.push(count as u8);
        blob.extend_from_slice(part);
        entry(key, n)?.set_secret(&blob)?;
    }
    delete_from(key, count)
}

pub fn get(key: &str) -> Result<Option<Zeroizing<String>>> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(first) = read(key, 0)? else {
        return Ok(None);
    };
    let mut all = Zeroizing::new(first[HEADER..].to_vec());
    for n in 1..first[8] as usize {
        match read(key, n)? {
            Some(part) if part[..HEADER] == first[..HEADER] => {
                all.extend_from_slice(&part[HEADER..])
            }
            _ => return Ok(None),
        }
    }
    Ok(std::str::from_utf8(&all)
        .ok()
        .map(|s| Zeroizing::new(s.to_owned())))
}

pub fn delete(key: &str) -> Result<()> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    delete_from(key, 0)
}

/// Runs against the real Windows Credential Manager, under keys that are removed afterwards.
#[cfg(all(test, windows))]
mod tests {
    use super::*;

    struct Key(String);
    impl Key {
        fn new(name: &str) -> Self {
            init().unwrap();
            Key(format!("test-{}-{name}", std::process::id()))
        }
    }
    impl Drop for Key {
        fn drop(&mut self) {
            let _ = delete(&self.0);
        }
    }

    #[test]
    fn long_secrets_round_trip_and_shrink() {
        let k = Key::new("long");
        assert!(get(&k.0).unwrap().is_none());
        let token = "tökén".repeat(1200);
        set(&k.0, &token).unwrap();
        assert_eq!(*get(&k.0).unwrap().unwrap(), token);
        set(&k.0, "short").unwrap();
        assert_eq!(*get(&k.0).unwrap().unwrap(), "short");
        assert!(
            {
                let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
                read(&k.0, 1).unwrap().is_none()
            },
            "old parts must not stay behind"
        );
        delete(&k.0).unwrap();
        assert!(get(&k.0).unwrap().is_none());
        assert!(set(&k.0, &"x".repeat(MAX_CHUNKS * CHUNK + 1)).is_err());
    }

    #[test]
    fn an_interrupted_write_reads_as_missing() {
        let k = Key::new("torn");
        set(&k.0, &"a".repeat(6000)).unwrap();
        let locked = || LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let second = {
            let _guard = locked();
            entry(&k.0, 1).unwrap().get_secret().unwrap()
        };
        set(&k.0, &"b".repeat(6000)).unwrap();
        {
            let _guard = locked();
            entry(&k.0, 1).unwrap().set_secret(&second).unwrap();
        }
        assert!(get(&k.0).unwrap().is_none());
    }
}
