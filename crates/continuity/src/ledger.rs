//! Append-only task evidence, independent of a session's generated summary.
use crate::{FactKind, FileRef, SessionCase, capture, evidence};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub version: u32,
    pub task_id: String,
    pub generation: u64,
    pub previous: Option<FileRef>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub kind: FactKind,
    /// Immutable prior session case and capture preserve original roles and event IDs.
    pub source_case: FileRef,
    pub event_id: String,
    pub quote: String,
    pub artifacts: Vec<FileRef>,
}

pub struct Reviewed {
    pub ledger: Ledger,
    pub acknowledgements: BTreeMap<String, String>,
    /// Source capture digest and session for each verified entry ID.
    pub source_occurrences: BTreeMap<String, (String, String)>,
    pub pins: Vec<FileRef>,
}

/// Verifies the complete bounded predecessor chain; earlier items cannot be deleted or rewritten.
pub fn inspect(base: &Path, reference: &FileRef, task: &str) -> Result<Reviewed, String> {
    inspect_with_budget(base, reference, task, 128_000_000, false)
}

/// Bounded local ledger read for a frequent observer. Only project-relative
/// pins under the canonical base may be opened.
pub fn inspect_focus(base: &Path, reference: &FileRef, task: &str) -> Result<Reviewed, String> {
    inspect_with_budget(base, reference, task, 1_048_576, true)
}

fn inspect_with_budget(
    base: &Path,
    reference: &FileRef,
    task: &str,
    mut remaining: u64,
    relative_only: bool,
) -> Result<Reviewed, String> {
    let mut load = |pin: &FileRef, limit: u64| {
        if relative_only && (Path::new(&pin.path).is_absolute() || pin.path.contains(':')) {
            return Err("Focus ledger only accepts project-relative evidence pins".into());
        }
        let bytes = evidence::verify(base, pin, limit.min(remaining))?;
        if relative_only {
            remaining = remaining.saturating_sub(bytes.len() as u64);
        }
        Ok::<_, String>(bytes)
    };
    let mut pins = Vec::new();
    let mut next = Some(reference.clone());
    let mut chain: Vec<Ledger> = Vec::new();
    let mut hashes = BTreeSet::new();
    while let Some(reference) = next {
        if chain.len() >= 32 || !hashes.insert(reference.sha256.clone()) {
            return Err("Ledger lineage exceeds 32 revisions or contains a cycle".into());
        }
        let bytes = load(&reference, 1_048_576)?;
        let ledger: Ledger = serde_json::from_slice(&bytes).map_err(|e| format!("Ledger: {e}"))?;
        if ledger.version != 1
            || ledger.task_id != task
            || ledger.entries.is_empty()
            || ledger.entries.len() > 256
        {
            return Err(
                "Ledger needs version 1, matching task and 1..256 protected entries".into(),
            );
        }
        pins.push(reference);
        next = ledger.previous.clone();
        chain.push(ledger);
    }
    for pair in chain.windows(2) {
        let current = &pair[0];
        let prior = &pair[1];
        if current.generation
            != prior
                .generation
                .checked_add(1)
                .ok_or("Ledger generation overflow")?
            || current.entries.len() < prior.entries.len()
            || serde_json::to_value(&current.entries[..prior.entries.len()])
                .map_err(|e| e.to_string())?
                != serde_json::to_value(&prior.entries).map_err(|e| e.to_string())?
        {
            return Err(
                "Ledger dropped or rewrote protected history, or skipped a generation".into(),
            );
        }
    }
    if chain.last().is_none_or(|l| l.generation != 1) {
        return Err("Ledger lineage must reach generation 1".into());
    }
    let ledger = chain.into_iter().next().ok_or("Missing ledger")?;
    let mut acknowledgements = BTreeMap::new();
    let mut source_occurrences = BTreeMap::new();
    let mut sources = BTreeMap::new();
    let mut remaining_source_bytes = 128_000_000u64;
    for entry in &ledger.entries {
        if entry.id.trim().is_empty()
            || entry.quote.trim().is_empty()
            || acknowledgements.contains_key(&entry.id)
        {
            return Err("Ledger entries need unique nonempty IDs and exact evidence quotes".into());
        }
        let key = (&entry.source_case.path, &entry.source_case.sha256);
        if let std::collections::btree_map::Entry::Vacant(slot) = sources.entry(key) {
            let bytes = load(&entry.source_case, 1_048_576)?;
            let case: SessionCase = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if case.task_id != task {
                return Err("Ledger source belongs to another task".into());
            }
            if relative_only && case.capture.format == crate::CaptureFormat::NormalizedJsonl {
                return Err("Focus original intent requires a source-native capture format".into());
            }
            let bytes = load(&case.capture.file, 64_000_000.min(remaining_source_bytes))?;
            remaining_source_bytes = remaining_source_bytes.saturating_sub(bytes.len() as u64);
            let parsed = capture::parse(&case, &bytes)?;
            if !parsed.gaps.is_empty() {
                return Err("Ledger source capture has unresolved coverage gaps".into());
            }
            pins.extend([entry.source_case.clone(), case.capture.file.clone()]);
            slot.insert((parsed, case.capture.file.sha256, case.session_id));
        }
        let (capture, source_sha256, session) = &sources[&key];
        let event = capture
            .events
            .iter()
            .find(|e| e.id == entry.event_id)
            .ok_or("Ledger event is absent from original capture")?;
        if (relative_only && event.text != entry.quote)
            || (!relative_only && !event.text.contains(&entry.quote))
            || (matches!(
                entry.kind,
                FactKind::Requirement | FactKind::Feedback | FactKind::Correction
            ) && event.role != "user")
        {
            return Err("Ledger quote/role is not grounded in original evidence".into());
        }
        for artifact in &entry.artifacts {
            load(artifact, 20_000_000)?;
        }
        pins.extend(entry.artifacts.iter().cloned());
        acknowledgements.insert(
            entry.id.clone(),
            evidence::digest(&serde_json::to_vec(entry).map_err(|e| e.to_string())?),
        );
        source_occurrences.insert(entry.id.clone(), (source_sha256.clone(), session.clone()));
    }
    Ok(Reviewed {
        ledger,
        acknowledgements,
        source_occurrences,
        pins,
    })
}
