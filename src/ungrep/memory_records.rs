//! Typed projections over the existing ACS graph; imported assertions never grant effects.
use super::{hash, store};
use cognitive_core::{Id, Origin, Provenance};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub path: String,
    pub sha256: String,
    /// UTF-8 byte range, half open. Whole-file hash also binds all omitted bytes.
    pub start: usize,
    pub end: usize,
}
impl Binding {
    pub fn read(&self, root: &Path) -> Result<String, String> {
        store::relative(&self.path)?;
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Memory binding requires SHA-256".into());
        }
        let path = root.join(&self.path);
        store::contained(root, &path)?;
        let bytes = store::read(&path, 1024 * 1024)?;
        if hash(&bytes) != self.sha256 {
            return Err(format!("Memory evidence stale: {}", self.path));
        }
        let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        text.get(self.start..self.end)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Memory evidence requires a nonempty UTF-8 byte range".into())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "availability", rename_all = "snake_case", deny_unknown_fields)]
pub enum ObservedTime {
    Known { utc: String },
    Unavailable { reason: String },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Semantic,
    Episodic,
    Procedural,
    Prospective,
    Corrective,
    HumanIntent,
    Hypothesis,
}
pub const KINDS: [Kind; 7] = [
    Kind::Semantic,
    Kind::Episodic,
    Kind::Procedural,
    Kind::Prospective,
    Kind::Corrective,
    Kind::HumanIntent,
    Kind::Hypothesis,
];
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CriterionStatus {
    Pass,
    Fail,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub name: String,
    pub status: CriterionStatus,
    pub evidence: Binding,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    ProcessFailed,
    CriterionFailed,
    GoalVerified,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenStatus {
    Open,
    Blocked,
    Resolved,
    Superseded,
}
/// The taxonomy is versioned and multirole. Unknown purpose is explicit, never guessed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
pub enum EntityRole {
    Constant {
        purposes: BTreeSet<ConstantPurpose>,
        units: Option<String>,
    },
    Function {
        purposes: BTreeSet<FunctionPurpose>,
    },
    Resource {
        name: String,
    },
    Unknown {
        reason: String,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConstantPurpose {
    Limit,
    Timeout,
    Conversion,
    Default,
    Sentinel,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FunctionPurpose {
    Validation,
    Mutation,
    Query,
    Orchestration,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityAnnotation {
    pub taxonomy_revision: u32,
    pub entity: String,
    pub source: Binding,
    pub roles: Vec<EntityRole>,
    /// Imported/annotated purpose is distinct from parser-observed syntax.
    pub basis: AnnotationBasis,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationBasis {
    ExplicitSource,
    ImportedAssertion,
    Inferred,
}
/// Identifies the role of a source-verified human utterance without superseding a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentKind {
    Goal,
    Feedback,
}

/// Exact host occurrence, scoped before a quote can acquire human authority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanOccurrence {
    pub thread: String,
    pub turn: String,
    /// Explicit native focus actor for a child occurrence. Root can omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Content {
    Semantic {
        claim: String,
        counterevidence: Vec<Binding>,
    },
    Episodic {
        trace: Id,
        operation: Id,
        attempt: Id,
        action: String,
        outcome: Outcome,
        criteria: Vec<Criterion>,
    },
    Procedural {
        applicability: String,
        prerequisites: Vec<String>,
        steps: Vec<String>,
        checks: Vec<String>,
        failure_exits: Vec<String>,
        verified_episode: Id,
    },
    Prospective {
        goal: String,
        hypothesis: String,
        next_check: String,
        status: OpenStatus,
        operation: Option<Id>,
        effect_unknown: bool,
    },
    Corrective {
        exact_text: String,
        authority: Binding,
        supersedes: Vec<Id>,
    },
    HumanIntent {
        intent: IntentKind,
        occurrence: HumanOccurrence,
        exact_text: String,
        authority: Binding,
    },
    Hypothesis {
        claim: String,
        next_check: String,
        status: OpenStatus,
        counterevidence: Vec<Binding>,
    },
}
impl Content {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Semantic { .. } => Kind::Semantic,
            Self::Episodic { .. } => Kind::Episodic,
            Self::Procedural { .. } => Kind::Procedural,
            Self::Prospective { .. } => Kind::Prospective,
            Self::Corrective { .. } => Kind::Corrective,
            Self::HumanIntent { .. } => Kind::HumanIntent,
            Self::Hypothesis { .. } => Kind::Hypothesis,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub schema_revision: u32,
    pub id: Id,
    pub project: String,
    /// Applicability scope, not the original task ID; permits a later matched task.
    pub scope: String,
    pub task: Id,
    pub compartment: Id,
    pub additional_compartments: BTreeSet<Id>,
    pub source_envelope: Binding,
    pub observed_at: ObservedTime,
    pub recorded_at: ObservedTime,
    pub provenance: Provenance,
    pub summary: String,
    pub evidence: Vec<Binding>,
    pub preconditions: BTreeSet<String>,
    /// None means historically captured only; current applicability remains unknown.
    pub verified_snapshot: Option<String>,
    pub external_freshness_required: bool,
    pub entities: Vec<EntityAnnotation>,
    pub content: Content,
}
fn nonempty(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 4000
}
impl Record {
    /// Returns an exact quotation and its binding for human-authored content.
    pub(crate) fn human_source(&self) -> Option<(&str, &Binding)> {
        match &self.content {
            Content::HumanIntent {
                exact_text,
                authority,
                ..
            }
            | Content::Corrective {
                exact_text,
                authority,
                ..
            } => Some((exact_text, authority)),
            _ => None,
        }
    }

    pub fn bindings(&self) -> Vec<&Binding> {
        let mut refs = vec![&self.source_envelope];
        refs.extend(&self.evidence);
        refs.extend(self.entities.iter().map(|e| &e.source));
        match &self.content {
            Content::Corrective { authority, .. } | Content::HumanIntent { authority, .. } => {
                refs.push(authority);
            }
            Content::Episodic { criteria, .. } => refs.extend(criteria.iter().map(|c| &c.evidence)),
            Content::Semantic {
                counterevidence, ..
            }
            | Content::Hypothesis {
                counterevidence, ..
            } => refs.extend(counterevidence),
            _ => {}
        }
        refs
    }
    pub fn validate(&self) -> Result<(), String> {
        self.provenance.validate().map_err(|e| e.to_string())?;
        if self.schema_revision != 1
            || !nonempty(&self.project)
            || !nonempty(&self.scope)
            || !nonempty(&self.summary)
            || self.evidence.is_empty()
            || self.evidence.len() > 16
            || self.entities.len() > 16
            || self.additional_compartments.len() > 8
            || self.preconditions.len() > 16
            || self.preconditions.iter().any(|s| !nonempty(s))
        {
            return Err("Memory record requires schema1, bounded scope, summary, evidence and preconditions".into());
        }
        for time in [&self.observed_at, &self.recorded_at] {
            let valid = match time {
                ObservedTime::Known { utc } => {
                    utc.len() == 20
                        && utc.ends_with('Z')
                        && chrono::DateTime::parse_from_rfc3339(utc).is_ok()
                }
                ObservedTime::Unavailable { reason } => nonempty(reason),
            };
            if !valid {
                return Err(
                    "Memory time requires UTC RFC3339 seconds or explicit unavailable reason"
                        .into(),
                );
            }
        }
        for e in &self.entities {
            if e.taxonomy_revision != 1
                || !nonempty(&e.entity)
                || e.roles.is_empty()
                || e.roles.len() > 8
            {
                return Err(
                    "Entity taxonomy revision1 requires exact entity/source and 1..8 roles".into(),
                );
            }
            for role in &e.roles {
                let valid = match role {
                    EntityRole::Constant { purposes, units } => {
                        !purposes.is_empty() && units.as_ref().is_none_or(|s| nonempty(s))
                    }
                    EntityRole::Function { purposes } => !purposes.is_empty(),
                    EntityRole::Resource { name } => nonempty(name),
                    EntityRole::Unknown { reason } => nonempty(reason),
                };
                if !valid {
                    return Err("Entity roles require explicit purposes or unknown reason".into());
                }
            }
        }
        let valid = match &self.content {
            Content::Semantic { claim, .. } => nonempty(claim),
            Content::Episodic {
                action,
                outcome,
                criteria,
                ..
            } => {
                nonempty(action)
                    && criteria.len() <= 16
                    && criteria.iter().all(|c| nonempty(&c.name))
                    && match outcome {
                        Outcome::GoalVerified => {
                            !criteria.is_empty()
                                && criteria.iter().all(|c| c.status == CriterionStatus::Pass)
                        }
                        Outcome::CriterionFailed => {
                            criteria.iter().any(|c| c.status == CriterionStatus::Fail)
                        }
                        Outcome::ProcessFailed | Outcome::Unknown => true,
                    }
            }
            Content::Procedural {
                applicability,
                prerequisites,
                steps,
                checks,
                failure_exits,
                ..
            } => {
                nonempty(applicability)
                    && [prerequisites, steps, checks, failure_exits]
                        .iter()
                        .all(|v| !v.is_empty() && v.len() <= 16 && v.iter().all(|s| nonempty(s)))
            }
            Content::Prospective {
                goal,
                hypothesis,
                next_check,
                operation,
                effect_unknown,
                status,
            } => {
                [goal, hypothesis, next_check].iter().all(|s| nonempty(s))
                    && (!effect_unknown
                        || (operation.is_some()
                            && matches!(status, OpenStatus::Open | OpenStatus::Blocked)))
            }
            Content::Corrective {
                exact_text,
                supersedes,
                ..
            } => {
                nonempty(exact_text)
                    && !supersedes.is_empty()
                    && supersedes.len() <= 16
                    && supersedes.iter().collect::<BTreeSet<_>>().len() == supersedes.len()
                    && matches!(self.provenance.origin, Origin::User { .. })
            }
            Content::HumanIntent {
                exact_text,
                authority,
                occurrence,
                ..
            } => {
                !exact_text.trim().is_empty()
                    && exact_text.len() <= 65_536
                    && [&occurrence.thread, &occurrence.turn]
                        .into_iter()
                        .chain(occurrence.actor.as_ref())
                        .all(|value| {
                            !value.is_empty()
                                && value.len() <= 128
                                && !value.chars().any(char::is_control)
                        })
                    && authority.path == self.source_envelope.path
                    && authority.sha256 == self.source_envelope.sha256
                    && self.source_envelope.start <= authority.start
                    && self.source_envelope.end >= authority.end
                    && matches!(self.provenance.origin, Origin::User { .. })
            }
            Content::Hypothesis {
                claim, next_check, ..
            } => nonempty(claim) && nonempty(next_check),
        };
        if !valid {
            return Err("Invalid typed memory content/outcome/authority contract".into());
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssociationKind {
    SharedContext,
    Requires,
    CorrectedBy,
    Contradicts,
    CausalHypothesis,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Association {
    pub from: Id,
    pub to: Id,
    pub kind: AssociationKind,
    pub basis: AnnotationBasis,
    pub evidence: Binding,
    pub explanation: String,
}
