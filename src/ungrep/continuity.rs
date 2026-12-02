//! Anchor-bound local continuity evidence; no retrieval, model decisions or approval gate.
//!
//! ACS-inspired compartment/provenance validation uses the vendored cognitive-core.
//! Markdown observations describe lexical conventions, not authorial tone or correctness.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use cognitive_core::{Id, Origin, Provenance};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::store::{contained, read, relative};

const VERSION: &str = "local-continuity-v1";
const SOURCE_LIMIT: u64 = 4 * 1024 * 1024;

fn default_lines() -> usize {
    80
}
fn default_bytes() -> usize {
    16_000
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub base_dir: String,
    pub path: String,
    /// Exactly one literal occurrence is required, including overlapping matches.
    #[serde(default)]
    pub anchor: Option<String>,
    /// A one-based source line; mutually exclusive with anchor.
    #[serde(default)]
    pub line: Option<usize>,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    #[serde(default = "default_lines")]
    pub before: usize,
    #[serde(default = "default_lines")]
    pub after: usize,
    /// UTF-8 byte budget for the returned neighborhood, not the entire JSON envelope.
    #[serde(default = "default_bytes")]
    pub max_bytes: usize,
    /// Proposed text inserted before the anchor's first line, compared only against repeated local observations.
    #[serde(default)]
    pub proposal: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StyleObservation {
    pub dimension: String,
    pub value: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct StyleBelief {
    pub dimension: String,
    pub preferred: String,
    pub supporting_lines: Vec<usize>,
    pub opposing_lines: Vec<usize>,
    /// Deterministic support/(all observations + 1), never a calibrated probability.
    pub evidence_strength: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Profile {
    pub version: String,
    pub repository_id: Id,
    pub file_id: Id,
    /// A structural file compartment, not an inferred semantic role or global style.
    pub compartment_id: Id,
    pub compartment_kind: String,
    pub path: String,
    pub source_sha256: String,
    pub language: String,
    pub start_line: usize,
    pub end_line: usize,
    pub context: String,
    pub observations: Vec<StyleObservation>,
    pub beliefs: Vec<StyleBelief>,
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProposalFinding {
    pub kind: String,
    pub proposal_line: usize,
    pub observed: String,
    pub preferred: String,
    pub supporting_source_lines: Vec<usize>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub tool: String,
    pub advisory: bool,
    pub approval_effect: String,
    pub profile_id: String,
    pub profile_path: String,
    pub reused_profile: bool,
    pub anchor_start_line: usize,
    pub anchor_end_line: usize,
    pub context_truncated: bool,
    pub profile: Profile,
    pub findings: Vec<ProposalFinding>,
    pub coverage_gaps: Vec<String>,
}

fn identity(parts: &[&str]) -> Result<Id, String> {
    let bytes = serde_json::to_vec(parts).map_err(|error| error.to_string())?;
    Id::new(super::hash(&bytes)).map_err(|error| error.to_string())
}

fn normalized_path(path: &str) -> Result<(), String> {
    relative(path)?;
    if path.contains(':')
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err("Continuity requires a normalized repository-relative path".into());
    }
    Ok(())
}

fn safe_path(root: &Path, relative_path: &str) -> Result<PathBuf, String> {
    normalized_path(relative_path)?;
    let target = root.join(relative_path);
    contained(root, &target)?;
    let mut current = root.to_path_buf();
    for part in relative_path.split('/') {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err("Continuity refuses symlink path components".into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(target)
}

fn anchor_range(request: &Request, source: &str, lines: &[&str]) -> Result<(usize, usize), String> {
    match (&request.anchor, request.line) {
        (Some(anchor), None) => {
            if anchor.is_empty() {
                return Err("Continuity anchor must not be empty".into());
            }
            let mut matches = source
                .as_bytes()
                .windows(anchor.len())
                .enumerate()
                .filter(|(_, candidate)| *candidate == anchor.as_bytes());
            let start = matches
                .next()
                .map(|(position, _)| position)
                .ok_or("Continuity anchor was not found")?;
            if matches.next().is_some() {
                return Err("Continuity anchor is ambiguous".into());
            }
            let start_line = source.as_bytes()[..start]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count();
            let end_line = source.as_bytes()[..start + anchor.len() - 1]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count();
            Ok((start_line, end_line))
        }
        (None, Some(line)) if line > 0 && line <= lines.len() => Ok((line - 1, line - 1)),
        (None, Some(_)) => {
            Err("Continuity line is outside the source (use one-based lines)".into())
        }
        _ => Err("Continuity requires exactly one anchor or line".into()),
    }
}

fn neighborhood(
    lines: &[&str],
    anchor: (usize, usize),
    request: &Request,
) -> Result<(usize, usize, String, bool), String> {
    let (mut start, mut end) = anchor;
    let mut used = lines[start..=end]
        .iter()
        .map(|line| line.len())
        .sum::<usize>();
    if used > request.max_bytes {
        return Err("Continuity anchor lines exceed max_bytes; increase the context budget".into());
    }
    let desired_start = start.saturating_sub(request.before);
    let desired_end = end.saturating_add(request.after).min(lines.len() - 1);
    loop {
        let previous = (start, end);
        if start > desired_start && used + lines[start - 1].len() <= request.max_bytes {
            start -= 1;
            used += lines[start].len();
        }
        if end < desired_end && used + lines[end + 1].len() <= request.max_bytes {
            end += 1;
            used += lines[end].len();
        }
        if previous == (start, end) {
            break;
        }
    }
    Ok((
        start,
        end,
        lines[start..=end].concat(),
        start != desired_start || end != desired_end,
    ))
}

fn heading_case(text: &str) -> Option<&'static str> {
    if text.contains(['`', '*', '_', '[', ']', '<', '>', '\\']) {
        return None;
    }
    let words: Vec<Vec<char>> = text
        .split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|character| character.is_alphabetic())
                .collect::<Vec<_>>()
        })
        .filter(|word| !word.is_empty())
        .collect();
    if words.len() < 2 {
        return None;
    }
    if words
        .iter()
        .flatten()
        .all(|character| character.is_lowercase())
    {
        return Some("lower_case");
    }
    if words
        .iter()
        .flatten()
        .all(|character| character.is_uppercase())
    {
        return Some("upper_case");
    }
    let capitalized = |word: &[char]| {
        word[0].is_uppercase() && word[1..].iter().all(|character| character.is_lowercase())
    };
    if words.iter().all(|word| capitalized(word)) {
        return Some("title_case");
    }
    if capitalized(&words[0])
        && words[1..]
            .iter()
            .flatten()
            .all(|character| character.is_lowercase())
    {
        return Some("sentence_case");
    }
    None
}

/// Scan prefix fence state, but emit evidence only from the selected line range.
pub(super) fn markdown_observations(
    lines: &[&str],
    start: usize,
    end: usize,
) -> Vec<StyleObservation> {
    let mut observations = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    for (index, raw) in lines.iter().enumerate().take(end + 1) {
        let line = raw.trim_end_matches(['\r', '\n']);
        let indentation = line.bytes().take_while(|byte| *byte == b' ').count();
        let text = &line[indentation..];
        let emit = index >= start;
        if let Some((marker, length)) = fence {
            if indentation <= 3 {
                let run = text.bytes().take_while(|byte| *byte == marker).count();
                if run >= length && text[run..].trim().is_empty() {
                    fence = None;
                }
            }
            continue;
        }
        if indentation > 3 {
            continue;
        }
        let marker = text.as_bytes().first().copied().unwrap_or_default();
        if marker == b'`' || marker == b'~' {
            let length = text.bytes().take_while(|byte| *byte == marker).count();
            if length >= 3 && (marker != b'`' || !text[length..].contains('`')) {
                fence = Some((marker, length));
                if emit {
                    let language = text[length..].split_whitespace().next().unwrap_or("(none)");
                    observations.push(StyleObservation {
                        dimension: "fence_language".into(),
                        value: language.into(),
                        line: index + 1,
                    });
                }
                continue;
            }
        }
        let depth = text.bytes().take_while(|byte| *byte == b'#').count();
        if emit && (1..=6).contains(&depth) && text[depth..].starts_with([' ', '\t']) {
            observations.push(StyleObservation {
                dimension: "heading_depth".into(),
                value: depth.to_string(),
                line: index + 1,
            });
            let title = text[depth..].trim().trim_end_matches('#').trim_end();
            if let Some(case) = heading_case(title) {
                observations.push(StyleObservation {
                    dimension: "heading_case".into(),
                    value: case.into(),
                    line: index + 1,
                });
            }
        }
    }
    observations
}

fn beliefs(observations: &[StyleObservation]) -> Vec<StyleBelief> {
    let mut grouped: BTreeMap<&str, BTreeMap<&str, Vec<usize>>> = BTreeMap::new();
    for observation in observations {
        grouped
            .entry(&observation.dimension)
            .or_default()
            .entry(&observation.value)
            .or_default()
            .push(observation.line);
    }
    let mut result = Vec::new();
    for (dimension, values) in grouped {
        let total = values.values().map(Vec::len).sum::<usize>();
        for (preferred, supporting) in &values {
            // At least two local samples and a clear 75% majority, never a single example.
            if supporting.len() < 2 || supporting.len() * 4 < total * 3 {
                continue;
            }
            result.push(StyleBelief {
                dimension: dimension.into(),
                preferred: (*preferred).into(),
                supporting_lines: supporting.clone(),
                opposing_lines: values
                    .iter()
                    .filter(|(value, _)| *value != preferred)
                    .flat_map(|(_, lines)| lines.iter().copied())
                    .collect(),
                evidence_strength: supporting.len() as f64 / (total + 1) as f64,
            });
        }
    }
    result
}

fn persist(root: &Path, profile: &Profile) -> Result<(String, String, bool), String> {
    let bytes = serde_json::to_vec(profile).map_err(|error| error.to_string())?;
    let id = super::hash(&bytes);
    let directory = safe_path(root, ".kritic/ungrep/continuity/profiles")?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let relative_path = format!(".kritic/ungrep/continuity/profiles/{id}.json");
    let path = safe_path(root, &relative_path)?;
    let existing = || -> Result<(), String> {
        if read(&path, 2 * 1024 * 1024)? != bytes {
            return Err(
                "Continuity immutable profile collision; existing evidence preserved".into(),
            );
        }
        Ok(())
    };
    if path.exists() {
        existing()?;
        return Ok((id, path.to_string_lossy().into_owned(), true));
    }
    let mut temporary =
        tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    temporary
        .write_all(&bytes)
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    let reused = match temporary.persist_noclobber(&path) {
        Ok(file) => {
            file.sync_all().map_err(|error| error.to_string())?;
            false
        }
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            existing()?;
            true
        }
        Err(error) => return Err(error.error.to_string()),
    };
    Ok((id, path.to_string_lossy().into_owned(), reused))
}

/// Inspect one bounded neighborhood and persist its immutable local style profile.
/// Returns errors for invalid scope/budgets, stale hashes, ambiguous anchors and I/O failures.
pub fn execute(request: &Request) -> Result<Report, String> {
    if request.before > 500 || request.after > 500 || !(1..=64_000).contains(&request.max_bytes) {
        return Err("Continuity before/after must be <=500 and max_bytes must be 1..64000".into());
    }
    if request
        .proposal
        .as_ref()
        .is_some_and(|proposal| proposal.len() > 64_000)
        || request
            .anchor
            .as_ref()
            .is_some_and(|anchor| anchor.len() > 64_000)
    {
        return Err("Continuity proposal/anchor exceeds 64000 bytes".into());
    }
    let root = Path::new(&request.base_dir)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !root.is_dir() {
        return Err("Continuity base_dir must be a directory".into());
    }
    let path = safe_path(&root, &request.path)?;
    let bytes = read(&path, SOURCE_LIMIT)?;
    let source_sha256 = super::hash(&bytes);
    if let Some(expected) = &request.expected_sha256 {
        if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Continuity expected_sha256 must be 64 hexadecimal characters".into());
        }
        if !expected.eq_ignore_ascii_case(&source_sha256) {
            return Err("Continuity source hash is stale; refresh the insertion anchor".into());
        }
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|error| format!("Continuity source is not UTF-8: {error}"))?;
    let lines: Vec<_> = source.split_inclusive('\n').collect();
    let anchor = anchor_range(request, source, &lines)?;
    let (start, end, context, truncated) = neighborhood(&lines, anchor, request)?;
    let markdown = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
        });
    let observations = if markdown {
        markdown_observations(&lines, start, end)
    } else {
        Vec::new()
    };
    let style_beliefs = beliefs(&observations);
    let mut gaps = vec!["Style describes the selected neighborhood only; lexical majority is advisory and may differ intentionally in a new section.".into()];
    if markdown {
        gaps.push("Markdown parser supports top-level ATX headings and fenced code; block quotes, list-nested Markdown, setext headings, inline markup and authorial tone are not modeled.".into());
    } else {
        gaps.push("Style inference is supported only for Markdown; source context and provenance are still returned.".into());
    }
    if truncated {
        gaps.push("Requested surrounding lines exceeded the byte budget; full anchor lines were retained.".into());
    }
    let repository = root.to_string_lossy().into_owned();
    let repository_id = identity(&["repository", &repository])?;
    let file_id = identity(&["file", repository_id.as_str(), &request.path])?;
    let compartment_id = identity(&["source_file", file_id.as_str()])?;
    let provenance = Provenance {
        origin: Origin::Repo {
            repository,
            revision: source_sha256.clone(),
        },
        sequence: 0,
        parents: BTreeSet::from([file_id.clone()]),
    };
    provenance.validate().map_err(|error| error.to_string())?;
    let mut findings = Vec::new();
    if markdown && let Some(proposal) = &request.proposal {
        // Retain fence state before the insertion, but never use prefix lines as new
        // proposal evidence. The anchor convention is insertion before its first line.
        let mut proposed_lines = lines[..anchor.0].to_vec();
        proposed_lines.extend(proposal.split_inclusive('\n'));
        let mut omitted = 0;
        for observation in markdown_observations(
            &proposed_lines,
            anchor.0,
            proposed_lines.len().saturating_sub(1),
        ) {
            if let Some(belief) = style_beliefs.iter().find(|belief| {
                belief.dimension == observation.dimension && belief.preferred != observation.value
            }) {
                if findings.len() >= 32 {
                    omitted += 1;
                    continue;
                }
                findings.push(ProposalFinding {
                    kind: format!("local_{}_mismatch", belief.dimension), proposal_line: observation.line - anchor.0,
                    observed: observation.value, preferred: belief.preferred.clone(), supporting_source_lines: belief.supporting_lines.clone(),
                    detail: "Proposal differs from a repeated local convention; assess whether the insertion intentionally introduces another section or code language.".into(),
                });
            }
        }
        if omitted > 0 {
            gaps.push(format!(
                "Proposal findings capped at 32; {omitted} additional local differences omitted."
            ));
        }
    }
    let profile = Profile {
        version: VERSION.into(),
        repository_id,
        file_id,
        compartment_id,
        compartment_kind: "source_file".into(),
        path: request.path.clone(),
        source_sha256,
        language: if markdown { "markdown" } else { "unsupported" }.into(),
        start_line: start + 1,
        end_line: end + 1,
        context,
        observations,
        beliefs: style_beliefs,
        provenance,
    };
    let (profile_id, profile_path, reused_profile) = persist(&root, &profile)?;
    Ok(Report {
        tool: "continuity_critic".into(),
        advisory: true,
        approval_effect: "none".into(),
        profile_id,
        profile_path,
        reused_profile,
        anchor_start_line: anchor.0 + 1,
        anchor_end_line: anchor.1 + 1,
        context_truncated: truncated,
        profile,
        findings,
        coverage_gaps: gaps,
    })
}

#[cfg(test)]
#[path = "continuity_tests.rs"]
mod tests;
