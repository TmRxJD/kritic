use super::{source::valid_id, types::*};
use crate::pipeline::context::{digest, read};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de};
use serde_json::Value;
use std::{collections::BTreeMap, fmt};

const MAX_ARTIFACT_BYTES: usize = 512 * 1024;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RunEvidence {
    version: u32,
    comparison_id: String,
    context_sha256: String,
    source_snapshot_sha256: String,
    build_sha256: String,
    source_revision: String,
    run_id: String,
    role: Role,
    #[serde(deserialize_with = "unique_map")]
    keys: BTreeMap<String, KeyEvidence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Role {
    Left,
    Right,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct KeyEvidence {
    effective: TypedValue,
    /// Sources present in the actual loader's evaluation, low to high precedence.
    present_sources: Vec<String>,
    winner: String,
    resolved_at: ObservedLocation,
    /// A fallback after rejecting a present input cannot establish equivalence.
    used_error_fallback: bool,
    #[serde(deserialize_with = "unique_map")]
    consumers: BTreeMap<String, Consumption>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Consumption {
    observed_at: ObservedLocation,
    consumed: TypedValue,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TypedValue {
    semantic_key: String,
    unit: String,
    value: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ObservedLocation {
    path: String,
    line: usize,
}

impl ObservedLocation {
    fn matches(&self, site: Option<&Location>) -> bool {
        site.is_some_and(|s| self.path == s.path && self.line == s.line)
    }
}

#[derive(Debug, Default, Serialize)]
pub struct RunSummary {
    pub run_id: String,
    pub build_sha256: String,
    pub source_revision: String,
    pub artifact_sha256: String,
    pub winning_sources: BTreeMap<String, String>,
}

fn unique_map<'de, D: de::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<BTreeMap<String, T>, D::Error> {
    struct Unique<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Unique<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a map with unique keys")
        }

        fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut result = BTreeMap::new();
            while let Some((key, value)) = map.next_entry()? {
                if result.insert(key, value).is_some() {
                    return Err(de::Error::custom("duplicate producer evidence entry"));
                }
            }
            Ok(result)
        }
    }
    d.deserialize_map(Unique(std::marker::PhantomData))
}

fn hex(s: &str, sizes: &[usize]) -> bool {
    sizes.contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn read_evidence(
    comparison: &Comparison,
    configured: &RunPin,
    role: Role,
    snapshot: &str,
) -> Result<RunEvidence, Box<Finding>> {
    let unknown = |code, detail| {
        Box::new(Finding {
            role: Some(role.name()),
            ..Finding::new(code, detail, EvidenceStatus::Unknown)
        })
    };
    if !valid_id(&configured.run_id)
        || !hex(&configured.build_sha256, &[64])
        || !hex(&configured.source_revision, &[40, 64])
        || !hex(&configured.artifact.sha256, &[64])
    {
        return Err(unknown(
            "invalid_run_pin",
            "Expected run ID, executable SHA-256, immutable revision and artifact SHA-256",
        ));
    }
    let bytes = read(&configured.artifact.path, MAX_ARTIFACT_BYTES).map_err(|_| {
        unknown(
            "artifact_unavailable",
            "Cannot read local pinned producer artifact within the 512 KiB limit",
        )
    })?;
    if digest(&bytes) != configured.artifact.sha256 {
        return Err(unknown(
            "artifact_sha256_mismatch",
            "Producer artifact bytes do not match the request pin",
        ));
    }
    // Errors can contain unknown property names and values, including accidental secrets.
    let observed: RunEvidence = serde_json::from_slice(&bytes).map_err(|_| {
        unknown(
            "malformed_artifact",
            "Producer artifact does not conform to the evidence schema",
        )
    })?;
    if observed.version != 1
        || observed.comparison_id != comparison.id
        || observed.role != role
        || observed.run_id != configured.run_id
        || observed.build_sha256 != configured.build_sha256
        || observed.source_revision != configured.source_revision
        || observed.context_sha256 != comparison.context_sha256
        || observed.source_snapshot_sha256 != snapshot
    {
        return Err(unknown(
            "stale_or_wrong_producer",
            "Artifact version, role, run, context, executable, revision or source snapshot differs from the expected identity",
        ));
    }
    Ok(observed)
}

pub(super) fn compare(policy: &Convention, pair: &Comparison, report: &mut Report) {
    if !valid_id(&pair.id)
        || !hex(&pair.context_sha256, &[64])
        || pair.left.run_id == pair.right.run_id
    {
        report.findings.push(Finding::new(
            "invalid_pair",
            "Expected comparison ID, context SHA-256 and distinct run IDs",
            EvidenceStatus::Unknown,
        ));
        return;
    }
    let left = audit_run(policy, pair, &pair.left, Role::Left, report);
    let right = audit_run(policy, pair, &pair.right, Role::Right, report);
    let (Some(left), Some(right)) = (left, right) else {
        return;
    };
    for id in policy.keys.keys() {
        if let (Some(l), Some(r)) = (left.get(id), right.get(id))
            && l != r
        {
            report.findings.push(Finding {
                key: Some(id.clone()),
                ..Finding::new(
                    "effective_parity_mismatch",
                    "The two verified effective values differ in canonical units",
                    EvidenceStatus::Mismatch,
                )
            });
        }
    }
    report.pair_verified = true;
}

fn audit_run(
    policy: &Convention,
    pair: &Comparison,
    expected: &RunPin,
    role: Role,
    report: &mut Report,
) -> Option<BTreeMap<String, Value>> {
    let observed = match read_evidence(pair, expected, role, &report.source_snapshot_sha256) {
        Ok(observed) => observed,
        Err(finding) => {
            report.findings.push(*finding);
            return None;
        }
    };
    let mut summary = RunSummary {
        run_id: expected.run_id.clone(),
        build_sha256: expected.build_sha256.clone(),
        source_revision: expected.source_revision.clone(),
        artifact_sha256: expected.artifact.sha256.clone(),
        winning_sources: BTreeMap::new(),
    };
    if observed.keys.keys().any(|id| !policy.keys.contains_key(id)) {
        report.findings.push(Finding {
            role: Some(role.name()),
            ..Finding::new(
                "undeclared_key",
                "Producer reported a key outside the declared policy",
                EvidenceStatus::Unknown,
            )
        });
    }
    let mut effective = BTreeMap::new();
    for (id, key) in &policy.keys {
        let mut review = KeyReview {
            id,
            key,
            role,
            report,
        };
        match observed.keys.get(id) {
            Some(value) => {
                if review.audit(value) {
                    summary
                        .winning_sources
                        .insert(id.clone(), value.winner.clone());
                    effective.insert(id.clone(), value.effective.value.clone());
                }
            }
            None => review.find(
                "missing_key",
                "Required key is absent from producer artifact",
                EvidenceStatus::Unknown,
                None,
            ),
        }
    }
    report.runs.insert(role.name(), summary);
    Some(effective)
}

struct KeyReview<'a> {
    id: &'a str,
    key: &'a Key,
    role: Role,
    report: &'a mut Report,
}

impl KeyReview<'_> {
    fn find(
        &mut self,
        code: &'static str,
        detail: &'static str,
        status: EvidenceStatus,
        consumer: Option<&str>,
    ) {
        self.report.findings.push(Finding {
            key: Some(self.id.into()),
            role: Some(self.role.name()),
            consumer: consumer.map(str::to_owned),
            ..Finding::new(code, detail, status)
        });
    }

    fn audit(&mut self, evidence: &KeyEvidence) -> bool {
        let size_before = self.report.findings.len();
        if !valid_value(
            &evidence.effective,
            self.id,
            &self.key.unit,
            self.key.value_type,
        ) {
            self.find(
                "effective_contract_mismatch",
                "Resolved semantic key, unit or value type differs from the policy",
                EvidenceStatus::Mismatch,
                None,
            );
        }
        if !valid_resolution(&self.report.keys[self.id], evidence) {
            self.find("invalid_resolution", "Source precedence, selected source or resolver location differs from the policy, or the loader rejected an input", EvidenceStatus::Unknown, None);
        } else if evidence.winner == "default"
            && self.report.keys[self.id]
                .default_value
                .as_ref()
                .is_some_and(|value| value != &evidence.effective.value)
        {
            self.find(
                "default_value_mismatch",
                "The producer's effective default differs from the typed canonical source value",
                EvidenceStatus::Mismatch,
                None,
            );
        }
        if evidence
            .consumers
            .keys()
            .any(|name| !self.key.consumers.contains_key(name))
        {
            self.find(
                "undeclared_consumer",
                "Producer reported an undeclared consumer",
                EvidenceStatus::Unknown,
                None,
            );
        }
        for (name, sites) in &self.key.consumers {
            let Some(consumption) = evidence.consumers.get(name) else {
                self.find(
                    "missing_consumer",
                    "Required consumer did not report an observation",
                    EvidenceStatus::Unknown,
                    Some(name),
                );
                continue;
            };
            self.report.consumers_checked += 1;
            let locations = &self.report.keys[self.id].consumers[name];
            let (boundary, location) = match self.role {
                Role::Left => (&sites.left, locations.left.as_ref()),
                Role::Right => (&sites.right, locations.right.as_ref()),
            };
            if !consumption.observed_at.matches(location) {
                self.find(
                    "consumer_location_mismatch",
                    "Observation location differs from the declared consumer boundary",
                    EvidenceStatus::Unknown,
                    Some(name),
                );
            }
            if !consumed_matches(
                consumption,
                boundary,
                self.id,
                self.key,
                &evidence.effective.value,
            ) {
                self.find("consumed_contract_mismatch", "Consumed semantic key, unit or value differs from the declared transform of the effective value", EvidenceStatus::Mismatch, Some(name));
            }
        }
        self.report.findings.len() == size_before
    }
}

fn valid_resolution(key: &super::source::KeyReport, evidence: &KeyEvidence) -> bool {
    if evidence.used_error_fallback
        || evidence.present_sources.first().map(String::as_str) != Some("default")
        || evidence.present_sources.last() != Some(&evidence.winner)
    {
        return false;
    }
    let mut routes = key.override_precedence.iter();
    let mut location = key.default_source.as_ref();
    for id in evidence.present_sources.iter().skip(1) {
        let Some(route) = routes.find(|r| &r.id == id) else {
            return false;
        };
        location = route.location.as_ref();
    }
    evidence.resolved_at.matches(location)
}

fn valid_value(value: &TypedValue, key: &str, unit: &str, value_type: ValueType) -> bool {
    value.semantic_key == key && value.unit == unit && value_type.matches(&value.value)
}

fn consumed_matches(
    consumption: &Consumption,
    boundary: &Boundary,
    id: &str,
    key: &Key,
    effective: &Value,
) -> bool {
    let value = &consumption.consumed;
    match &boundary.transform {
        Transform::Identity => {
            valid_value(value, id, &key.unit, key.value_type) && &value.value == effective
        }
        Transform::MultiplyInteger { factor, unit } => {
            valid_value(value, id, unit, key.value_type)
                && effective
                    .as_i64()
                    .and_then(|x| x.checked_mul(*factor))
                    .is_some_and(|x| Some(x) == value.value.as_i64())
        }
    }
}
