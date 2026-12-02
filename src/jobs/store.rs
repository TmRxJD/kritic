//! Bounded local persistence shared by execution jobs and the mailbox.
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

pub(crate) fn id(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    {
        return Err("IDs require 1-64 ASCII letters, digits, underscore or hyphen".into());
    }
    Ok(())
}

pub(crate) fn hash(value: &impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub(crate) fn read<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(20 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err("stored JSON exceeds 20 MiB; retained for inspection".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn atomic_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let parent = path.parent().ok_or("missing storage parent")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    serde_json::to_writer(file.as_file_mut(), value).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

/// Kernel lock is released on process exit; there is no stale-lock-file takeover.
pub(crate) fn lock(root: &Path) -> Result<File, String> {
    // Durable journal publication includes fsync while holding this lock. A burst
    // of publishers on a busy Windows volume can legitimately exceed two seconds.
    // Keep a finite admission deadline without treating ordinary contention as a
    // failed publication or retrying any partially completed operation.
    lock_with_timeout(root, std::time::Duration::from_secs(30))
}

fn lock_with_timeout(root: &Path, timeout: std::time::Duration) -> Result<File, String> {
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("store.lock"))
        .map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if start.elapsed() < timeout => {
                std::thread::sleep(
                    std::time::Duration::from_millis(10)
                        .min(timeout.saturating_sub(start.elapsed())),
                )
            }
            Err(error) => return Err(format!("store busy or lock unavailable: {error}")),
        }
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn publisher_waits_for_a_slow_durable_writer() {
        let root = tempfile::tempdir().unwrap();
        let held = lock(root.path()).unwrap();
        let path = root.path().to_owned();
        let (started, waiting) = std::sync::mpsc::channel();
        let publisher = std::thread::spawn(move || {
            started.send(()).unwrap();
            lock(&path)
        });
        waiting.recv().unwrap();
        std::thread::sleep(Duration::from_millis(2200));
        drop(held);
        publisher.join().unwrap().unwrap();
    }

    #[test]
    fn busy_store_has_a_finite_deadline_without_taking_over() {
        let root = tempfile::tempdir().unwrap();
        let held = lock(root.path()).unwrap();
        let error = lock_with_timeout(root.path(), Duration::from_millis(25)).unwrap_err();
        assert!(error.contains("store busy or lock unavailable"));
        drop(held);
        assert!(lock(root.path()).is_ok());
    }
}
