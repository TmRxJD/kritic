//! Bounded command orchestration: execute independent work once and project saved evidence.
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clirun::{CliParams, CliResult};
use crate::config::Config;

fn one() -> usize {
    1
}
fn budget() -> usize {
    4000
}
fn timeout() -> u64 {
    120
}

#[derive(Debug, Default, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Projection {
    /// Keep only lines containing this literal. Both stdout and stderr are preserved on disk.
    pub contains: Option<String>,
    /// Select one value from JSON stdout (RFC 6901). Failure remains explicit, not an empty success.
    pub json_pointer: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub timeout_s: Option<u64>,
    /// Earlier command IDs. Failed prerequisites skip this command; no command is retried.
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub output: Projection,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchParams {
    #[serde(default)]
    pub schema: bool,
    #[serde(default)]
    pub commands: Vec<Command>,
    /// Default 1; explicitly request 2-4 only for independent work with sufficient resources.
    #[serde(default = "one")]
    pub concurrency: usize,
    /// Shared deadline (1-600 seconds). Zero is reserved for explicitly supervised
    /// job_run plans; ordinary cli_run batches reject it.
    #[serde(default = "timeout")]
    pub timeout_s: u64,
    /// Shared stdout/stderr preview budget across the entire batch (200-16000).
    #[serde(default = "budget")]
    pub max_output_chars: usize,
    #[serde(default)]
    pub stop_on_error: bool,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub id: String,
    pub status: &'static str,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub output_truncated: bool,
    pub error: Option<String>,
    pub evidence_dir: Option<String>,
    pub capture_complete: bool,
    pub duration_ms: u64,
    pub process_started: bool,
    pub outcome_unknown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_gate: Option<crate::pipeline::context::Pin>,
}

fn parameters(command: &Command, dry_run: bool) -> CliParams {
    CliParams {
        program: Some(command.program.clone()),
        args: command.args.clone(),
        cwd: command.cwd.clone(),
        timeout_s: command.timeout_s,
        dry_run,
        max_output_chars: Some(200),
        ..Default::default()
    }
}

pub(crate) fn validate(params: &BatchParams) -> Result<(), String> {
    if !(1..=16).contains(&params.commands.len()) {
        return Err("batch requires 1-16 commands".into());
    }
    if !(1..=4).contains(&params.concurrency) {
        return Err("concurrency must be 1-4; parallelism is explicit".into());
    }
    if !(1..=600).contains(&params.timeout_s) {
        return Err("batch timeout_s must be 1-600".into());
    }
    if !(200..=16000).contains(&params.max_output_chars) {
        return Err("batch max_output_chars must be 200-16000".into());
    }
    let mut seen = BTreeSet::new();
    for command in &params.commands {
        if command.id.is_empty()
            || command.id.len() > 64
            || !command
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
            || seen.contains(&command.id)
        {
            return Err("command IDs must be unique ASCII letters/digits/_/- (1-64 bytes)".into());
        }
        if command.depends_on.len() > 16 || command.depends_on.iter().any(|id| !seen.contains(id)) {
            return Err(format!(
                "{}: dependencies must name earlier commands",
                command.id
            ));
        }
        if command.args.len() > 256
            || command.args.iter().map(String::len).sum::<usize>() > 128 * 1024
        {
            return Err("command arguments exceed batch limits".into());
        }
        crate::clirun::validate(&parameters(command, params.dry_run))?;
        if crate::clirun::resolve(&command.program).is_none() {
            return Err(format!(
                "{}: program not found: {}",
                command.id, command.program
            ));
        }
        if let Some(cwd) = &command.cwd
            && !Path::new(cwd).is_dir()
        {
            return Err(format!("{}: cwd is not a directory", command.id));
        }
        if command
            .timeout_s
            .is_some_and(|v| v > crate::clirun::MAX_TIMEOUT_S)
        {
            return Err("batch command timeout exceeds 600 seconds".into());
        }
        if command.output.contains.is_some() && command.output.json_pointer.is_some() {
            return Err("choose contains or json_pointer, not both".into());
        }
        if command
            .output
            .contains
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 256)
        {
            return Err("contains must be a nonempty literal of at most 256 bytes".into());
        }
        if let Some(pointer) = &command.output.json_pointer
            && (pointer.len() > 512 || (!pointer.is_empty() && !pointer.starts_with('/')))
        {
            return Err("json_pointer must be an RFC6901 pointer of at most 512 bytes".into());
        }
        seen.insert(command.id.clone());
    }
    Ok(())
}

pub(crate) fn validate_supervised(params: &BatchParams) -> Result<(), String> {
    if params.timeout_s != 0 {
        return Err("supervised jobs require batch.timeout_s=0; use supervision.max_runtime_s for an explicit execution ceiling".into());
    }
    let mut bounded_shape = params.clone();
    bounded_shape.timeout_s = timeout();
    validate(&bounded_shape)
}

fn project(
    path: &Path,
    projection: &Projection,
    chars: usize,
    stdout: bool,
) -> Result<(String, bool), String> {
    // The runner has a hard 16 MiB per-stream capture limit; keep projection reads bounded too.
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| format!("open saved output: {e}"))?
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("read saved output: {e}"))?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("saved output exceeds projection limit".into());
    }
    let text = String::from_utf8_lossy(&bytes);
    if !stdout {
        return Ok(crate::clirun::clip(&text, chars));
    }
    let selected = if let Some(pointer) = &projection.json_pointer {
        let value: Value =
            serde_json::from_str(&text).map_err(|e| format!("stdout is not JSON: {e}"))?;
        serde_json::to_string(
            value
                .pointer(pointer)
                .ok_or_else(|| format!("JSON pointer not found: {pointer}"))?,
        )
        .map_err(|e| e.to_string())?
    } else if let Some(needle) = &projection.contains {
        text.lines()
            .filter(|line| line.contains(needle))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        text.into_owned()
    };
    Ok(crate::clirun::clip(&selected, chars))
}

async fn execute(
    command: Command,
    dir: PathBuf,
    dry_run: bool,
    chars: usize,
    cancel: Option<PathBuf>,
    budget: crate::clirun::ExecutionBudget,
    gate: Option<Arc<dyn crate::clirun::LaunchGate>>,
) -> Item {
    let mut params = parameters(&command, dry_run);
    if matches!(budget, crate::clirun::ExecutionBudget::Supervised(_)) {
        params.env.insert(
            "KRITIC_PROGRESS_FILE".into(),
            dir.join("work-progress.json").display().to_string(),
        );
    }
    let result = crate::clirun::run_guarded(
        params,
        Some(&dir),
        cancel.as_deref(),
        budget,
        gate.as_deref().map(|g| (g, command.id.as_str())),
    )
    .await;
    item(command, &dir, result, chars, dry_run)
}

fn item(command: Command, dir: &Path, result: CliResult, chars: usize, dry_run: bool) -> Item {
    let mut item = Item {
        id: command.id,
        status: if dry_run && result.ok {
            "dry_run"
        } else if result.ok && result.exit_code == Some(0) {
            "succeeded"
        } else {
            "failed"
        },
        exit_code: result.exit_code,
        timed_out: result.timed_out,
        stdout: result.stdout,
        stderr: result.stderr,
        output_truncated: result.stdout_truncated || result.stderr_truncated,
        error: result.error,
        evidence_dir: result.evidence_dir,
        capture_complete: result.capture_complete,
        duration_ms: result.duration_ms,
        process_started: result.process_started,
        outcome_unknown: result.outcome_unknown,
        launch_gate: result.launch_gate,
    };
    if !dry_run && item.evidence_dir.is_some() {
        for (name, output, is_stdout) in [
            ("stdout.txt", &mut item.stdout, true),
            ("stderr.txt", &mut item.stderr, false),
        ] {
            match project(&dir.join(name), &command.output, chars, is_stdout) {
                Ok((selected, truncated)) => {
                    *output = selected;
                    item.output_truncated |= truncated;
                }
                Err(error) => {
                    item.status = "failed";
                    item.error = Some(match item.error {
                        Some(prior) => format!("{prior}; {error}"),
                        None => error,
                    });
                }
            }
        }
    }
    // Failed selectors still obey the shared budget; never leak the runner's
    // larger fallback previews back into model context.
    for output in [&mut item.stdout, &mut item.stderr] {
        let (preview, truncated) = crate::clirun::clip(output, chars);
        *output = preview;
        item.output_truncated |= truncated;
    }
    item
}

fn skipped(command: &Command, reason: &str) -> Item {
    Item {
        id: command.id.clone(),
        status: "skipped",
        exit_code: None,
        timed_out: false,
        stdout: String::new(),
        stderr: String::new(),
        output_truncated: false,
        error: Some(reason.into()),
        evidence_dir: None,
        capture_complete: false,
        duration_ms: 0,
        process_started: false,
        outcome_unknown: false,
        launch_gate: None,
    }
}

fn save(path: &Path, items: &[Option<Item>]) -> Result<(), String> {
    let pending = path.with_extension("pending");
    std::fs::write(
        &pending,
        serde_json::to_vec_pretty(items).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    // Windows rename does not replace an existing file. Keep each checkpoint rather
    // than deleting the previous evidence before a replacement is durable.
    let checkpoint = path.with_file_name(format!(
        "checkpoint-{}.json",
        items.iter().flatten().count()
    ));
    std::fs::rename(pending, checkpoint).map_err(|e| e.to_string())
}

/// No retries, implicit parallelism, model calls, or claims about opaque host tools.
pub async fn run(cfg: &Config, value: Value) -> Result<Value, String> {
    run_controlled(cfg, value, None, None).await
}

/// The durable job worker supplies its permanent evidence directory and cancel signal.
pub(crate) async fn run_controlled(
    cfg: &Config,
    value: Value,
    dir: Option<PathBuf>,
    cancel: Option<PathBuf>,
) -> Result<Value, String> {
    run_execution(cfg, value, dir, cancel, None, None).await
}

pub(crate) async fn run_supervised(
    cfg: &Config,
    value: Value,
    dir: PathBuf,
    cancel: PathBuf,
    policy: &crate::jobs::Supervision,
) -> Result<Value, String> {
    run_execution(cfg, value, Some(dir), Some(cancel), Some(policy), None).await
}

/// Governed callers cannot silently fall back to ordinary batch execution.
pub(crate) async fn run_governed(
    cfg: &Config,
    value: Value,
    dir: PathBuf,
    cancel: PathBuf,
    supervision: Option<&crate::jobs::Supervision>,
    gate: Option<Arc<dyn crate::clirun::LaunchGate>>,
) -> Result<Value, String> {
    let gate =
        gate.ok_or("required per-command launch callback unavailable; no commands started")?;
    run_execution(cfg, value, Some(dir), Some(cancel), supervision, Some(gate)).await
}

async fn run_execution(
    cfg: &Config,
    value: Value,
    dir: Option<PathBuf>,
    cancel: Option<PathBuf>,
    supervision: Option<&crate::jobs::Supervision>,
    gate: Option<Arc<dyn crate::clirun::LaunchGate>>,
) -> Result<Value, String> {
    let params: BatchParams =
        serde_json::from_value(value).map_err(|e| format!("invalid cli_run batch: {e}"))?;
    if params.schema {
        if !params.commands.is_empty() {
            return Err("schema lookup cannot execute commands".into());
        }
        return Ok(
            json!({"tool":"cli_run","argument":"batch","input_schema":schemars::schema_for!(BatchParams),
            "contract":"Declare scopes/permissions for every child. Commands run once. Explicit concurrency only; failed dependencies skip. Full captured streams are saved; projections are not complete evidence. No host-native calls are intercepted."}),
        );
    }
    if supervision.is_some() {
        validate_supervised(&params)?;
    } else {
        validate(&params)?;
    }
    // One clock covers durable launch writes, scheduling and child setup.
    let start = tokio::time::Instant::now();
    let deadline = supervision
        .map_or(Some(params.timeout_s), |policy| policy.max_runtime_s)
        .map(|seconds| start + std::time::Duration::from_secs(seconds));
    let dir = dir.unwrap_or_else(|| crate::vision::run_dir(cfg, "cli_batch"));
    std::fs::create_dir_all(&dir).map_err(|e| format!("reserve batch evidence: {e}"))?;
    std::fs::write(
        dir.join("request.json"),
        serde_json::to_vec_pretty(&params).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("save batch request before execution: {e}"))?;
    let mut items: Vec<Option<Item>> = (0..params.commands.len()).map(|_| None).collect();
    let mut launched = BTreeSet::new();
    let mut jobs = tokio::task::JoinSet::new();
    let chars = params.max_output_chars / (params.commands.len() * 2);
    let mut failed = false;
    let mut orchestration_error: Option<String> = None;
    while items.iter().any(Option::is_none) {
        for (index, command) in params.commands.iter().enumerate() {
            if items[index].is_some() || launched.contains(&index) {
                continue;
            }
            if cancel.as_deref().is_some_and(Path::exists) {
                items[index] = Some(skipped(command, "cancelled; command not executed"));
                continue;
            }
            if orchestration_error.is_some() {
                items[index] = Some(skipped(
                    command,
                    "orchestration error; command not executed",
                ));
                continue;
            }
            let remaining =
                deadline.map(|limit| limit.saturating_duration_since(tokio::time::Instant::now()));
            if remaining.is_some_and(|limit| limit.is_zero()) {
                items[index] = Some(skipped(
                    command,
                    "batch execution deadline reached; command not executed",
                ));
                continue;
            }
            let dependencies: Vec<usize> = command
                .depends_on
                .iter()
                .map(|id| {
                    params
                        .commands
                        .iter()
                        .position(|c| c.id == *id)
                        .expect("validated earlier dependency")
                })
                .collect();
            if dependencies.iter().any(|&i| {
                items[i]
                    .as_ref()
                    .is_some_and(|r| !matches!(r.status, "succeeded" | "dry_run"))
            }) || (failed && params.stop_on_error)
            {
                items[index] = Some(skipped(
                    command,
                    "failed prerequisite or stop_on_error; command not executed",
                ));
                continue;
            }
            if jobs.len() >= params.concurrency || dependencies.iter().any(|&i| items[i].is_none())
            {
                continue;
            }
            let mut command = command.clone();
            let budget = if supervision.is_some() {
                crate::clirun::ExecutionBudget::Supervised(deadline)
            } else {
                command.timeout_s = Some(
                    command
                        .timeout_s
                        .unwrap_or(crate::clirun::DEFAULT_TIMEOUT_S)
                        .min(remaining.map_or(0, |limit| limit.as_secs().max(1))),
                );
                crate::clirun::ExecutionBudget::Bounded
            };
            let child_dir = dir.join(&command.id);
            let dry_run = params.dry_run;
            launched.insert(index);
            // Record actual scheduling before starting an external operation.
            if let Err(error) =
                crate::jobs::store::atomic_json(&dir.join("launches.json"), &launched)
            {
                orchestration_error = Some(format!(
                    "launch journal failed: {error}; no further commands admitted"
                ));
                items[index] = Some(skipped(
                    &command,
                    "launch journal failed; command not executed",
                ));
                continue;
            }
            let signal = cancel.clone();
            let gate = gate.clone();
            jobs.spawn(async move {
                (
                    index,
                    execute(command, child_dir, dry_run, chars, signal, budget, gate).await,
                )
            });
        }
        if jobs.is_empty() {
            break;
        }
        let Some(joined) = jobs.join_next().await else {
            break;
        };
        let (index, result) = match joined {
            Ok(value) => value,
            Err(error) => {
                orchestration_error.get_or_insert_with(|| {
                    format!(
                        "batch worker failed: {error}; inspect {}; do not retry mutations",
                        dir.display()
                    )
                });
                continue;
            }
        };
        failed |= result.status == "failed";
        items[index] = Some(result);
        if let Err(error) = save(&dir.join("results.json"), &items) {
            // Stop scheduling, but drain already-started work. Returning here
            // would drop JoinSet and abort concurrent mutations mid-execution.
            orchestration_error.get_or_insert_with(|| {
                format!(
                    "batch checkpoint failed: {error}; inspect {}; do not rerun commands",
                    dir.display()
                )
            });
        }
    }
    let complete = items.iter().all(Option::is_some);
    let success = orchestration_error.is_none()
        && complete
        && items
            .iter()
            .flatten()
            .all(|i| matches!(i.status, "succeeded" | "dry_run"));
    let returned = items
        .iter()
        .flatten()
        .map(|i| i.stdout.chars().count() + i.stderr.chars().count())
        .sum::<usize>();
    let mut final_file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join("results.json"))
        .map_err(|e| format!("reserve final evidence: {e}; inspect {}", dir.display()))?;
    serde_json::to_writer_pretty(&mut final_file, &items).map_err(|e| {
        format!(
            "save final evidence: {e}; inspect {}; do not rerun mutations",
            dir.display()
        )
    })?;
    Ok(
        json!({"tool":"cli_run","mode":"batch","success":success,"complete":complete,"commands":items,"evidence_dir":dir,
        "returned_output_chars":returned,"output_budget_chars":params.max_output_chars,"orchestration_error":orchestration_error,
        "note":"Inspect retained streams for full evidence. Never rerun a mutation to recover output; no automatic retry was performed.","approval":null}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(dir: &Path) -> Config {
        let mut cfg = Config::load();
        cfg.runs_dir = dir.to_path_buf();
        cfg
    }
    fn python(id: &str, code: &str) -> Value {
        json!({"id":id,"program":"python","args":["-c",code]})
    }

    #[tokio::test]
    async fn governed_batch_refuses_missing_callback_before_any_effect() {
        let root = tempfile::tempdir().unwrap();
        let error = run_governed(
            &cfg(root.path()),
            json!({"commands":[python("never", "raise Exception('must not launch')")]}),
            root.path().join("batch"),
            root.path().join("cancel.json"),
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(error.contains("required per-command launch callback unavailable"));
        assert!(!root.path().join("batch").exists());
    }

    #[tokio::test]
    async fn batches_once_projects_json_and_retains_full_streams() {
        let root = tempfile::tempdir().unwrap();
        let counter = root.path().join("counter.txt");
        let code = format!(
            "from pathlib import Path; p=Path({:?}); p.write_text(p.read_text()+'x' if p.exists() else 'x'); print('{{\"keep\":42,\"noise\":\"'+ 'x'*8000 +'\"}}')",
            counter.display().to_string()
        );
        let mut command = python("inspect", &code);
        command["output"] = json!({"json_pointer":"/keep"});
        let value = run(
            &cfg(root.path()),
            json!({"commands":[command],"max_output_chars":200}),
        )
        .await
        .unwrap();
        assert_eq!(value["success"], true);
        assert_eq!(value["commands"][0]["stdout"], "42");
        assert_eq!(std::fs::read_to_string(counter).unwrap(), "x");
        let evidence = Path::new(value["commands"][0]["evidence_dir"].as_str().unwrap());
        assert!(
            std::fs::metadata(evidence.join("stdout.txt"))
                .unwrap()
                .len()
                > 8000
        );
        let saved: Value = serde_json::from_slice(
            &std::fs::read(Path::new(value["evidence_dir"].as_str().unwrap()).join("results.json"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(saved[0]["status"], "succeeded");
    }

    #[tokio::test]
    async fn failure_skips_only_dependencies_and_preserves_order_and_stderr() {
        let root = tempfile::tempdir().unwrap();
        let mut dependent = python("dependent", "raise Exception('must not run')");
        dependent["depends_on"] = json!(["failed"]);
        let result=run(&cfg(root.path()),json!({"commands":[python("failed","import sys; print('exact failure',file=sys.stderr);sys.exit(7)"),dependent,python("independent","print('still ran')")],"concurrency":2})).await.unwrap();
        assert_eq!(result["success"], false);
        assert_eq!(result["complete"], true);
        assert_eq!(result["commands"][0]["exit_code"], 7);
        assert!(
            result["commands"][0]["stderr"]
                .as_str()
                .unwrap()
                .contains("exact failure")
        );
        assert_eq!(result["commands"][1]["status"], "skipped");
        assert_eq!(result["commands"][2]["status"], "succeeded");
    }

    #[tokio::test]
    async fn prevalidates_whole_batch_before_any_mutation() {
        let root = tempfile::tempdir().unwrap();
        let marker = root.path().join("must-not-exist");
        let code = format!("open({:?},'w').write('x')", marker.display().to_string());
        let bad = json!({"id":"bad","program":"not-a-real-program-kritic-xx"});
        assert!(
            run(
                &cfg(root.path()),
                json!({"commands":[python("first",&code),bad]})
            )
            .await
            .is_err()
        );
        assert!(!marker.exists());
        let mut dependency = python("forward", "print('x')");
        dependency["depends_on"] = json!(["later"]);
        assert!(
            run(
                &cfg(root.path()),
                json!({"commands":[dependency,python("later","print('y')")]})
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn shared_preview_budget_is_real_and_projection_failure_is_not_success() {
        let root = tempfile::tempdir().unwrap();
        let result=run(&cfg(root.path()),json!({"commands":[python("a","print('é'*5000)"),python("b","print('b'*5000)")],"max_output_chars":200})).await.unwrap();
        assert!(result["returned_output_chars"].as_u64().unwrap() <= 200);
        let mut invalid = python("json", "print('not json')");
        invalid["output"] = json!({"json_pointer":"/x"});
        let failed = run(&cfg(root.path()), json!({"commands":[invalid]}))
            .await
            .unwrap();
        assert_eq!(failed["success"], false);
        assert!(
            failed["commands"][0]["error"]
                .as_str()
                .unwrap()
                .contains("not JSON")
        );
    }

    #[tokio::test]
    async fn dry_run_and_schema_do_not_execute() {
        let root = tempfile::tempdir().unwrap();
        let schema = run(&cfg(root.path()), json!({"schema":true}))
            .await
            .unwrap();
        assert_eq!(schema["input_schema"]["additionalProperties"], false);
        let result = run(
            &cfg(root.path()),
            json!({"commands":[python("dry","raise Exception('not executed')")],"dry_run":true}),
        )
        .await
        .unwrap();
        assert_eq!(result["success"], true);
        assert_eq!(result["commands"][0]["status"], "dry_run");
        assert!(
            run(
                &cfg(root.path()),
                json!({"commands":[python("x","pass")],"concurrency":5})
            )
            .await
            .is_err()
        );
        assert!(
            run(
                &cfg(root.path()),
                json!({"commands":[python("x","pass")],"unknown":true})
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn failed_selectors_cannot_bypass_aggregate_preview_budget() {
        let root = tempfile::tempdir().unwrap();
        let commands: Vec<Value> = (0..16)
            .map(|i| {
                let mut value = python(&format!("c{i}"), "print('x'*200)");
                value["output"] = json!({"json_pointer":"/absent"});
                value
            })
            .collect();
        let result = run(
            &cfg(root.path()),
            json!({"commands":commands,"concurrency":4,"max_output_chars":200}),
        )
        .await
        .unwrap();
        assert_eq!(result["success"], false);
        assert!(result["returned_output_chars"].as_u64().unwrap() <= 200);
        assert!(
            result["commands"]
                .as_array()
                .unwrap()
                .iter()
                .all(|value| value["status"] == "failed")
        );
    }

    #[tokio::test]
    async fn checkpoint_failure_drains_started_mutation_without_retry() {
        let root = tempfile::tempdir().unwrap();
        let marker = root.path().join("finished.txt");
        let sabotage = format!(
            "from pathlib import Path;d=next(Path({:?}).glob('*-cli_batch'));(d/'results.pending').mkdir();print('done')",
            root.path().display().to_string()
        );
        let mutation = format!(
            "import time;from pathlib import Path;time.sleep(.5);p=Path({:?});p.write_text('once')",
            marker.display().to_string()
        );
        let result=run(&cfg(root.path()),json!({"commands":[python("checkpoint",&sabotage),python("mutation",&mutation),python("unstarted","raise Exception('must not run')")],"concurrency":2})).await.unwrap();
        assert_eq!(std::fs::read_to_string(marker).unwrap(), "once");
        assert_eq!(result["complete"], true);
        assert_eq!(result["success"], false);
        assert_eq!(result["commands"][1]["status"], "succeeded");
        assert_eq!(result["commands"][2]["status"], "skipped");
        assert!(
            result["orchestration_error"]
                .as_str()
                .unwrap()
                .contains("checkpoint")
        );
    }
}
