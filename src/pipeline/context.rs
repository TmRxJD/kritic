//! Activate existing evidence; never synthesize architecture or caller-authored receipts.
use super::intake::Submit;
use crate::{config::Config, kev::Decider};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};

pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub path: PathBuf,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub version: u32,
    pub policy_ref: String,
    pub authority_ref: String,
    pub original_prompt_sha256: String,
    pub root: PathBuf,
    pub compartments: Vec<String>,
    pub context_max_bytes: usize,
    pub contracts: Vec<Pin>,
    pub known_failures: Vec<Pin>,
    pub unknowns: Vec<String>,
    #[serde(default)]
    pub execution: Option<super::execution::ExecutionPolicy>,
    /// Generate a source-bound, deterministic builder review before admitting edits.
    #[serde(default)]
    pub builder_review: Option<crate::builder::RequiredReview>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub snapshot: String,
    pub task_focus: String,
    pub active_compartments: Vec<String>,
    pub dependency_pins: Vec<Pin>,
    pub contracts: Vec<Pin>,
    pub known_failures: Vec<Pin>,
    pub unknowns: Vec<String>,
    pub packet: Value,
    pub sha256: String,
    pub freshness: String,
    pub dependency_coupling: String,
}

/// Reject links/reparse components before any file access. This is cooperative,
/// not protection against concurrent replacement by another filesystem writer.
pub fn local(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("pipeline requires absolute local paths".into());
    }
    let text = path.to_string_lossy();
    let extended_local = text.strip_prefix("\\\\?\\").is_some_and(|s| {
        s.as_bytes().get(1) == Some(&b':')
            && s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
    });
    if (text.starts_with("\\\\") && !extended_local) || text.starts_with("//") {
        return Err("pipeline refuses network/device paths".into());
    }
    for ancestor in path.ancestors() {
        if let Ok(metadata) = std::fs::symlink_metadata(ancestor) {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes() & 0x400 != 0 {
                    return Err("pipeline refuses reparse paths".into());
                }
            }
            if metadata.file_type().is_symlink() {
                return Err("pipeline refuses symlink paths".into());
            }
        }
    }
    path.canonicalize().map_err(|e| e.to_string())
}

pub fn read(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    let path = local(path)?;
    let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("pipeline input must be a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err(format!(
            "pipeline file exceeds {max} bytes: {}",
            path.display()
        ));
    }
    Ok(bytes)
}

impl Pin {
    pub fn verify(&self) -> Result<(), String> {
        if digest(&read(&self.path, 32 * 1024 * 1024)?) != self.sha256 {
            return Err(format!("stale context dependency: {}", self.path.display()));
        }
        Ok(())
    }
}

pub fn policy(cfg: &Config, submit: &Submit) -> Result<(Policy, Pin), String> {
    let path = cfg.home.join("pipeline-policy.json");
    let raw = read(&path, 65536)?;
    let p: Policy = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if p.version != 1
        || p.policy_ref != submit.policy_ref
        || p.authority_ref != submit.source.authority_ref
        || p.original_prompt_sha256 != digest(submit.source.original_prompt.as_bytes())
    {
        return Err("authorization_required: configured policy must bind exact source authority and prompt bytes".into());
    }
    let root = local(&p.root)?;
    if local(Path::new(&submit.interpretation.scope.cwd))? != root {
        return Err("scope_denied: context cwd differs from configured root".into());
    }
    for path in &submit.interpretation.scope.read {
        if !local(Path::new(path))?.starts_with(&root) {
            return Err("scope_denied: read path escapes configured root".into());
        }
    }
    if p.compartments.is_empty()
        || p.compartments.len() > 8
        || !(2000..=16000).contains(&p.context_max_bytes)
        || p.contracts.len() > 16
        || p.known_failures.len() > 16
        || p.unknowns.len() > 32
    {
        return Err("invalid context policy bounds".into());
    }
    for pin in p.contracts.iter().chain(&p.known_failures) {
        pin.verify()?;
    }
    Ok((
        p,
        Pin {
            path,
            sha256: digest(&raw),
        },
    ))
}

pub async fn reconstruct<D: Decider>(
    submit: &Submit,
    p: &Policy,
    policy_pin: Pin,
    decider: &D,
) -> Result<Receipt, String> {
    let packet = crate::ungrep::context::execute(
        crate::ungrep::context::Request {
            base_dir: submit.interpretation.scope.cwd.clone(),
            compartments: p.compartments.clone(),
            question: None,
            use_kev: false,
            max_bytes: p.context_max_bytes,
        },
        decider,
    )
    .await?;
    if packet.compartments.is_empty() || packet.supporting_observations.is_empty() {
        return Err(
            "context_missing: selected compartments require source-backed observations".into(),
        );
    }
    let result_path = local(Path::new(&packet.full_result))?;
    if !result_path.starts_with(local(&p.root)?) {
        return Err("scope_denied: ACS artifact escapes configured repository".into());
    }
    let model_path = result_path
        .parent()
        .ok_or("context model parent absent")?
        .join("model.json");
    let raw = read(&model_path, 32 * 1024 * 1024)?;
    let model: crate::ungrep::Model = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if model.snapshot != packet.snapshot {
        return Err("context model snapshot changed during reconstruction".into());
    }
    let mut pins = vec![
        policy_pin,
        Pin {
            path: model_path,
            sha256: digest(&raw),
        },
    ];
    pins.push(Pin {
        path: p.root.join(&model.manifest_path),
        sha256: model.config_hash.clone(),
    });
    for (path, sha256) in &model.source_inventory {
        pins.push(Pin {
            path: p.root.join(path),
            sha256: sha256.clone(),
        });
    }
    // The existing verifier has already checked Researcher and companion pins.
    // Retain their actual binding, not an independently invented receipt schema.
    let research = serde_json::to_value(&model.research).map_err(|e| e.to_string())?;
    let research_pin: Pin =
        serde_json::from_value(research["plan"].clone()).map_err(|e| e.to_string())?;
    let research_raw = read(&research_pin.path, 1_000_000)?;
    let plan: Value = serde_json::from_slice(&research_raw).map_err(|e| e.to_string())?;
    let source_pins: BTreeMap<String, Pin> =
        serde_json::from_value(plan["pins"].clone()).map_err(|e| e.to_string())?;
    pins.push(research_pin);
    pins.extend(source_pins.into_values());
    pins.extend(p.contracts.iter().chain(&p.known_failures).cloned());
    for pin in &pins {
        pin.verify()?;
    }
    let mut packet = serde_json::to_value(packet).map_err(|e| e.to_string())?;
    let contract_evidence: Result<Vec<_>, String> = p
        .contracts
        .iter()
        .chain(&p.known_failures)
        .map(|pin| {
            let bytes = read(&pin.path, 16000)?;
            Ok(json!({"source":pin,"text":std::str::from_utf8(&bytes).map_err(|e|e.to_string())?}))
        })
        .collect();
    packet["contract_and_failure_evidence"] = json!(contract_evidence?);
    packet["selection_rationale"] = json!(
        "Operator-selected bounded relevant compartments; inactive compartment facts excluded. Selection is not a relevance probability or host-provider enforcement."
    );
    packet["recipes"] = json!({"status":"unknown","reason":"Existing activation API exposes no verified reusable recipe corpus"});
    if serde_json::to_vec(&packet)
        .map_err(|e| e.to_string())?
        .len()
        > 65536
    {
        return Err(
            "context packet exceeds 64 KiB including pinned contract/failure evidence".into(),
        );
    }
    let hash = crate::jobs::store::hash(
        &json!({"packet":packet,"dependencies":pins,"focus":submit.interpretation.goal}),
    )?;
    Ok(Receipt { snapshot: model.snapshot, task_focus: submit.interpretation.goal.clone(), active_compartments: p.compartments.clone(), dependency_pins: pins, contracts: p.contracts.clone(), known_failures: p.known_failures.clone(), unknowns: p.unknowns.iter().cloned().chain(["Runtime correctness and external effects are not established by architecture evidence".into()]).collect(), packet, sha256: hash, freshness: "verified_at_context_stage; recheck before dependent progression".into(), dependency_coupling: "whole_corpus_conservative; granular invalidation deferred".into() })
}

impl Receipt {
    pub fn changed_dependencies(&self) -> Vec<String> {
        self.dependency_pins
            .iter()
            .filter_map(|p| p.verify().err())
            .collect()
    }
}
