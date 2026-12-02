//! `cli_run`: the CLI builder. A command is declared as data (program, argv array, cwd, stdin text,
//! env) or as a script (language + code) and executed with NO shell in between, so heredocs,
//! `sed`/`awk` one-liners, `python -c "..."` and nested quoting can't mangle it. Windows `.cmd`/`.bat`
//! shims are resolved explicitly; script code is written as UTF-8 (no BOM) to a temp file.
//! `dry_run` returns the resolved command without running it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
mod process;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const DEFAULT_TIMEOUT_S: u64 = 120;
pub const MAX_TIMEOUT_S: u64 = 600;
pub const DEFAULT_MAX_CHARS: usize = 20_000;

#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
pub struct Script {
    /// python | node | powershell | bash | cmd
    pub language: String,
    /// The script text, verbatim (any quoting, newlines, heredoc-looking content).
    pub code: String,
    /// Arguments passed to the script (argv after the script path).
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
pub struct CliParams {
    /// Local-model-owned read-only tool loop: a bounded goal, explicit corpus and budgets.
    /// Use {"schema":true} for its deferred contract. Does not return each intermediate step to the frontier.
    #[serde(default)]
    pub task: Option<serde_json::Value>,
    /// Optional command batch. Use {"schema":true} for its deferred contract; otherwise
    /// {"commands":[{"id":"name","program":"rg","args":["pattern","src"]}]}.
    /// Batch execution is handled by the server; do not combine with a single command.
    #[serde(default)]
    pub batch: Option<serde_json::Value>,
    /// Executable name or path, resolved on PATH/PATHEXT (`git`, `cargo`, `npm`). Not a shell: no pipes,
    /// redirects or globs. Mutually exclusive with `script`.
    #[serde(default)]
    pub program: Option<String>,
    /// Arguments, one array element each, passed verbatim (no quoting needed).
    #[serde(default)]
    pub args: Vec<String>,
    /// Run a script instead of a program. Use this for multi-line code instead of heredocs or `-c`.
    #[serde(default)]
    pub script: Option<Script>,
    /// Working directory (default: the server's).
    #[serde(default)]
    pub cwd: Option<String>,
    /// Text written to the process's stdin, verbatim. Replaces heredocs and `echo ... |`.
    #[serde(default)]
    pub stdin: Option<String>,
    /// Extra environment variables.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Timeout in seconds (default 120, max 600). The process tree is killed on timeout.
    #[serde(default)]
    pub timeout_s: Option<u64>,
    /// Preview chars per stream, including clipping markers. MCP default 2000; raw evidence retained.
    #[serde(default)]
    pub max_output_chars: Option<usize>,
    /// Resolve and validate only; return the command line without running it.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CliResult {
    pub tool: String,
    /// false when the command was rejected, could not start, or timed out. A nonzero exit code is
    /// reported in `exit_code`, not as an error.
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    /// Fully resolved program path.
    pub resolved_program: Option<String>,
    /// The argv actually used (script path included).
    pub argv: Vec<String>,
    /// Human-readable command line, quoted for the platform. Display only; it is never re-parsed.
    pub display: Option<String>,
    pub cwd: Option<String>,
    pub duration_ms: u64,
    pub dry_run: bool,
    pub error: Option<String>,
    /// Always null: cli_run reports an outcome, it does not approve anything.
    pub approval: Option<bool>,
    /// Persistent raw stdout/stderr, when called by the MCP server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence_dir: Option<String>,
    /// False if capture failed or exceeded the per-stream 16 MiB evidence limit.
    pub capture_complete: bool,
    /// True only after the operating system returned a process handle.
    pub process_started: bool,
    /// A process may have had effects but required post-spawn evidence was lost.
    pub outcome_unknown: bool,
    /// Exact durable admission receipt returned by the optional pre-spawn callback.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_gate: Option<crate::pipeline::context::Pin>,
}

impl CliResult {
    fn failed(error: impl Into<String>) -> Self {
        CliResult {
            tool: "cli_run".into(),
            ok: false,
            exit_code: None,
            timed_out: false,
            stdout: String::new(),
            stderr: String::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            resolved_program: None,
            argv: vec![],
            display: None,
            cwd: None,
            duration_ms: 0,
            dry_run: false,
            error: Some(error.into()),
            approval: None,
            evidence_dir: None,
            capture_complete: true,
            process_started: false,
            outcome_unknown: false,
            launch_gate: None,
        }
    }
}

/// Shells whose inline-command flags re-introduce the quoting layer this tool exists to remove.
const SHELLS: &[&str] = &["sh", "bash", "zsh", "cmd", "powershell", "pwsh"];
const INLINE_FLAGS: &[&str] = &[
    "-c",
    "/c",
    "/k",
    "-command",
    "-encodedcommand",
    "-e",
    "-ec",
    "-lc",
];

/// Reject shapes that are a shell string in disguise. Returns a message telling the caller what to use.
pub fn validate(p: &CliParams) -> Result<(), String> {
    if p.batch.is_some() || p.task.is_some() {
        return Err("batch requests must use the MCP cli_run dispatcher".into());
    }
    match (&p.program, &p.script) {
        (Some(_), Some(_)) => return Err("give either `program` or `script`, not both".into()),
        (None, None) => return Err("give `program` (+ `args`) or `script` {language, code}".into()),
        _ => {}
    }
    if let Some(prog) = &p.program {
        if prog.trim().is_empty() {
            return Err("`program` is empty".into());
        }
        if prog.contains(char::is_whitespace) && !Path::new(prog).exists() {
            return Err(format!(
                "`program` must be just an executable, not a command line: {prog:?}. Put each argument in `args`."
            ));
        }
        let stem = Path::new(prog)
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if SHELLS.contains(&stem.as_str())
            && let Some(a) = p
                .args
                .iter()
                .find(|a| INLINE_FLAGS.contains(&a.to_ascii_lowercase().as_str()))
        {
            return Err(format!(
                "`{stem} {a} ...` is a shell string in disguise. Use `script` {{language, code}} so the code is passed as a file."
            ));
        }
    }
    if let Some(s) = &p.script {
        if interpreter(&s.language).is_none() {
            return Err(format!(
                "unknown script language {:?}; use python, node, powershell, bash or cmd",
                s.language
            ));
        }
        if s.code.trim().is_empty() {
            return Err("`script.code` is empty".into());
        }
    }
    if let Some(t) = p.timeout_s
        && t == 0
    {
        return Err("`timeout_s` must be at least 1".into());
    }
    Ok(())
}

/// (program, leading args, file extension) for a script language.
fn interpreter(lang: &str) -> Option<(&'static str, &'static [&'static str], &'static str)> {
    Some(match lang.to_ascii_lowercase().as_str() {
        "python" | "py" => ("python", &["-I", "-X", "utf8"], "py"),
        "node" | "js" => ("node", &[], "js"),
        "powershell" | "pwsh" | "ps1" => {
            ("pwsh", &["-NoProfile", "-NonInteractive", "-File"], "ps1")
        }
        "bash" | "sh" => ("bash", &[], "sh"),
        "cmd" | "bat" => ("cmd", &["/d", "/c"], "cmd"),
        _ => return None,
    })
}

/// Resolve `program` against PATH and PATHEXT (Windows) without a shell.
pub fn resolve(program: &str) -> Option<PathBuf> {
    let p = Path::new(program);
    let has_dir = p.components().count() > 1;
    let exts: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or(".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .map(|s| s.to_ascii_lowercase())
            .collect()
    } else {
        vec![]
    };
    let try_in = |dir: &Path| -> Option<PathBuf> {
        let base = dir.join(program);
        if base.is_file() && (!cfg!(windows) || base.extension().is_some()) {
            return Some(base);
        }
        for e in &exts {
            let cand = PathBuf::from(format!("{}{}", base.display(), e));
            if cand.is_file() {
                return Some(cand);
            }
        }
        None
    };
    if has_dir {
        return try_in(Path::new("."));
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|v| std::env::split_paths(&v).collect::<Vec<_>>())
        .find_map(|d| try_in(&d))
}

/// Quote one argument for display in a Windows/PowerShell-agnostic way (display only).
pub fn quote_display(a: &str) -> String {
    if !a.is_empty() && !a.contains(|c: char| c.is_whitespace() || "\"'&|<>()^;$`".contains(c)) {
        a.to_string()
    } else {
        format!("\"{}\"", a.replace('"', "\\\""))
    }
}

/// Keep head and tail of `s` within `max` characters.
pub fn clip(s: &str, max: usize) -> (String, bool) {
    let n = s.chars().count();
    if n <= max {
        return (s.to_string(), false);
    }
    const MARKER: &str = "\n…[output elided]…\n";
    let marker_len = MARKER.chars().count();
    if max <= marker_len {
        return (s.chars().take(max).collect(), true);
    }
    let kept = max - marker_len;
    let head = kept * 2 / 3;
    let tail = kept - head;
    let h: String = s.chars().take(head).collect();
    let t: String = s.chars().skip(n - tail).collect();
    (format!("{h}{MARKER}{t}"), true)
}

pub async fn run(p: CliParams) -> CliResult {
    run_captured(p, None).await
}

/// Execute once, preserving bounded raw output before returning previews.
/// Evidence must be permanent caller-owned storage; existing files are never overwritten.
pub async fn run_captured(p: CliParams, evidence_dir: Option<&Path>) -> CliResult {
    run_controlled(p, evidence_dir, None).await
}

/// Execute once with cooperative cancellation. The signal is observed by this
/// runner, never interpreted as permission to retry an interrupted operation.
pub async fn run_controlled(
    p: CliParams,
    evidence_dir: Option<&Path>,
    cancel_file: Option<&Path>,
) -> CliResult {
    run_with_budget(p, evidence_dir, cancel_file, ExecutionBudget::Bounded).await
}

/// Only admitted durable jobs may outlive ordinary command deadlines. Explicit
/// child limits still apply; observation never renews an execution deadline.
#[derive(Clone, Copy)]
pub(crate) enum ExecutionBudget {
    Bounded,
    Supervised(Option<tokio::time::Instant>),
}

/// Resolved top-level process identity, handed to the callback immediately before spawn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LaunchCommand {
    pub id: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub evidence_dir: PathBuf,
}
/// A required callback for enrolled execution. Ordinary cli_run remains unenrolled.
pub(crate) trait LaunchGate: Send + Sync {
    fn check(
        &self,
        child: LaunchCommand,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<crate::pipeline::context::Pin, String>>
                + Send
                + '_,
        >,
    >;
}

pub(crate) async fn run_with_budget(
    p: CliParams,
    evidence_dir: Option<&Path>,
    cancel_file: Option<&Path>,
    budget: ExecutionBudget,
) -> CliResult {
    run_guarded(p, evidence_dir, cancel_file, budget, None).await
}

pub(crate) async fn run_guarded(
    p: CliParams,
    evidence_dir: Option<&Path>,
    cancel_file: Option<&Path>,
    budget: ExecutionBudget,
    gate: Option<(&dyn LaunchGate, &str)>,
) -> CliResult {
    let t0 = Instant::now();
    if matches!(budget, ExecutionBudget::Supervised(_))
        && (evidence_dir.is_none() || cancel_file.is_none())
    {
        return CliResult::failed(
            "supervised execution requires durable job evidence and cancellation",
        );
    }
    if let Err(e) = validate(&p) {
        return CliResult::failed(e);
    }
    let max = p
        .max_output_chars
        .unwrap_or(DEFAULT_MAX_CHARS)
        .clamp(200, 400_000);
    let entered = tokio::time::Instant::now();
    let child_limit = p
        .timeout_s
        .map(|s| entered + Duration::from_secs(s.min(MAX_TIMEOUT_S)));
    let deadline = match budget {
        ExecutionBudget::Bounded => {
            Some(child_limit.unwrap_or(entered + Duration::from_secs(DEFAULT_TIMEOUT_S)))
        }
        ExecutionBudget::Supervised(outer_deadline) => match (outer_deadline, child_limit) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        },
    };
    let cwd = p.cwd.clone().map(PathBuf::from);
    let capture_paths = if let Some(dir) = evidence_dir {
        if let Err(error) = std::fs::create_dir_all(dir) {
            return CliResult::failed(format!("create output evidence: {error}"));
        }
        let mut paths = Vec::new();
        for name in ["stdout.txt", "stderr.txt"] {
            let path = dir.join(name);
            if let Err(error) = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                return CliResult::failed(format!("reserve output evidence: {error}"));
            }
            paths.push(path);
        }
        Some(paths)
    } else {
        None
    };
    if let Some(c) = &cwd
        && !c.is_dir()
    {
        return CliResult::failed(format!("cwd is not a directory: {}", c.display()));
    }

    // Build program + argv (script: write the code to a temp file first).
    let _tmp; // keeps the script file alive until the process exits
    let (prog_name, argv): (String, Vec<String>) = if let Some(s) = &p.script {
        let (prog, lead, ext) = interpreter(&s.language).expect("validated");
        let dir = match tempfile::Builder::new().prefix("kritic-cli-").tempdir() {
            Ok(d) => d,
            Err(e) => return CliResult::failed(format!("temp dir: {e}")),
        };
        let file = dir.path().join(format!("script.{ext}"));
        // UTF-8, no BOM; pwsh -File reads BOM-less UTF-8 correctly. CRLF is kept as given.
        if let Err(e) = std::fs::write(&file, s.code.as_bytes()) {
            return CliResult::failed(format!("write script: {e}"));
        }
        let mut a: Vec<String> = lead.iter().map(|x| x.to_string()).collect();
        a.push(file.display().to_string());
        a.extend(s.args.iter().cloned());
        _tmp = Some(dir);
        (prog.to_string(), a)
    } else {
        _tmp = None;
        (p.program.clone().unwrap(), p.args.clone())
    };
    let Some(resolved) = resolve(&prog_name) else {
        return CliResult::failed(format!("program not found on PATH: {prog_name}"));
    };
    let display = std::iter::once(quote_display(&resolved.display().to_string()))
        .chain(argv.iter().map(|a| quote_display(a)))
        .collect::<Vec<_>>()
        .join(" ");
    let mut res = CliResult::failed("");
    res.error = None;
    res.resolved_program = Some(resolved.display().to_string());
    res.argv = argv.clone();
    res.display = Some(display);
    res.cwd = cwd.as_ref().map(|c| c.display().to_string());
    res.dry_run = p.dry_run;
    res.evidence_dir = evidence_dir.map(|p| p.display().to_string());
    if p.dry_run {
        res.ok = true;
        return res;
    }

    let mut cmd = tokio::process::Command::new(&resolved);
    cmd.args(&argv)
        .stdin(if p.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(c) = &cwd {
        cmd.current_dir(c);
    }
    for (k, v) in &p.env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    cmd.creation_flags(
        0x0800_0000
            | if cancel_file.is_some() {
                0x0000_0004
            } else {
                0
            },
    ); // suspend only contained jobs
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.as_std_mut().process_group(0);
    }
    if cancel_file.is_some_and(Path::exists) {
        res.error = Some("cancelled before process start; command not executed".into());
        return res;
    }
    if deadline.is_some_and(|limit| tokio::time::Instant::now() >= limit) {
        res.timed_out = true;
        res.error =
            Some("execution deadline elapsed before process start; command not executed".into());
        res.duration_ms = t0.elapsed().as_millis() as u64;
        return res;
    }
    if let Some((gate, id)) = gate {
        let child = match (cwd.as_ref(), evidence_dir) {
            (Some(cwd), Some(dir)) => LaunchCommand {
                id: id.into(),
                program: resolved.clone(),
                args: argv,
                cwd: cwd.clone(),
                evidence_dir: dir.to_path_buf(),
            },
            _ => return CliResult::failed("required launch callback lacks exact cwd/evidence"),
        };
        match gate.check(child).await {
            Ok(pin) => res.launch_gate = Some(pin),
            Err(error) => {
                res.error = Some(format!(
                    "command_gate_denied: {error}; command not executed"
                ));
                return res;
            }
        }
        // Gate adapters can take time. A cancellation/deadline arriving during
        // admission must still prevent the actual process from starting.
        if cancel_file.is_some_and(Path::exists)
            || deadline.is_some_and(|limit| tokio::time::Instant::now() >= limit)
        {
            res.error =
                Some("cancelled or deadline elapsed during gate; command not executed".into());
            return res;
        }
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            res.error = Some(format!("failed to start {}: {e}", resolved.display()));
            res.duration_ms = t0.elapsed().as_millis() as u64;
            return res;
        }
    };
    res.process_started = true;
    let mut owned = match cancel_file
        .map(|_| process::OwnedProcess::attach(&child, deadline))
        .transpose()
    {
        Ok(owned) => owned,
        Err(error) => {
            let _ = child.kill().await;
            res.timed_out = error.kind() == std::io::ErrorKind::TimedOut;
            res.error = Some(format!(
                "owned process admission failed before execution: {error}"
            ));
            return res;
        }
    };
    if let Some(dir) = evidence_dir {
        let record = serde_json::json!({"pid":child.id(),"program":resolved,"args":res.argv,"cwd":res.cwd,"launch_gate":res.launch_gate});
        if let Err(error) = persist_start(&mut child, owned.as_mut(), dir, &record).await {
            res.outcome_unknown = true;
            res.capture_complete = false;
            res.error = Some(error);
            return res;
        }
    }
    if let (Some(text), Some(mut si)) = (p.stdin.clone(), child.stdin.take()) {
        tokio::spawn(async move {
            let _ = si.write_all(text.as_bytes()).await;
            let _ = si.shutdown().await;
        });
    }
    let mut so = child.stdout.take().expect("piped");
    let mut se = child.stderr.take().expect("piped");
    let out_path = capture_paths.as_ref().map(|p| p[0].clone());
    let err_path = capture_paths.as_ref().map(|p| p[1].clone());
    let mut out_task = CaptureTask(tokio::spawn(async move {
        capture_stream(&mut so, out_path, max).await
    }));
    let mut err_task = CaptureTask(tokio::spawn(async move {
        capture_stream(&mut se, err_path, max).await
    }));
    let waited = {
        let root_wait = async {
            match owned.as_mut() {
                Some(owned) => owned.wait_root(&mut child).await,
                None => child.wait().await.map(Some),
            }
        };
        let wait = async {
            match deadline {
                Some(limit) => tokio::time::timeout_at(limit, root_wait)
                    .await
                    .map_err(|_| ()),
                None => Ok(root_wait.await),
            }
        };
        tokio::select! {
            result = wait => Some(result),
            () = cancellation(cancel_file) => None,
        }
    };
    match waited {
        Some(Ok(Ok(status))) => res.exit_code = status.and_then(|s| s.code()),
        Some(Ok(Err(e))) => res.error = Some(format!("wait failed: {e}")),
        None => {
            if let Some(owned) = &mut owned {
                let _ = owned.stop();
            } else {
                kill_tree(&mut child).await;
            }
            res.error = Some("cancelled; owned process cleanup attempted; side effects may have occurred; do not replay".into());
        }
        Some(Err(_)) => {
            res.timed_out = true;
            if let Some(owned) = &mut owned {
                let _ = owned.stop();
            } else {
                kill_tree(&mut child).await;
            }
            res.error = Some("timed out at execution deadline; process cleanup attempted; inspect external effects before any replay".into());
        }
    }
    let capture = async {
        tokio::join!(
            collect_capture(&mut out_task.0),
            collect_capture(&mut err_task.0)
        )
    };
    tokio::pin!(capture);
    let ((so_s, out_complete), (se_s, err_complete)) = tokio::select! {
        result=&mut capture=>result,
        ()=cancellation(cancel_file)=> {
            let cleanup=owned.as_mut().and_then(|owned|owned.stop().err()).map(|e|format!("; cleanup failed: {e}")).unwrap_or_default();
            if res.error.is_none(){res.error=Some(format!("cancelled during output capture; do not replay{cleanup}"));}
            capture.await
        }
    };
    if let Some(owned) = &mut owned
        && let Err(error) = owned.stop()
    {
        res.error = Some(format!(
            "owned descendant cleanup failed: {error}; do not replay"
        ));
    }
    match tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
        Ok(Ok(status)) if !res.timed_out && res.error.is_none() => res.exit_code = status.code(),
        Ok(Err(error)) => res.error = Some(format!("final process reap failed: {error}")),
        Err(_) => {
            res.error = Some(
                "owned process did not reap after cleanup; external outcome unknown; do not replay"
                    .into(),
            )
        }
        _ => {}
    }
    res.capture_complete = out_complete && err_complete;
    if !res.capture_complete {
        let detail = "output capture incomplete (read/write failure, inherited pipe timeout, or 16 MiB stream limit); inspect retained evidence; do not rerun a mutation to recover output";
        res.error = Some(match res.error {
            Some(error) => format!("{error}; {detail}"),
            None => detail.into(),
        });
    }
    (res.stdout, res.stdout_truncated) = clip(&so_s, max);
    (res.stderr, res.stderr_truncated) = clip(&se_s, max);
    res.ok = res.error.is_none();
    res.duration_ms = t0.elapsed().as_millis() as u64;
    res
}

/// Containment is attached before this fallible write. On evidence failure the
/// entire owned tree is stopped while its identity is still reserved, then reaped.
async fn persist_start(
    child: &mut tokio::process::Child,
    owned: Option<&mut process::OwnedProcess>,
    dir: &Path,
    record: &serde_json::Value,
) -> Result<(), String> {
    if let Err(error) = crate::jobs::store::atomic_json(&dir.join("process-started.json"), record) {
        let cleanup = match owned {
            Some(owned) => owned.stop().err().map(|e| e.to_string()),
            None => {
                kill_tree(child).await;
                None
            }
        };
        let reap = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        return Err(format!(
            "spawn receipt failed after process creation: {error}; owned cleanup={cleanup:?}, reap={reap:?}; effects may have occurred; never replay"
        ));
    }
    Ok(())
}

async fn cancellation(path: Option<&Path>) {
    let Some(path) = path else {
        std::future::pending::<()>().await;
        return;
    };
    while !path.exists() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

struct CaptureTask(tokio::task::JoinHandle<(String, bool)>);

impl Drop for CaptureTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn collect_capture(task: &mut tokio::task::JoinHandle<(String, bool)>) -> (String, bool) {
    match tokio::time::timeout(Duration::from_secs(2), &mut *task).await {
        Ok(Ok(result)) => result,
        _ => {
            task.abort();
            (String::new(), false)
        }
    }
}

async fn capture_stream(
    reader: &mut (impl tokio::io::AsyncRead + Unpin),
    path: Option<PathBuf>,
    preview: usize,
) -> (String, bool) {
    const LIMIT: usize = 16 * 1024 * 1024;
    let mut file = match path {
        Some(path) => match tokio::fs::OpenOptions::new().write(true).open(path).await {
            Ok(file) => Some(file),
            Err(_) => return (String::new(), false),
        },
        None => None,
    };
    let keep = preview.saturating_mul(4).min(1_600_000);
    let mut head = Vec::new();
    let mut tail = std::collections::VecDeque::new();
    let mut buffer = [0_u8; 8192];
    let mut total = 0_usize;
    let mut complete = true;
    loop {
        let n = match reader.read(&mut buffer).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => {
                complete = false;
                break;
            }
        };
        let saved = n.min(LIMIT.saturating_sub(total));
        if let Some(file) = &mut file
            && file.write_all(&buffer[..saved]).await.is_err()
        {
            complete = false;
        }
        total = total.saturating_add(n);
        if total > LIMIT {
            complete = false;
        }
        let take = n.min(keep.saturating_sub(head.len()));
        head.extend_from_slice(&buffer[..take]);
        for &byte in &buffer[take..n] {
            tail.push_back(byte);
            if tail.len() > keep {
                tail.pop_front();
            }
        }
    }
    if let Some(file) = &mut file
        && file.flush().await.is_err()
    {
        complete = false;
    }
    if total > head.len() + tail.len() {
        head.extend_from_slice(b"\n...[output elided; inspect evidence]...\n");
    }
    head.extend(tail);
    (String::from_utf8_lossy(&head).into_owned(), complete)
}

// Legacy CLI callers can intentionally launch a managed service. Only timeout
// cleanup applies there; durable jobs use the stronger lifetime-owned guard.
async fn kill_tree(child: &mut tokio::process::Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id().and_then(|p| i32::try_from(p).ok()) {
        // SAFETY: the still-unreaped child was started as this group's leader.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut command = tokio::process::Command::new("taskkill");
        command
            .creation_flags(0x0800_0000)
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = tokio::time::timeout(Duration::from_secs(2), command.status()).await;
    }
    let _ = child.kill().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn spawn_receipt_write_failure_stops_already_running_owned_descendants() {
        let root = tempfile::tempdir().unwrap();
        let ready = root.path().join("descendant-ready");
        let survived = root.path().join("descendant-survived");
        let program = resolve(if cfg!(windows) { "python" } else { "python3" }).unwrap();
        let descendant = format!(
            "import time;from pathlib import Path;Path({:?}).write_text('ready');time.sleep(1);Path({:?}).write_text('survived')",
            ready.display().to_string(),
            survived.display().to_string()
        );
        let code = format!(
            "import subprocess,sys,time;subprocess.Popen([sys.executable,'-c',{:?}],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0));time.sleep(10)",
            descendant
        );
        let mut command = tokio::process::Command::new(program);
        command
            .args(["-c", &code])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000 | 0x0000_0004);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.as_std_mut().process_group(0);
        }
        let mut child = command.spawn().unwrap();
        let mut owned = process::OwnedProcess::attach(&child, None).unwrap();
        for _ in 0..100 {
            if ready.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            ready.exists(),
            "prove descendant running before injected receipt failure"
        );
        std::fs::create_dir(root.path().join("process-started.json")).unwrap();
        let record = serde_json::json!({"pid":child.id()});
        let error = persist_start(&mut child, Some(&mut owned), root.path(), &record)
            .await
            .unwrap_err();
        assert!(error.contains("spawn receipt failed after process creation"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(
            !survived.exists(),
            "owned descendant escaped receipt-failure cleanup"
        );
    }

    fn prog(p: &str, a: &[&str]) -> CliParams {
        CliParams {
            program: Some(p.into()),
            args: a.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn rejects_shell_strings_and_ambiguous_shapes() {
        assert!(validate(&prog("bash", &["-c", "echo hi"])).is_err());
        assert!(validate(&prog("pwsh", &["-Command", "ls"])).is_err());
        assert!(validate(&prog("cmd.exe", &["/c", "dir"])).is_err());
        assert!(validate(&prog("git status", &[])).is_err());
        assert!(validate(&CliParams::default()).is_err());
        let both = CliParams {
            script: Some(Script {
                language: "python".into(),
                code: "1".into(),
                args: vec![],
            }),
            ..prog("git", &[])
        };
        assert!(validate(&both).is_err());
        assert!(validate(&prog("git", &["status"])).is_ok());
        let bad_lang = CliParams {
            script: Some(Script {
                language: "perl".into(),
                code: "1".into(),
                args: vec![],
            }),
            ..Default::default()
        };
        assert!(validate(&bad_lang).is_err());
    }

    #[test]
    fn clip_keeps_head_and_tail() {
        let s = "a".repeat(100) + &"b".repeat(100);
        let (c, t) = clip(&s, 60);
        assert!(t && c.starts_with("aaaa") && c.ends_with("bbbb") && c.contains("elided"));
        assert_eq!(clip("short", 60), ("short".to_string(), false));
        for max in 0..80 {
            assert!(clip(&"é".repeat(100), max).0.chars().count() <= max);
        }
    }

    #[tokio::test]
    async fn raw_capture_is_bounded_persistent_and_does_not_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let params = CliParams {
            max_output_chars: Some(200),
            ..prog(
                "python",
                &[
                    "-c",
                    "import sys;sys.stdout.buffer.write(b'x'*(16*1024*1024+1))",
                ],
            )
        };
        let result = run_captured(params, Some(dir.path())).await;
        assert!(!result.ok && !result.capture_complete);
        assert!(
            result
                .error
                .as_deref()
                .unwrap()
                .contains("capture incomplete")
        );
        assert_eq!(
            std::fs::metadata(dir.path().join("stdout.txt"))
                .unwrap()
                .len(),
            16 * 1024 * 1024
        );
        assert!(result.stdout.chars().count() <= 200);
        let before = std::fs::read(dir.path().join("stderr.txt")).unwrap();
        let refused = run_captured(
            prog("python", &["-c", "raise Exception('must not run')"]),
            Some(dir.path()),
        )
        .await;
        assert!(
            !refused.ok
                && refused
                    .error
                    .as_deref()
                    .unwrap()
                    .contains("reserve output evidence")
        );
        assert_eq!(
            std::fs::read(dir.path().join("stderr.txt")).unwrap(),
            before
        );
    }

    #[test]
    fn quoting_is_display_only() {
        assert_eq!(quote_display("plain"), "plain");
        assert_eq!(quote_display("a b"), "\"a b\"");
        assert_eq!(quote_display(""), "\"\"");
    }

    #[tokio::test]
    async fn dry_run_resolves_without_running() {
        let r = run(CliParams {
            dry_run: true,
            ..prog("git", &["--version"])
        })
        .await;
        assert!(
            r.ok && r.dry_run && r.exit_code.is_none() && r.display.unwrap().contains("--version")
        );
    }

    #[tokio::test]
    async fn unknown_program_is_an_error_not_a_panic() {
        let r = run(prog("definitely-not-a-real-program-xyz", &[])).await;
        assert!(!r.ok && r.error.unwrap().contains("not found"));
    }

    #[tokio::test]
    async fn awkward_args_and_stdin_arrive_verbatim() {
        // quotes, $, backticks, %VAR%, newlines, unicode: none may be interpreted
        let nasty = "it's \"q\" $HOME `x` %PATH% \n line2 é✓";
        let code = "import sys\nsys.stdout.buffer.write(sys.argv[1].encode('utf8') + b'|' + sys.stdin.buffer.read())";
        let r = run(CliParams {
            script: Some(Script {
                language: "python".into(),
                code: code.into(),
                args: vec![nasty.into()],
            }),
            stdin: Some("<<EOF\nnot a heredoc\nEOF".into()),
            ..Default::default()
        })
        .await;
        assert!(r.ok, "{:?}", r.error);
        assert_eq!(r.exit_code, Some(0));
        assert_eq!(r.stdout, format!("{nasty}|<<EOF\nnot a heredoc\nEOF"));
    }

    #[tokio::test]
    async fn nonzero_exit_is_reported_not_an_error() {
        let r = run(CliParams {
            script: Some(Script {
                language: "python".into(),
                code: "import sys;sys.stderr.write('boom');sys.exit(3)".into(),
                args: vec![],
            }),
            ..Default::default()
        })
        .await;
        assert!(r.ok && r.exit_code == Some(3) && r.stderr == "boom");
    }

    #[tokio::test]
    async fn timeout_kills_and_reports() {
        let r = run(CliParams {
            script: Some(Script {
                language: "python".into(),
                code: "import time;time.sleep(30)".into(),
                args: vec![],
            }),
            timeout_s: Some(1),
            ..Default::default()
        })
        .await;
        assert!(!r.ok && r.timed_out && r.duration_ms < 15_000);
    }

    #[tokio::test]
    async fn cwd_and_env_apply() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = BTreeMap::new();
        env.insert("KRITIC_CLI_T".to_string(), "v 1".to_string());
        let r = run(CliParams {
            script: Some(Script {
                language: "python".into(),
                code: "import os;print(os.getcwd());print(os.environ['KRITIC_CLI_T'])".into(),
                args: vec![],
            }),
            cwd: Some(dir.path().display().to_string()),
            env,
            ..Default::default()
        })
        .await;
        assert!(r.ok);
        let mut lines = r.stdout.lines();
        let got = std::fs::canonicalize(lines.next().unwrap()).unwrap();
        assert_eq!(got, std::fs::canonicalize(dir.path()).unwrap());
        assert_eq!(lines.next(), Some("v 1"));
    }

    #[tokio::test]
    async fn bad_cwd_is_rejected() {
        let r = run(CliParams {
            cwd: Some("Z:/no/such/dir".into()),
            ..prog("git", &["--version"])
        })
        .await;
        assert!(!r.ok && r.error.unwrap().contains("cwd"));
    }
}
