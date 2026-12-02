//! Source-bound Researcher evidence uses the full standalone WSNH plan, never a second receipt schema.
use super::{Manifest, Request, hash, store};
use crate::companions::{self, Pin, Verified};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Binding {
    pub plan: Pin,
    pub home: PathBuf,
    pub companions: String,
}
pub struct Validated {
    pub binding: Binding,
    plan: Value,
}
const REPAIR: &str = "Ungrep requires current applied Researcher evidence: supply the full existing WSNH v1 plan at research_plan (default .kritic/research.json), pin current authority and the exact corpus, then rerun analysis. Prior observations without provenance remain unverified; preserve their snapshots.";
fn error(message: impl std::fmt::Display) -> String {
    format!("{message}. {REPAIR}")
}

pub async fn load(request: &Request, home: &Path) -> Result<Validated, String> {
    load_with_plan(request, home, None).await
}

pub(super) async fn load_with_plan(
    request: &Request,
    home: &Path,
    override_plan: Option<&Pin>,
) -> Result<Validated, String> {
    let deps = companions::require(home).await?;
    let root = Path::new(&request.base_dir).canonicalize().map_err(error)?;
    let config = request
        .config_path
        .as_deref()
        .unwrap_or(".kritic/ungrep.toml");
    store::relative(config)?;
    store::contained(&root, &root.join(config))?;
    let bytes = store::read(&root.join(config), 65536)?;
    let manifest: Manifest =
        toml::from_str(std::str::from_utf8(&bytes).map_err(error)?).map_err(error)?;
    store::relative(&manifest.research_plan)?;
    let path = override_plan.map_or_else(|| root.join(&manifest.research_plan), |p| p.path.clone());
    if let Some(pin) = override_plan {
        pin.read().map_err(error)?;
    }
    store::contained(&root, &path)?;
    let bytes = store::read(&path, 1_000_000).map_err(error)?;
    let plan: Value = serde_json::from_slice(&bytes).map_err(error)?;
    deps.validate_plan(&plan).await.map_err(error)?;
    authorities(&plan, &deps)?;
    Ok(Validated {
        binding: Binding {
            plan: Pin {
                path,
                sha256: hash(&bytes),
            },
            home: home.to_owned(),
            companions: deps.identity().into(),
        },
        plan,
    })
}
fn authorities(plan: &Value, deps: &Verified) -> Result<(), String> {
    if plan
        .pointer("/research/disposition")
        .and_then(Value::as_str)
        != Some("applied")
    {
        return Err(error(
            "not_applicable does not authorize Ungrep evidence discovery",
        ));
    }
    for (role, expected) in [
        ("researcher", deps.researcher()),
        ("wsnh_skill", deps.wsnh_skill()),
    ] {
        let id = plan["authority"][role]
            .as_str()
            .ok_or_else(|| error(format!("missing {role} authority")))?;
        let actual: Pin = serde_json::from_value(plan["pins"][id].clone()).map_err(error)?;
        actual.read().map_err(error)?;
        if actual.sha256 != expected.sha256
            || actual.path.canonicalize().map_err(error)?
                != expected.path.canonicalize().map_err(error)?
        {
            return Err(error(format!(
                "{role} authority differs from required companion"
            )));
        }
    }
    Ok(())
}
impl Validated {
    pub fn sources(
        &self,
        root: &Path,
        config_hash: &str,
        sources: &BTreeMap<String, (String, String)>,
    ) -> Result<(), String> {
        self.binding.plan.read().map_err(error)?;
        let inventory: BTreeMap<String, String> = sources
            .iter()
            .map(|(p, (h, _))| (p.clone(), h.clone()))
            .collect();
        let mut bound = BTreeMap::new();
        let mut config_bound = false;
        let ids = self
            .plan
            .pointer("/research/corpus")
            .and_then(Value::as_array)
            .ok_or_else(|| error("missing research corpus"))?;
        for id in ids {
            let id = id
                .as_str()
                .ok_or_else(|| error("invalid research corpus ID"))?;
            let pin: Pin = serde_json::from_value(self.plan["pins"][id].clone()).map_err(error)?;
            let raw = pin.read().map_err(error)?;
            let path = pin.path.canonicalize().map_err(error)?;
            if let Ok(relative) = path.strip_prefix(root) {
                let name = relative.to_string_lossy().replace('\\', "/");
                if inventory.contains_key(&name) {
                    bound.insert(name, pin.sha256.clone());
                }
            }
            // A bounded corpus snapshot is ordinary WSNH pinned evidence, not a separate research receipt.
            if let Ok(snapshot) = serde_json::from_slice::<Value>(&raw)
                && snapshot.get("root").and_then(Value::as_str) == root.to_str()
                && snapshot.get("config_sha256").and_then(Value::as_str) == Some(config_hash)
            {
                let declared: BTreeMap<String, String> =
                    serde_json::from_value(snapshot["source_inventory"].clone()).map_err(error)?;
                if declared != inventory {
                    return Err(error(
                        "research corpus snapshot is stale (changed/added/deleted source)",
                    ));
                }
                bound.extend(declared);
                config_bound = true;
            }
        }
        if bound != inventory || !config_bound {
            return Err(error(
                "research corpus must pin a snapshot containing exact canonical root, config_sha256 and current source_inventory",
            ));
        }
        Ok(())
    }
}
/// Reuse a previously validated artifact only while all identity and authority bindings remain current.
pub fn recheck(binding: Option<&Binding>) -> Result<(), String> {
    let b = binding.ok_or_else(|| {
        error("legacy repository mind has no Researcher provenance (unverified; migration needed)")
    })?;
    let deps = companions::observe(&b.home)?;
    if deps.identity() != b.companions {
        return Err(error(
            "required companion identity changed; revalidate research and rerun analysis",
        ));
    }
    let raw = b.plan.read().map_err(error)?;
    let plan: Value = serde_json::from_slice(&raw).map_err(error)?;
    let pins = plan["pins"]
        .as_object()
        .ok_or_else(|| error("missing source pins"))?;
    for value in pins.values() {
        let pin: Pin = serde_json::from_value(value.clone()).map_err(error)?;
        pin.read().map_err(error)?;
    }
    authorities(&plan, &deps)
}
#[cfg(test)]
#[path = "research_tests.rs"]
pub(super) mod tests;
