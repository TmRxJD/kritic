use super::types::*;
use crate::pipeline::context::{digest, local, read};
use regex::RegexBuilder;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path},
};

const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
const MAX_SIGNALS: usize = 128;
const MAX_LOCATIONS: usize = 1024;
const MAX_SOURCE_FINDINGS: usize = 512;

pub(super) struct Snapshot {
    pub sha256: String,
    pub files_reviewed: usize,
    pub keys: BTreeMap<String, KeyReport>,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Serialize)]
pub struct KeyReport {
    pub owner: String,
    pub meaning: String,
    pub value_type: ValueType,
    pub unit: String,
    pub default_source: Option<Location>,
    #[serde(skip)]
    pub(super) default_value: Option<serde_json::Value>,
    pub override_precedence: Vec<OverrideReport>,
    pub exclusions: Vec<ExclusionReport>,
    pub consumers: BTreeMap<String, ConsumerLocations>,
}

#[derive(Debug, Serialize)]
pub struct OverrideReport {
    pub id: String,
    pub kind: String,
    pub selector: String,
    pub location: Option<Location>,
}

#[derive(Debug, Serialize)]
pub struct ExclusionReport {
    pub class: ExclusionClass,
    pub reason: String,
    pub location: Location,
}

#[derive(Debug, Serialize)]
pub struct ConsumerLocations {
    pub left: Option<Location>,
    pub right: Option<Location>,
}

struct Corpus {
    files: BTreeMap<String, String>,
    sha256: String,
}

impl Corpus {
    fn load(root: &Path, policy: &Convention) -> Result<Self, String> {
        let mut files = BTreeMap::new();
        let mut hashes = BTreeMap::new();
        let mut resolved = BTreeSet::new();
        let mut source_bytes = 0;
        for path in &policy.source_files {
            if path.is_empty()
                || path.len() > 512
                || path.contains(['\\', ':'])
                || Path::new(path)
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
                || path
                    .split('/')
                    .any(|part| part.is_empty() || matches!(part, "." | ".."))
            {
                return Err(
                    "config critic requires normalized, repository-relative source paths".into(),
                );
            }
            let absolute = local(&root.join(path))?;
            if !absolute.starts_with(root) || !resolved.insert(absolute.clone()) {
                return Err("configuration source entries must resolve to distinct files inside the repository".into());
            }
            let bytes = read(&absolute, MAX_FILE_BYTES)?;
            source_bytes += bytes.len();
            if source_bytes > MAX_SOURCE_BYTES {
                return Err("config critic source corpus exceeds 4 MiB".into());
            }
            if hashes.insert(path.as_str(), digest(&bytes)).is_some() {
                return Err("config critic source paths must be unique".into());
            }
            let content =
                String::from_utf8(bytes).map_err(|_| "config critic source requires UTF-8")?;
            files.insert(path.clone(), content);
        }
        let scope = serde_json::to_vec(&("kritic-config-critic-v1", policy, hashes))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            files,
            sha256: digest(&scope),
        })
    }

    fn locate(&self, path: &str, anchor: &str) -> Option<Location> {
        if anchor.trim().is_empty() || anchor.len() > 256 || anchor.contains(['\n', '\r']) {
            return None;
        }
        let mut matches = self
            .files
            .get(path)?
            .lines()
            .enumerate()
            .flat_map(|(index, line)| line.match_indices(anchor).map(move |_| index + 1));
        let line = matches.next()?;
        matches.next().is_none().then(|| Location {
            path: path.into(),
            line,
        })
    }

    fn resolve(
        &self,
        path: &str,
        anchor: &str,
        key: &str,
        findings: &mut Vec<Finding>,
    ) -> Option<Location> {
        let location = self.locate(path, anchor);
        if location.is_none() {
            findings.push(Finding {
                key: Some(key.into()),
                ..Finding::new(
                    "unresolved_source",
                    "A declared source anchor is invalid, missing, ambiguous or outside the corpus",
                    EvidenceStatus::Unknown,
                )
            });
        }
        location
    }
}

pub(super) fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub(super) fn validate_unit(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/%^".contains(&b))
}

fn validate(policy: &Convention) -> Result<(), String> {
    if policy.version != 1
        || !(1..=64).contains(&policy.source_files.len())
        || !(1..=96).contains(&policy.keys.len())
        || !policy.source_files.contains(&policy.canonical_file)
        || policy.exclusions.len() > 256
        || policy
            .keys
            .values()
            .map(|key| key.signals.len())
            .sum::<usize>()
            > MAX_SIGNALS
        || policy
            .keys
            .values()
            .map(|key| key.consumers.len())
            .sum::<usize>()
            > 256
    {
        return Err("invalid configuration policy version, canonical file or corpus limits".into());
    }
    for (id, key) in &policy.keys {
        if !valid_id(id)
            || key.owner.trim().is_empty()
            || key.owner.len() > 128
            || key.meaning.trim().is_empty()
            || key.meaning.len() > 512
            || !validate_unit(&key.unit)
            || !(1..=16).contains(&key.consumers.len())
            || key.overrides.len() > 16
            || !key.signals.iter().any(|s| s.kind == SignalKind::Definition)
        {
            return Err("each configuration key requires a stable id, owner, meaning, unit, definition signal and consumers".into());
        }
        let mut selectors = BTreeSet::new();
        let mut sources = BTreeSet::from(["default"]);
        for source in &key.overrides {
            if !valid_id(&source.id)
                || !sources.insert(&source.id)
                || !selectors.insert(&source.selector)
                || source.selector.is_empty()
                || source.selector.len() > 128
                || !source
                    .selector
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return Err("override ids and explicit selectors must be unique per key".into());
            }
        }
        for (id, consumer) in &key.consumers {
            if !valid_id(id)
                || [&consumer.left, &consumer.right]
                    .iter()
                    .any(|b| match &b.transform {
                        Transform::Identity => false,
                        Transform::MultiplyInteger { factor, unit } => {
                            *factor <= 0
                                || key.value_type != ValueType::Integer
                                || !validate_unit(unit)
                                || (unit == &key.unit && *factor != 1)
                        }
                    })
            {
                return Err("invalid configuration consumer id or integer unit conversion".into());
            }
        }
    }
    if policy.exclusions.iter().any(|e| {
        !policy.keys.contains_key(&e.key) || e.reason.trim().is_empty() || e.reason.len() > 512
    }) {
        return Err("source exclusions require a declared key and a bounded rationale".into());
    }
    Ok(())
}

pub(super) fn analyze(root: &Path, policy: &Convention) -> Result<Snapshot, String> {
    validate(policy)?;
    let corpus = Corpus::load(root, policy)?;
    let mut findings = Vec::new();
    let mut keys = BTreeMap::new();
    for (id, key) in &policy.keys {
        let reviewed = review_key(&corpus, id, key, policy, &mut findings)?;
        keys.insert(id.clone(), reviewed);
        if findings.len() > MAX_SOURCE_FINDINGS {
            return Err(
                "configuration audit exceeds 512 source findings; narrow the corpus or signals"
                    .into(),
            );
        }
    }
    Ok(Snapshot {
        files_reviewed: corpus.files.len(),
        sha256: corpus.sha256,
        keys,
        findings,
    })
}

pub(super) fn snapshot_hash(root: &Path, policy: &Convention) -> Result<String, String> {
    validate(policy)?;
    Ok(Corpus::load(root, policy)?.sha256)
}

fn review_key(
    corpus: &Corpus,
    id: &str,
    key: &Key,
    policy: &Convention,
    findings: &mut Vec<Finding>,
) -> Result<KeyReport, String> {
    let default_source = corpus.resolve(&policy.canonical_file, &key.default_anchor, id, findings);
    let override_precedence: Vec<_> = key
        .overrides
        .iter()
        .map(|route| OverrideReport {
            id: route.id.clone(),
            kind: match route.kind {
                OverrideKind::File => "file",
                OverrideKind::Environment => "environment",
                OverrideKind::Cli => "cli",
            }
            .into(),
            selector: route.selector.clone(),
            location: corpus.resolve(&policy.canonical_file, &route.anchor, id, findings),
        })
        .collect();
    let consumers = key
        .consumers
        .iter()
        .map(|(name, consumer)| {
            let mut location = |s: &Site| corpus.resolve(&s.path, &s.anchor, id, findings);
            (
                name.clone(),
                ConsumerLocations {
                    left: location(&consumer.left.site),
                    right: location(&consumer.right.site),
                },
            )
        })
        .collect();
    let exclusions: Vec<_> = policy
        .exclusions
        .iter()
        .filter(|item| item.key == id)
        .filter_map(|item| {
            let location = corpus.resolve(&item.site.path, &item.site.anchor, id, findings)?;
            Some(ExclusionReport {
                class: item.class,
                reason: item.reason.clone(),
                location,
            })
        })
        .collect();
    let signals = compile(&key.signals)?;
    let locations = scan(corpus, &signals)?;
    let default_value = default_source
        .as_ref()
        .and_then(|site| read_default(corpus, site, key.value_type, &signals));
    if default_value.is_none() {
        findings.push(Finding {
            key: Some(id.into()),
            location: default_source.clone(),
            ..Finding::new(
                "default_signal_uncovered",
                "The declared default must have one typed JSON scalar capture named value",
                EvidenceStatus::Unknown,
            )
        });
    }
    for route in &override_precedence {
        if !route
            .location
            .as_ref()
            .is_some_and(|site| locations.contains(&(site.clone(), SignalKind::DirectRead)))
        {
            findings.push(Finding {
                key: Some(id.into()),
                location: route.location.clone(),
                ..Finding::new(
                    "override_signal_uncovered",
                    "No direct-read signal identifies a declared override",
                    EvidenceStatus::Unknown,
                )
            });
        }
    }
    for (site, kind) in locations {
        let canonical = match kind {
            SignalKind::Definition => default_source.as_ref() == Some(&site),
            SignalKind::DirectRead => override_precedence
                .iter()
                .any(|route| route.location.as_ref() == Some(&site)),
        };
        if !canonical && !exclusions.iter().any(|excluded| excluded.location == site) {
            let (code, detail) = match kind {
                SignalKind::Definition => (
                    "competing_definition",
                    "A definition signal matched outside the canonical default; review the source site",
                ),
                SignalKind::DirectRead => (
                    "bypass_candidate",
                    "A direct-read signal matched outside declared resolver routes; review the source site",
                ),
            };
            findings.push(Finding {
                key: Some(id.into()),
                location: Some(site),
                ..Finding::new(code, detail, EvidenceStatus::Unknown)
            });
        }
    }
    Ok(KeyReport {
        owner: key.owner.clone(),
        meaning: key.meaning.clone(),
        value_type: key.value_type,
        unit: key.unit.clone(),
        default_source,
        default_value,
        override_precedence,
        exclusions,
        consumers,
    })
}

type CompiledSignal = (SignalKind, regex::Regex);

fn compile(signals: &[Signal]) -> Result<Vec<CompiledSignal>, &'static str> {
    signals
        .iter()
        .map(|s| {
            if !(1..=512).contains(&s.pattern.len()) {
                return Err("empty or oversized configuration signal");
            }
            let regex = RegexBuilder::new(&s.pattern)
                .size_limit(128 * 1024)
                .build()
                .map_err(|_| "invalid or oversized configuration signal")?;
            if regex.is_match("") {
                return Err("configuration signal must not match empty text");
            }
            Ok((s.kind, regex))
        })
        .collect()
}

fn read_default(
    corpus: &Corpus,
    site: &Location,
    value_type: ValueType,
    signals: &[CompiledSignal],
) -> Option<serde_json::Value> {
    let line = corpus.files.get(&site.path)?.lines().nth(site.line - 1)?;
    let mut values = signals
        .iter()
        .filter(|(kind, _)| *kind == SignalKind::Definition)
        .flat_map(|(_, regex)| {
            regex
                .captures_iter(line)
                .filter_map(|matched| matched.name("value"))
        });
    let value = serde_json::from_str(values.next()?.as_str()).ok()?;
    (values.next().is_none() && value_type.matches(&value)).then_some(value)
}

fn scan(
    corpus: &Corpus,
    regexes: &[CompiledSignal],
) -> Result<BTreeSet<(Location, SignalKind)>, String> {
    let mut matches = BTreeSet::new();
    for (path, text) in &corpus.files {
        for (index, line) in text.lines().enumerate() {
            for (kind, regex) in regexes {
                if regex.is_match(line) {
                    matches.insert((
                        Location {
                            path: path.clone(),
                            line: index + 1,
                        },
                        *kind,
                    ));
                    if matches.len() > MAX_LOCATIONS {
                        return Err("configuration signal matches exceed 1024 per key; narrow overly broad signals".into());
                    }
                }
            }
        }
    }
    Ok(matches)
}
