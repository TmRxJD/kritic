//! File-based monitor and narrow boundary queue. The enrolled native adapter
//! owns forwarding and acknowledges only an observed scoped reply.
use super::{Checkpoint, Report, Request, model::ModelReport, valid_sha256};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    checkpoint: Option<Checkpoint>,
    notice: Option<Value>,
}

pub fn is_ack(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let Some(ack) = object.get("ack").and_then(Value::as_object) else {
        return false;
    };
    object.len() == 1
        && ack.len() == 2
        && ack
            .get("key")
            .and_then(Value::as_str)
            .is_some_and(valid_sha256)
        && ack
            .get("nonce")
            .and_then(Value::as_str)
            .is_some_and(|value| value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Monitor one explicitly scoped stream. The owning controller enrolls the
/// stream and paths first and runs exactly one writer for a checkpoint.
pub async fn watch(
    file: &Path,
    state_path: &str,
    notice_path: &str,
    interval_ms: u64,
    once: bool,
    kev: &crate::kev::KevClient,
) -> Result<(), String> {
    if !(250..=5_000).contains(&interval_ms) {
        return Err("Focus observer interval must be 250..5000 ms".into());
    }
    let start = read_request(file)?;
    let root = Path::new(&start.base_dir)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let state_file = output_path(&root, state_path)?;
    let notice_file = output_path(&root, notice_path)?;
    let stream = super::stream_path(&root, &start.stream)?;
    let request_path = file.canonicalize().map_err(|error| error.to_string())?;
    if state_file == notice_file
        || [stream, request_path]
            .iter()
            .any(|p| p == &state_file || p == &notice_file)
    {
        return Err(
            "Focus observer request, stream, state and notice require distinct files".into(),
        );
    }
    let lock_path = state_file.with_extension("focus.lock");
    if lock_path == state_file || lock_path == notice_file {
        return Err("Focus observer state path collides with its writer lock".into());
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|error| error.to_string())?;
    lock.try_lock()
        .map_err(|error| format!("Focus observer already owns this state: {error}"))?;
    let mut saved: Saved = if state_file.exists() {
        serde_json::from_slice(&read_bounded(&state_file)?).map_err(|error| error.to_string())?
    } else {
        Saved::default()
    };
    loop {
        let mut request = read_request(file)?;
        if request.scope != start.scope
            || request.stream != start.stream
            || Path::new(&request.base_dir)
                .canonicalize()
                .map_err(|e| e.to_string())?
                != root
        {
            return Err(
                "Focus observer authority or stream changed; start an explicitly scoped observer"
                    .into(),
            );
        }
        let use_model = request.use_model;
        request.checkpoint = saved.checkpoint.clone();
        if request.checkpoint.is_some() {
            request.attach_at_end = false;
        }
        let report = super::execute(request, Some(kev)).await?;
        saved.notice = next_notice(&report, &start.scope, use_model, saved.notice.take());
        let output = saved
            .notice
            .as_ref()
            .cloned()
            .unwrap_or_else(|| json!({"version":1,"active":false}));
        atomic_write(&notice_file, &output)?;
        saved.checkpoint = Some(report.checkpoint);
        atomic_write(&state_file, &saved)?;
        if once {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(interval_ms)).await;
    }
}

fn next_notice(
    report: &Report,
    scope: &super::Scope,
    use_model: bool,
    prior: Option<Value>,
) -> Option<Value> {
    if report.state == "insufficient_evidence"
        || !report.coverage.current_episode_complete
        || report.coverage.backlog
        || !report.intent.gaps.is_empty()
        || matches!(report.model, ModelReport::Stale)
    {
        return None;
    }
    if let ModelReport::Advisory {
        disposition: "productive",
        ..
    } = report.model
    {
        return None;
    }
    let key = report.active_key.as_ref()?;
    let prior_matches = prior.as_ref().and_then(|value| value["key"].as_str()) == Some(key);
    let model_actionable = matches!(
        report.model,
        ModelReport::Advisory {
            disposition: "drift" | "blocked",
            ..
        }
    );
    if let Some(recommendation) = &report.recommendation
        && (!use_model || model_actionable || prior_matches)
    {
        return Some(
            json!({"version":1,"active":true,"scope":scope,"key":recommendation.key,
            "observed_bytes":report.checkpoint.cursor.offset,"source_rows":recommendation.source_rows,
            "signal":recommendation.signal}),
        );
    }
    if prior_matches {
        let mut value = prior?;
        value["observed_bytes"] = json!(report.checkpoint.cursor.offset);
        Some(value)
    } else {
        None
    }
}

fn read_request(file: &Path) -> Result<Request, String> {
    let input = serde_json::from_slice(&read_bounded(file)?).map_err(|error| error.to_string())?;
    super::parse_request(input)?
        .ok_or_else(|| "Focus observer requires a request, not schema discovery".into())
}

fn read_bounded(file: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let source = fs::File::open(file).map_err(|error| error.to_string())?;
    if !source.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Focus observer input must be a regular file".into());
    }
    let mut bytes = Vec::new();
    source
        .take(131_073)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > 131_072 {
        return Err("Focus observer input exceeds 128 KiB".into());
    }
    Ok(bytes)
}

fn output_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = Path::new(relative);
    if relative.contains([':', '\\'])
        || path
            .components()
            .any(|p| !matches!(p, std::path::Component::Normal(_)))
    {
        return Err("Focus observer outputs must use workspace-relative paths".into());
    }
    let name = path
        .file_name()
        .ok_or("Focus observer output path lacks a filename")?;
    let parent = root
        .join(path.parent().ok_or("Focus observer output has no parent")?)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !parent.starts_with(root) {
        return Err("Focus observer output escapes project".into());
    }
    let path = parent.join(name);
    if fs::symlink_metadata(&path)
        .is_ok_and(|meta| !meta.is_file() || meta.file_type().is_symlink())
    {
        return Err("Focus observer output must be a plain local file".into());
    }
    Ok(path)
}

fn atomic_write(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    if path.exists() && read_bounded(path)? == bytes {
        return Ok(());
    }
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Focus output requires a parent")?)
            .map_err(|error| error.to_string())?;
    temp.write_all(&bytes).map_err(|error| error.to_string())?;
    temp.flush().map_err(|error| error.to_string())?;
    temp.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    temp.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}
