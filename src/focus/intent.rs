//! Activate scoped, source-verified ACS records and confirm the goal in continuity.
use super::{IntentRequest, Scope, bounded_key, seal};
use crate::continuity::{CodexHookOccurrence, FactKind, ledger};
use crate::ungrep::{
    memory_context::{self, Applicability},
    memory_records::{Content, IntentKind},
};
use cognitive_core::Id;
use schemars::JsonSchema;
use serde::Serialize;
use std::{collections::BTreeSet, path::Path};

#[derive(Debug, Serialize, JsonSchema)]
pub struct Quote {
    pub record_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exact_text: Option<String>,
    pub source_path: String,
    pub source_sha256: String,
    pub source_start: usize,
    pub source_end: usize,
    pub role: &'static str,
}
#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct Intent {
    pub goal: Option<Quote>,
    pub feedback: Vec<Quote>,
    pub prospective_ids: Vec<String>,
    pub relevant_feedback: BTreeSet<String>,
    pub memory_sha256: Option<String>,
    pub memory_generation: Option<u64>,
    pub ledger_sha256: Option<String>,
    pub gaps: Vec<String>,
}

impl Intent {
    pub(super) fn elide_quotes(&mut self) {
        for quote in self.goal.iter_mut().chain(&mut self.feedback) {
            quote.exact_text = None;
        }
    }

    pub(super) fn pin(&self) -> Result<Option<String>, String> {
        self.memory_sha256
            .as_ref()
            .map(|memory| {
                seal(&(
                    memory,
                    &self.ledger_sha256,
                    &self.goal,
                    &self.relevant_feedback,
                ))
            })
            .transpose()
    }
}

pub(super) fn activate(
    root: &Path,
    scope: &Scope,
    q: Option<&IntentRequest>,
) -> Result<Intent, String> {
    let Some(q) = q else {
        return Ok(Intent {
            gaps: vec!["No reviewed original goal and compartment selection supplied".into()],
            ..Intent::default()
        });
    };
    if q.compartment_ids.is_empty()
        || q.compartment_ids.len() > 8
        || q.criterion_feedback_ids.len() > 16
        || q.preconditions.len() > 32
        || !bounded_key(&q.scope)
        || !bounded_key(&q.goal_id)
        || q.preconditions
            .iter()
            .chain(q.criterion_feedback_ids.iter())
            .any(|s| !bounded_key(s))
    {
        return Err(
            "Focus intent requires bounded memory identity and explicit compartments".into(),
        );
    }
    let path = &q.goal_ledger.path;
    if Path::new(path).is_absolute() || path.contains([':', '\\']) {
        return Err("Focus continuity ledger must be workspace-relative".into());
    }
    let anchor = ledger::inspect_focus(root, &q.goal_ledger, &scope.task)?;
    let ledger_entry = anchor
        .ledger
        .entries
        .iter()
        .find(|record| record.id == q.goal_id && matches!(record.kind, FactKind::Requirement))
        .ok_or("Focus original goal ID missing from reviewed continuity requirement ledger")?;
    let mut seeds = vec![Id::new(q.goal_id.clone()).map_err(|e| e.to_string())?];
    seeds.extend(
        q.criterion_feedback_ids
            .iter()
            .cloned()
            .map(Id::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?,
    );
    let acs = memory_context::focus_selection(
        &memory_context::Request {
            base_dir: crate::continuity::evidence::export_path(root),
            scope: q.scope.clone(),
            compartments: q
                .compartment_ids
                .iter()
                .cloned()
                .map(Id::new)
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?,
            seeds,
            current_preconditions: q.preconditions.clone(),
            max_records: 32,
            max_examined: 6144,
            max_depth: 1,
            max_bytes: 64_000,
        },
        &scope.task,
    )?;
    let mut intent = Intent {
        memory_sha256: Some(acs.memory_sha256),
        memory_generation: Some(acs.generation),
        ledger_sha256: Some(q.goal_ledger.sha256.clone()),
        gaps: acs.gaps,
        ..Intent::default()
    };
    for selected in &acs.records {
        if selected.record.project != scope.project {
            continue;
        }
        let record_id = selected.record.id.to_string();
        if matches!(
            &selected.record.content,
            Content::Prospective {
                status: crate::ungrep::memory_records::OpenStatus::Open
                    | crate::ungrep::memory_records::OpenStatus::Blocked,
                ..
            }
        ) && selected.record.task.as_str() == scope.task
            && matches!(
                selected.applicability,
                Applicability::SourceVerified | Applicability::Historical
            )
        {
            intent.prospective_ids.push(record_id);
            continue;
        }
        if selected.applicability != Applicability::SourceVerified {
            continue;
        }
        let (exact_text, authority, role) = match &selected.record.content {
            Content::HumanIntent {
                intent: IntentKind::Goal,
                exact_text,
                authority,
                occurrence,
            } if record_id == q.goal_id
                && exact_text == &ledger_entry.quote
                && ledger_entry.event_id == format!("turn:{}", occurrence.turn)
                && matches!(anchor.source_occurrences.get(&record_id),
                    Some((source, session)) if source == &authority.sha256 && session == &occurrence.thread) =>
            {
                (exact_text, authority, "original_goal")
            }
            Content::HumanIntent {
                intent: IntentKind::Feedback,
                exact_text,
                authority,
                occurrence,
            } if (occurrence.thread == scope.thread
                    && CodexHookOccurrence::matches_actor(&scope.actor, &occurrence.thread, occurrence.actor.as_deref()))
                || anchor.ledger.entries.iter().any(|entry|
                entry.id == record_id && matches!(entry.kind, FactKind::Feedback)
                    && entry.quote == *exact_text && entry.event_id == format!("turn:{}", occurrence.turn)
                    && matches!(anchor.source_occurrences.get(&record_id),
                        Some((source, session)) if source == &authority.sha256 && session == &occurrence.thread)
            ) => (exact_text, authority, "additive_feedback"),
            Content::Corrective {
                exact_text,
                authority,
                ..
            } if anchor.ledger.entries.iter().any(|entry| entry.id == record_id
                && matches!(entry.kind, FactKind::Correction) && entry.quote == *exact_text)
                => (exact_text, authority, "accepted_correction"),
            _ => continue,
        };
        let quote = Quote {
            record_id: record_id.clone(),
            exact_text: Some(exact_text.clone()),
            source_path: authority.path.clone(),
            source_sha256: authority.sha256.clone(),
            source_start: authority.start,
            source_end: authority.end,
            role,
        };
        if role == "original_goal" {
            intent.goal = Some(quote);
        } else {
            if q.criterion_feedback_ids.contains(&record_id) {
                intent.relevant_feedback.insert(record_id);
            }
            intent.feedback.push(quote);
        }
    }
    if intent.goal.is_none() {
        intent.gaps.push("Original goal did not match both the continuity ledger and currently applicable ACS authority".into());
    }
    if intent.relevant_feedback != q.criterion_feedback_ids {
        intent
            .gaps
            .push("Some requested feedback lacks active exact source coverage".into());
    }
    Ok(intent)
}
