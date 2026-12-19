//! Optional House data. Only the desktop entry point starts a worker.
use super::{PackedFile, DEFAULT_TABLEBASE};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::Path;
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

const URL: &str = "https://github.com/mtandersson/palace-game/releases/download/tablebase-v1/palace-through-six-with-actions.packed";
const SHA256: &str = "ee4da2f553defa0a3f87ea93fbe77be44624df7544e0769714ec1243a1d88636";
pub const BYTES: u64 = 126_694_725;
const CACHE_FILE: &str = "house-v1.packed";

// The worker publishes the already indexed file once. Bots in an existing
// deal can use it without waiting for a worker or re-opening it every frame.
pub(super) static TABLE: OnceLock<Mutex<PackedFile>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Checking,
    Downloading(u64),
    Verifying,
    Ready,
    Unavailable,
}

pub fn start() -> mpsc::Receiver<Status> {
    let (tx, rx) = mpsc::channel();
    if std::env::var_os("PALACE_TABLEBASE").is_some() || std::env::var_os("PALACE_TABLEBASE_DOWNLOAD").as_deref() == Some("0".as_ref()) {
        return rx;
    }
    let failure = tx.clone();
    if std::thread::Builder::new()
        .name("palace-table".into())
        .spawn(move || {
            if Path::new(DEFAULT_TABLEBASE).is_file() || TABLE.get().is_some() {
                return;
            }
            let report = |s| {
                let _ = tx.send(s);
            };
            report(Status::Checking);
            match load(&report) {
                Ok(table) => {
                    let _ = TABLE.set(Mutex::new(table));
                    report(Status::Ready);
                }
                Err(err) => {
                    eprintln!("Optional move table unavailable: {}", err.kind());
                    report(Status::Unavailable);
                }
            }
        })
        .is_err()
    {
        let _ = failure.send(Status::Unavailable);
    }
    rx
}

fn load(report: &impl Fn(Status)) -> io::Result<PackedFile> {
    let dir = dirs::cache_dir().ok_or_else(|| io::Error::other("no cache directory"))?.join("palace");
    fs::create_dir_all(&dir)?;
    let path = dir.join(CACHE_FILE);
    if let Ok(file) = verified(&path, BYTES, SHA256) {
        return index(file);
    }

    report(Status::Downloading(0));
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(12)))
        .timeout_recv_body(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(1800)))
        .build()
        .new_agent();
    let mut response = agent.get(URL).call().map_err(io::Error::other)?;
    if response.status() != 200 {
        return Err(io::Error::other("unexpected response"));
    }
    let file = install(response.body_mut().as_reader(), &path, BYTES, SHA256, report)?;
    index(file)
}

fn index(mut file: File) -> io::Result<PackedFile> {
    file.rewind()?;
    PackedFile::from_file(file).ok_or_else(|| io::Error::other("invalid table index"))
}

fn verified(path: &Path, size: u64, hash: &str) -> io::Result<File> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() != size {
        return Err(io::Error::other("wrong cache entry"));
    }
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    io::copy(&mut (&mut file).take(size + 1), &mut digest)?;
    if format!("{:x}", digest.finalize()) != hash {
        return Err(io::Error::other("wrong cache digest"));
    }
    Ok(file)
}

fn install(mut source: impl Read, path: &Path, size: u64, hash: &str, report: &impl Fn(Status)) -> io::Result<File> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    let mut buffer = [0; 65536];
    let mut count = 0;
    let mut digest = Sha256::new();
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        let previous = count;
        count += n as u64;
        if count > size {
            return Err(io::Error::other("excess data"));
        }
        digest.update(&buffer[..n]);
        tmp.write_all(&buffer[..n])?;
        if count * 100 / size != previous * 100 / size {
            report(Status::Downloading(count));
        }
    }
    report(Status::Verifying);
    if count != size || format!("{:x}", digest.finalize()) != hash {
        return Err(io::Error::other("incomplete or corrupt download"));
    }
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn only_a_complete_verified_table_replaces_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CACHE_FILE);
        fs::write(&path, b"old").unwrap();
        assert!(verified(&path, 3, ABC).is_err());
        for body in ["ab", "bad", "abcd"] {
            assert!(install(body.as_bytes(), &path, 3, ABC, &|_| {}).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"old");
            assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        }
        let events = std::cell::RefCell::new(Vec::new());
        install(&b"abc"[..], &path, 3, ABC, &|s| events.borrow_mut().push(s)).unwrap();
        assert_eq!(*events.borrow(), [Status::Downloading(3), Status::Verifying]);
        assert!(verified(&path, 3, ABC).is_ok());
    }
}
