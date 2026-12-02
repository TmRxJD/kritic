//! Per-invocation clock and redacted diagnostics. No model or shared process is stopped here.

use std::future::Future;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct RequestMetadata {
    pub branch: String,
    pub path_count: usize,
    pub paths_sha256: String,
    pub base_sha256: Option<String>,
    pub task_bytes: usize,
    pub diff_bytes: Option<usize>,
    pub artifact_bytes: Option<usize>,
}

impl RequestMetadata {
    pub fn new(
        branch: &str,
        paths: &[String],
        base: Option<&str>,
        task: &str,
        diff: Option<&str>,
        artifact: Option<&str>,
    ) -> Self {
        // Length-prefix every path so different lists cannot collide by concatenation.
        let mut hash = Sha256::new();
        for path in paths {
            hash.update((path.len() as u64).to_le_bytes());
            hash.update(path.as_bytes());
        }
        Self {
            branch: branch.into(),
            path_count: paths.len(),
            paths_sha256: hex(&hash.finalize()),
            base_sha256: base.map(|s| hex(&Sha256::digest(s.as_bytes()))),
            task_bytes: task.len(),
            diff_bytes: diff.map(str::len),
            artifact_bytes: artifact.map(str::len),
        }
    }
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct BuildIdentity {
    pub package_version: String,
    pub executable_sha256: Option<String>,
    /// A current checkout's HEAD does not establish which source built this executable.
    pub source_revision: Option<String>,
    pub provenance_gap: String,
}

fn build_identity() -> BuildIdentity {
    static IDENTITY: OnceLock<BuildIdentity> = OnceLock::new();
    IDENTITY.get_or_init(|| {
        let hash = std::env::current_exe().ok().and_then(|path| {
            use std::io::Read;
            let mut file = std::fs::File::open(path).ok()?;
            let mut hasher = Sha256::new();
            let mut buf = [0; 64 * 1024];
            loop {
                let n = file.read(&mut buf).ok()?;
                if n == 0 { break; }
                hasher.update(&buf[..n]);
            }
            Some(hex(&hasher.finalize()))
        });
        BuildIdentity {
            package_version: env!("CARGO_PKG_VERSION").into(),
            executable_sha256: hash, source_revision: None,
            provenance_gap: "Source revision is not bound to this executable; hash identifies observed executable bytes only".into(),
        }
    }).clone()
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct RequestSnapshot {
    pub request_id: String,
    pub phase: String,
    pub elapsed_ms: u64,
    pub budget_ms: u64,
    pub done: usize,
    /// Unknown until units have actually been prepared. Splitting a truncated unit grows it.
    pub total: Option<usize>,
    pub metadata: RequestMetadata,
    pub build: Option<BuildIdentity>,
    pub blocking_overrun: bool,
    pub cancellation: String,
    /// Diagnostic only; incomplete work never gets aggregate scores or approval.
    pub completed_units: Vec<super::ChunkVerdict>,
}

#[derive(Clone)]
pub struct RequestContext {
    started: tokio::time::Instant,
    at: tokio::time::Instant,
    state: Arc<Mutex<RequestSnapshot>>,
}

impl RequestContext {
    pub fn new(budget: Duration, metadata: RequestMetadata) -> Self {
        Self::new_with_metadata(budget, || metadata)
    }

    /// Start the absolute clock before hashing request metadata. A late synchronous metadata
    /// builder is retained as an overrun, without pretending that it could be interrupted.
    pub fn new_with_metadata(budget: Duration, metadata: impl FnOnce() -> RequestMetadata) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let started = tokio::time::Instant::now();
        let at = started + budget;
        let metadata = metadata();
        let overrun = tokio::time::Instant::now() >= at;
        Self {
            started,
            at,
            state: Arc::new(Mutex::new(RequestSnapshot {
                request_id: format!(
                    "{}-{}-{}",
                    std::process::id(),
                    chrono::Utc::now().timestamp_micros(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ),
                phase: if overrun {
                    "request_metadata"
                } else {
                    "received"
                }
                .into(),
                elapsed_ms: 0,
                budget_ms: budget.as_millis().min(u64::MAX as u128) as u64,
                done: 0,
                total: None,
                metadata,
                build: None,
                blocking_overrun: overrun,
                cancellation: if overrun {
                    "synchronous request metadata completed after deadline; it was not cancelled"
                } else {
                    "not requested"
                }
                .into(),
                completed_units: Vec::new(),
            })),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, RequestSnapshot> {
        // Recover diagnostics even if a caller panicked while recording progress.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn snapshot(&self) -> RequestSnapshot {
        let mut snapshot = self.state().clone();
        snapshot.elapsed_ms = self.started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        snapshot
    }

    pub fn phase(&self, phase: &str) {
        self.state().phase = phase.into();
        self.emit();
    }

    pub fn units(&self, done: usize, total: usize) {
        let mut state = self.state();
        state.done = done;
        state.total = Some(total);
        drop(state);
        self.emit();
    }

    pub fn completed(&self, verdict: &super::ChunkVerdict, total: usize) {
        let mut state = self.state();
        state.completed_units.push(verdict.clone());
        state.done = state.completed_units.len();
        state.total = Some(total);
        drop(state);
        self.emit();
    }

    fn emit(&self) {
        let s = self.snapshot();
        // Never copy task, diff, artifact or paths into the progress stream.
        crate::events::emit(
            "progress",
            serde_json::json!({
                "tool": "critic_score", "request_id": s.request_id, "phase": s.phase,
                "elapsed_ms": s.elapsed_ms, "done": s.done, "total": s.total,
            }),
        );
    }

    pub fn check(&self) -> Result<(), String> {
        if tokio::time::Instant::now() >= self.at {
            Err(self.deadline_error())
        } else {
            Ok(())
        }
    }

    pub fn deadline_error(&self) -> String {
        let s = self.snapshot();
        let total = s.total.map_or_else(|| "unknown".into(), |n| n.to_string());
        format!(
            "critic deadline exceeded: request {}; phase {}; {}ms elapsed / {}ms budget; {}/{total} units complete; {}",
            s.request_id, s.phase, s.elapsed_ms, s.budget_ms, s.done, s.cancellation
        )
    }

    pub async fn bound<T>(
        &self,
        future: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        self.check()?;
        match tokio::time::timeout_at(self.at, future).await {
            Ok(result) => {
                self.check()?;
                result
            }
            Err(_) => {
                self.state().cancellation =
                    "request future cancelled; remote cancellation unconfirmed".into();
                Err(self.deadline_error())
            }
        }
    }

    /// Synchronous filesystem work cannot be interrupted. Check AFTER it returns too, so an
    /// overrun is never reported as a cancelled loader or accepted as an on-time success.
    pub fn blocking<T>(&self, operation: impl FnOnce() -> T) -> Result<T, String> {
        self.check()?;
        let value = operation();
        if tokio::time::Instant::now() >= self.at {
            let mut state = self.state();
            state.blocking_overrun = true;
            state.cancellation =
                "synchronous operation completed after deadline; it was not cancelled".into();
            drop(state);
            Err(self.deadline_error())
        } else {
            Ok(value)
        }
    }

    pub fn identify_build(&self) -> Result<(), String> {
        self.check()?;
        self.phase("build_identity");
        let identity = self.blocking(build_identity)?;
        self.state().build = Some(identity);
        Ok(())
    }

    /// Prepare the completeness digest and typed state on the same measured synchronous
    /// boundary. Exposed so deterministic callers can exercise a blocking preparation stall.
    pub fn prepare_completeness<T>(&self, operation: impl FnOnce() -> T) -> Result<T, String> {
        self.check()?;
        self.phase("completeness");
        self.blocking(operation)
    }

    /// Own and reap only this child. Cancellation says exactly what was observed, never that
    /// descendants or a remote inference were stopped. Cleanup may take up to 250ms extra.
    pub async fn command(
        &self,
        command: &mut tokio::process::Command,
    ) -> Result<std::process::Output, String> {
        self.check()?;
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        let mut child = command
            .spawn()
            .map_err(|e| format!("request child spawn failed: {e}"))?;
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let result = tokio::time::timeout_at(self.at, async {
            let (status, _, _) = tokio::try_join!(
                child.wait(),
                async {
                    if let Some(pipe) = &mut stdout {
                        pipe.read_to_end(&mut out).await?;
                    }
                    Ok::<_, std::io::Error>(())
                },
                async {
                    if let Some(pipe) = &mut stderr {
                        pipe.read_to_end(&mut err).await?;
                    }
                    Ok::<_, std::io::Error>(())
                }
            )?;
            Ok::<_, std::io::Error>(status)
        })
        .await;
        match result {
            Ok(Ok(status)) => {
                self.check()?;
                Ok(std::process::Output {
                    status,
                    stdout: out,
                    stderr: err,
                })
            }
            Ok(Err(e)) => Err(format!("request child output failed: {e}")),
            Err(_) => {
                let kill = child.start_kill();
                let reaped = tokio::time::timeout(Duration::from_millis(250), child.wait()).await;
                self.state().cancellation = format!(
                    "owned child kill attempted ({}); direct child exit {}; descendants unknown",
                    if kill.is_ok() { "accepted" } else { "failed" },
                    if matches!(reaped, Ok(Ok(_))) {
                        "confirmed"
                    } else {
                        "unconfirmed"
                    }
                );
                Err(self.deadline_error())
            }
        }
    }
}
