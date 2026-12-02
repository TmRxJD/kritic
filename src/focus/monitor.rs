//! Bounded incremental reader for one explicitly enrolled observation stream.
use super::{
    Checkpoint, Coverage, Observation, Run, Scope, classify_observation, digest, intent, threshold,
    valid_sha256,
};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};

const ANCHOR_BYTES: u64 = 512;
const MAX_LINE: usize = 16 * 1024;
pub(super) const MAX_BATCH: usize = 128 * 1024;

/// Start offsets are half-open. Each complete row is identified by its stream
/// occurrence, content hash and exact source position.
pub(super) struct Row {
    pub observation: Observation,
    pub sha256: String,
    pub offset: u64,
}

pub(super) fn read(
    file: &Path,
    checkpoint: &mut Checkpoint,
    budget: usize,
    coverage: &mut Coverage,
) -> Result<Vec<Row>, String> {
    let mut file = File::open(file).map_err(|e| format!("Focus stream: {e}"))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Focus stream must be a regular file".into());
    }
    let length = meta.len();
    let old = &checkpoint.cursor;
    if let Some(anchor) = &old.anchor
        && (!valid_sha256(anchor)
            || old.offset > length
            || old.identity != identity(&meta)
            || seal(&mut file, old.offset)? != *anchor)
    {
        checkpoint.rotate();
        coverage.gaps.insert(
            "Stream identity, size or checkpoint bytes changed; restarting at byte zero".into(),
        );
    }
    let cursor = &mut checkpoint.cursor;
    let start = cursor.offset;
    let limit = u64::try_from(budget).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::with_capacity(budget);
    (&mut file)
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    coverage.read_bytes = bytes.len();
    let mut consumed = 0usize;
    let mut rows = Vec::new();
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        let complete = line.ends_with(b"\n");
        if cursor.discarding {
            consumed += line.len();
            cursor.discarding = !complete;
            continue;
        }
        if line.len() > MAX_LINE {
            consumed += line.len();
            cursor.discarding = !complete;
            coverage
                .gaps
                .insert("Oversized observation row discarded".into());
            continue;
        }
        if !complete {
            coverage.partial_line = true;
            break;
        }
        let offset = start + consumed as u64;
        consumed += line.len();
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice::<Observation>(line) {
            Ok(observation) => rows.push(Row {
                observation,
                sha256: digest(line),
                offset,
            }),
            Err(_) => {
                coverage
                    .gaps
                    .insert("Unrecognized complete observation row skipped".into());
            }
        }
    }
    cursor.offset = start + consumed as u64;
    cursor.anchor = Some(seal(&mut file, cursor.offset)?);
    cursor.identity = identity(&meta);
    coverage.backlog = start + (bytes.len() as u64) < length;
    Ok(rows)
}

pub(super) fn attach(path: &Path, checkpoint: &mut Checkpoint) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    let end = meta.len();
    let mut last = *b"\n";
    if end != 0 {
        file.seek(SeekFrom::End(-1)).map_err(|e| e.to_string())?;
        file.read_exact(&mut last).map_err(|e| e.to_string())?;
    }
    checkpoint.cursor.offset = end;
    checkpoint.cursor.anchor = Some(seal(&mut file, end)?);
    checkpoint.cursor.identity = identity(&meta);
    checkpoint.cursor.discarding = last != *b"\n";
    Ok(())
}

pub(super) fn verify(
    path: &Path,
    scope: &Scope,
    criterion: &str,
    intent: &intent::Intent,
    run: &Run,
) -> Result<Option<Vec<Observation>>, String> {
    if run.evidence.len() < threshold(&run.signal) as usize {
        return Ok(None);
    }
    let mut file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    let mut ids = std::collections::BTreeSet::new();
    let mut prior_sequence = 0;
    let mut rows = Vec::new();
    for entry in &run.evidence {
        let Some(row) = verify_row(&mut file, scope, entry)? else {
            return Ok(None);
        };
        if !ids.insert(&entry.id) || row.sequence <= prior_sequence {
            return Ok(None);
        }
        prior_sequence = row.sequence;
        let Some((Some(signal), fingerprint)) =
            classify_observation(&row.observed, criterion, intent)?
        else {
            return Ok(None);
        };
        if signal != run.signal || fingerprint != run.fingerprint {
            return Ok(None);
        }
        rows.push(row);
    }
    Ok(Some(rows))
}

pub(super) fn counterevidence(
    path: &Path,
    scope: &Scope,
    refs: &[super::EvidenceRef],
) -> Result<Vec<Observation>, String> {
    let mut file = BufReader::new(File::open(path).map_err(|e| e.to_string())?);
    let mut rows = Vec::new();
    for entry in refs {
        if let Some(row) = verify_row(&mut file, scope, entry)? {
            rows.push(row);
        }
    }
    Ok(rows)
}

fn verify_row(
    file: &mut BufReader<File>,
    scope: &Scope,
    entry: &super::EvidenceRef,
) -> Result<Option<Observation>, String> {
    file.seek(SeekFrom::Start(entry.offset))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_LINE as u64)
        .read_until(b'\n', &mut bytes)
        .map_err(|e| e.to_string())?;
    if !bytes.ends_with(b"\n") || digest(&bytes) != entry.sha256 {
        return Ok(None);
    }
    let row: Observation = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok((row.version == 1 && row.scope == *scope && row.id == entry.id).then_some(row))
}

/// A hash-named receipt binds the retained native identity and scoped occurrence.
fn native_receipt(
    root: &Path,
    scope: &Scope,
    receipt: &crate::continuity::FileRef,
    max_bytes: u64,
) -> Option<serde_json::Value> {
    use crate::continuity::CodexHookOccurrence;
    let file = super::stream_path(root, &receipt.path).ok()?;
    if file.file_stem()?.to_str()? != receipt.sha256 {
        return None;
    }
    let bytes = crate::continuity::evidence::verify(root, receipt, max_bytes).ok()?;
    let event: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    CodexHookOccurrence::from_focus_receipt(&event)?;
    let cwd = Path::new(event["cwd"].as_str()?).canonicalize().ok()?;
    let expected = serde_json::to_value(scope).ok()?;
    (cwd.starts_with(root) && event["focus_scope"] == expected).then_some(event)
}

pub(super) fn native_boundary(
    root: &Path,
    scope: &Scope,
    id: &str,
    receipt: &crate::continuity::FileRef,
) -> bool {
    native_receipt(root, scope, receipt, 16_384).is_some_and(|event| {
        matches!(
            event["hook_event_name"].as_str(),
            Some("Stop" | "SubagentStop")
        ) && event["stop_hook_active"].as_bool() == Some(false)
            && event["turn_id"]
                .as_str()
                .is_some_and(|turn| id.strip_prefix("boundary:") == Some(turn))
    })
}

pub(super) fn native_human_turn(
    root: &Path,
    scope: &Scope,
    id: &str,
    receipt: &crate::continuity::FileRef,
) -> bool {
    native_receipt(root, scope, receipt, 1_048_576).is_some_and(|event| {
        event["hook_event_name"] == "UserPromptSubmit"
            && event["turn_id"]
                .as_str()
                .is_some_and(|turn| id.strip_prefix("human:") == Some(turn))
            && event["prompt"].is_string()
    })
}

fn identity(meta: &std::fs::Metadata) -> Option<u64> {
    // Stable birth time detects many same-length replacements. The byte
    // anchors also protect filesystems that expose no creation time.
    u64::try_from(
        meta.created()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos(),
    )
    .ok()
}

fn seal(file: &mut File, end: u64) -> Result<String, String> {
    let width = end.min(ANCHOR_BYTES);
    let mut anchors = vec![0; width as usize * 2];
    let (head, tail) = anchors.split_at_mut(width as usize);
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    file.read_exact(head).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(end - width))
        .map_err(|e| e.to_string())?;
    file.read_exact(tail).map_err(|e| e.to_string())?;
    Ok(digest(&anchors))
}
