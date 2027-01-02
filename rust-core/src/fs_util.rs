use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const BUSY_ATTEMPTS: usize = 5;
const BUSY_DELAY_MS: u64 = 50;

fn is_transient_busy(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::PermissionDenied {
        return true;
    }
    matches!(err.raw_os_error(), Some(5 | 32 | 33 | 13 | 16))
}

pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let pid = std::process::id();
    let uuid = Uuid::new_v4();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp = path.with_file_name(format!("{file_name}.{pid}.{uuid}.tmp"));

    let write_res = (|| -> io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    for attempt in 1..=BUSY_ATTEMPTS {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < BUSY_ATTEMPTS && is_transient_busy(&e) => {
                thread::sleep(Duration::from_millis(BUSY_DELAY_MS));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Ok(())
}

pub fn remove_file_retry(path: &Path) -> io::Result<()> {
    for attempt in 1..=BUSY_ATTEMPTS {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) if attempt < BUSY_ATTEMPTS && is_transient_busy(&e) => {
                thread::sleep(Duration::from_millis(BUSY_DELAY_MS));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct LockPayload {
    pid: u32,
    created_at_ms: u128,
}

pub struct ProcessLock {
    path: PathBuf,
}

impl Drop for ProcessLock {
    fn drop(&mut self) {
        let _ = remove_file_retry(&self.path);
    }
}

fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .map(|o| {
                let out = String::from_utf8_lossy(&o.stdout);
                out.contains(&pid.to_string())
            })
            .unwrap_or(false)
    }
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockSkipReason {
    LockBusy,
    LockDebris,
}

pub enum AcquireOutcome {
    Acquired(ProcessLock),
    Skipped(LockSkipReason),
}

impl ProcessLock {
    pub fn try_acquire_or_reclaim(lock_path: &Path) -> io::Result<AcquireOutcome> {
        if let Some(parent) = lock_path.parent() {
            ensure_private_dir(parent)?;
        }
        for _ in 0..2 {
            match OpenOptions::new().write(true).create_new(true).open(lock_path) {
                Ok(mut f) => {
                    let payload = LockPayload {
                        pid: std::process::id(),
                        created_at_ms: now_ms(),
                    };
                    let _ = f.write_all(
                        serde_json::to_string(&payload)
                            .unwrap_or_default()
                            .as_bytes(),
                    );
                    let _ = f.sync_all();
                    return Ok(AcquireOutcome::Acquired(ProcessLock {
                        path: lock_path.to_path_buf(),
                    }));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    if let Ok(raw) = fs::read_to_string(lock_path) {
                        if let Ok(info) = serde_json::from_str::<LockPayload>(&raw) {
                            let age_ms = now_ms().saturating_sub(info.created_at_ms);
                            if !is_pid_alive(info.pid) && age_ms > 5_000 {
                                if fs::remove_file(lock_path).is_ok() {
                                    continue;
                                }
                                return Ok(AcquireOutcome::Skipped(LockSkipReason::LockDebris));
                            }
                            if age_ms > 15 * 60 * 1000 && !is_pid_alive(info.pid) {
                                return Ok(AcquireOutcome::Skipped(LockSkipReason::LockDebris));
                            }
                            return Ok(AcquireOutcome::Skipped(LockSkipReason::LockBusy));
                        }
                    }
                    // Unreadable/corrupt lock older than 10s can be debris.
                    if let Ok(meta) = fs::metadata(lock_path) {
                        if let Ok(modified) = meta.modified() {
                            if SystemTime::now()
                                .duration_since(modified)
                                .unwrap_or_default()
                                > Duration::from_secs(15)
                            {
                                if fs::remove_file(lock_path).is_ok() {
                                    continue;
                                }
                                return Ok(AcquireOutcome::Skipped(LockSkipReason::LockDebris));
                            }
                        }
                    }
                    return Ok(AcquireOutcome::Skipped(LockSkipReason::LockBusy));
                }
                Err(e) => return Err(e),
            }
        }
        Ok(AcquireOutcome::Skipped(LockSkipReason::LockBusy))
    }

    pub fn acquire_wait(lock_path: &Path, timeout_ms: u64) -> io::Result<Option<ProcessLock>> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            match Self::try_acquire_or_reclaim(lock_path)? {
                AcquireOutcome::Acquired(lock) => return Ok(Some(lock)),
                AcquireOutcome::Skipped(_) => {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                    thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }
}
