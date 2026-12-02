use super::types::*;
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};
const PREVIOUS_EXTRACTOR: &str = "ungrep-rust-ast-v1";
const PREVIOUS_ANALYSIS_REVISION: u32 = 6;
pub const EXTRACTOR: &str = "ungrep-rust-ast-v2";
pub const ANALYSIS_REVISION: u32 = 7;

pub(super) fn current_analysis(model: &Model) -> bool {
    model.extractor == EXTRACTOR && model.analysis_revision == ANALYSIS_REVISION
}
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

pub fn relative(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.contains('\\')
        || Path::new(path)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!(
            "Ungrep requires a nonempty repository-relative path without traversal: {path}"
        ));
    }
    Ok(())
}
pub fn contained(root: &Path, path: &Path) -> Result<(), String> {
    let mut ancestor = path;
    while !ancestor.exists() {
        ancestor = ancestor
            .parent()
            .ok_or("Ungrep path has no existing ancestor")?;
    }
    if !ancestor
        .canonicalize()
        .map_err(|e| e.to_string())?
        .starts_with(root)
    {
        return Err("Ungrep path escapes repository".into());
    }
    Ok(())
}
pub fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    if fs::symlink_metadata(path)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_symlink()
    {
        return Err(format!("Ungrep refuses symlink file {}", path.display()));
    }
    let file = File::open(path).map_err(|e| format!("Ungrep read {}: {e}", path.display()))?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Ungrep input is not a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("Ungrep file budget exceeded: {}", path.display()));
    }
    Ok(bytes)
}
pub fn collect(root: &Path, m: &Manifest, coverage: &mut Coverage) -> Result<Vec<PathBuf>, String> {
    let mut todo = Vec::new();
    for p in &m.corpus {
        relative(p)?;
        let p = root.join(p);
        contained(root, &p)?;
        todo.push(p);
    }
    let mut result = BTreeSet::new();
    coverage.peak_frontier = todo.len();
    let mut visited = 0;
    while let Some(path) = todo.pop() {
        visited += 1;
        if visited > 4096 {
            return Err("Ungrep directory budget exceeded (4096 entries); narrow corpus".into());
        }
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("Ungrep corpus {}: {e}", path.display()))?;
        contained(root, &path)?;
        if meta.file_type().is_symlink() {
            coverage.unanalysed_files.push(
                path.strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
            coverage
                .gaps
                .push(format!("Symlink excluded: {}", path.display()));
            coverage.complete = false;
            continue;
        }
        let rel = path.strip_prefix(root).map_err(|e| e.to_string())?;
        if rel.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some(
                    ".git"
                        | ".kritic"
                        | "node_modules"
                        | "target"
                        | "dist"
                        | "build"
                        | "coverage"
                        | ".turbo"
                        | "graphify-out"
                )
            )
        }) {
            continue;
        }
        if meta.is_dir() {
            for entry in fs::read_dir(&path).map_err(|e| e.to_string())? {
                if visited + todo.len() >= 4096 {
                    return Err(
                        "Ungrep directory budget exceeded (4096 entries); narrow corpus".into(),
                    );
                }
                todo.push(entry.map_err(|e| e.to_string())?.path());
                coverage.peak_frontier = coverage.peak_frontier.max(todo.len());
            }
        } else if meta.is_file() {
            if path.extension().is_some_and(|e| e == "rs" || e == "md") {
                result.insert(path);
                if result.len() > 256 {
                    return Err("Ungrep source-file budget exceeded (256); narrow corpus".into());
                }
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                matches!(
                    e,
                    "ts" | "tsx"
                        | "js"
                        | "jsx"
                        | "py"
                        | "go"
                        | "cs"
                        | "cpp"
                        | "c"
                        | "h"
                        | "java"
                        | "rb"
                )
            }) {
                coverage.complete = false;
                coverage
                    .unanalysed_files
                    .push(rel.to_string_lossy().replace('\\', "/"));
                coverage
                    .gaps
                    .push(format!("Unsupported language: {}", rel.display()));
            }
        }
    }
    if result.is_empty() {
        return Err("Ungrep corpus contains no supported Rust source files".into());
    }
    Ok(result.into_iter().collect())
}
pub struct Storage {
    pub directory: PathBuf,
    pub previous: Option<Model>,
    pub relationships: Option<super::relationships::Index>,
    _lock: File,
}

/// Validate the declared corpus before activating knowledge; no analysis/model calls.
/// Partial syntax coverage stays partial; it never proves absence of runtime behavior.
pub fn verified_model(base_dir: &str) -> Result<Model, String> {
    verified_relationships(base_dir).map(|(model, _)| model)
}

pub(crate) fn verified_relationships(
    base_dir: &str,
) -> Result<(Model, Option<super::relationships::Index>), String> {
    let root = Path::new(base_dir)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let storage = Storage::open(&root)?;
    let model = storage.previous.as_ref().ok_or(
        "No repository mind; run architecture_critic or kritic ungrep with an explicit manifest",
    )?;
    super::research::recheck(model.research.as_ref())?;
    if !current_analysis(model) {
        return Err("Repository mind analysis revision is stale; run architecture_critic to refresh while preserving baseline/history".into());
    }
    let manifest_path = root.join(&model.manifest_path);
    contained(&root, &manifest_path)?;
    let bytes = read(&manifest_path, 65536)?;
    if super::hash(&bytes) != model.config_hash {
        return Err("Repository mind manifest is stale; run architecture_critic first".into());
    }
    let manifest: Manifest =
        toml::from_str(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let mut coverage = Coverage {
        complete: true,
        ..Coverage::default()
    };
    let files = collect(&root, &manifest, &mut coverage)?;
    let mut inventory = std::collections::BTreeMap::new();
    let mut remaining = MAX_BYTES;
    for file in files {
        let bytes = read(&file, remaining.min(manifest.max_file_bytes))?;
        remaining = remaining.saturating_sub(bytes.len() as u64);
        let path = file
            .strip_prefix(&root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        inventory.insert(path, super::hash(&bytes));
    }
    if inventory != model.source_inventory {
        return Err("Repository mind source inventory is stale (changed/added/deleted source); run architecture_critic first".into());
    }
    Ok((model.clone(), storage.relationships.clone()))
}
impl Storage {
    pub fn open(root: &Path) -> Result<Self, String> {
        let directory = root.join(".kritic/ungrep");
        contained(root, &directory)?;
        fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        let lockpath = directory.join("writer.lock");
        contained(root, &lockpath)?;
        if lockpath.exists()
            && fs::symlink_metadata(&lockpath)
                .map_err(|e| e.to_string())?
                .file_type()
                .is_symlink()
        {
            return Err("Ungrep writer lock is a symlink".into());
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lockpath)
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|e| format!("Ungrep model writer unavailable: {e}"))?;
        let pointer = directory.join("current.json");
        let mut relationships = None;
        let previous = if pointer.exists() {
            let p: serde_json::Value = serde_json::from_slice(&read(&pointer, 4096)?)
                .map_err(|e| format!("Ungrep current pointer: {e}"))?;
            let id = p["snapshot"].as_str().ok_or("Ungrep missing snapshot ID")?;
            if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("Ungrep invalid snapshot ID".into());
            }
            let model_path = directory.join("snapshots").join(id).join("model.json");
            contained(root, &model_path)?;
            let bytes = read(&model_path, 32 * 1024 * 1024)?;
            if p["model_sha256"] != super::hash(&bytes) {
                return Err("Ungrep stored model hash mismatch".into());
            }
            let model: Model =
                serde_json::from_slice(&bytes).map_err(|e| format!("Ungrep stored model: {e}"))?;
            let legacy = model.extractor == PREVIOUS_EXTRACTOR
                && model.analysis_revision <= PREVIOUS_ANALYSIS_REVISION;
            if model.version != 1
                || !(current_analysis(&model) || legacy)
                || model.root != root.to_string_lossy()
                || model.snapshot != id
            {
                return Err("Ungrep model root/version mismatch; preserve evidence and use a compatible model".into());
            }
            if let Some(expected) = p.get("relationship_index_sha256") {
                let index_path = directory
                    .join("snapshots")
                    .join(id)
                    .join("relationship-index.json");
                contained(root, &index_path)?;
                let index_bytes = read(&index_path, 32 * 1024 * 1024)?;
                if expected != &serde_json::Value::String(super::hash(&index_bytes)) {
                    return Err("Ungrep relationship index hash mismatch".into());
                }
                let index: super::relationships::Index = serde_json::from_slice(&index_bytes)
                    .map_err(|e| format!("Ungrep relationship index: {e}"))?;
                index.validate_binding(&model, &super::hash(&bytes))?;
                relationships = Some(index);
            } else {
                // Only genuinely old snapshots may use ephemeral derived storage.
                let index_path = directory
                    .join("snapshots")
                    .join(id)
                    .join("relationship-index.json");
                if index_path.try_exists().map_err(|e| e.to_string())? {
                    return Err("Ungrep relationship index exists without integrity binding".into());
                }
            }
            Some(model)
        } else {
            None
        };
        Ok(Self {
            directory,
            previous,
            relationships,
            _lock: lock,
        })
    }
    pub fn commit(&self, model: &Model) -> Result<(), String> {
        let snapshots = self.directory.join("snapshots");
        contained(Path::new(&model.root), &snapshots)?;
        fs::create_dir_all(&snapshots).map_err(|e| e.to_string())?;
        let stage = tempfile::Builder::new()
            .prefix("pending-")
            .tempdir_in(&snapshots)
            .map_err(|e| e.to_string())?
            .keep();
        let put = |name: &str, bytes: &[u8]| -> Result<(), String> {
            let mut file = File::create(stage.join(name)).map_err(|e| e.to_string())?;
            file.write_all(bytes)
                .and_then(|()| file.sync_all())
                .map_err(|e| e.to_string())
        };
        let bytes = serde_json::to_vec(model).map_err(|e| e.to_string())?;
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("Ungrep stored model exceeds 32 MiB budget".into());
        }
        put("model.json", &bytes)?;
        let relationships = super::relationships::Index::build(model, self.relationships.as_ref())?;
        let index_bytes = serde_json::to_vec(&relationships).map_err(|e| e.to_string())?;
        if index_bytes.len() > 32 * 1024 * 1024 {
            return Err("Ungrep relationship index exceeds 32 MiB budget".into());
        }
        put("relationship-index.json", &index_bytes)?;
        put(
            "beliefs.json",
            &serde_json::to_vec(&model.report.beliefs).map_err(|e| e.to_string())?,
        )?;
        put(
            "contradictions.json",
            &serde_json::to_vec(&model.report.repository_mind.contradiction_history)
                .map_err(|e| e.to_string())?,
        )?;
        put(
            "compartments.json",
            &serde_json::to_vec(&model.report.compartments).map_err(|e| e.to_string())?,
        )?;
        put(
            "boundaries.json",
            &serde_json::to_vec(&model.report.repository_mind.boundaries)
                .map_err(|e| e.to_string())?,
        )?;
        put(
            "repository_mind.json",
            &serde_json::to_vec(&model.report.repository_mind).map_err(|e| e.to_string())?,
        )?;
        put(
            "architecture_report.json",
            &serde_json::to_vec(&model.report).map_err(|e| e.to_string())?,
        )?;
        let mut observations = Vec::new();
        for o in model.files.values().flat_map(|f| &f.observations) {
            serde_json::to_writer(&mut observations, o).map_err(|e| e.to_string())?;
            observations.push(b'\n');
        }
        put("observations.jsonl", &observations)?;
        let lookup: std::collections::BTreeMap<_, _> = model
            .files
            .values()
            .flat_map(|f| &f.observations)
            .map(|o| (o.id.as_str(), o))
            .collect();
        for compartment in &model.report.compartments {
            let prefix = format!("compartments/{}", compartment.id);
            fs::create_dir_all(stage.join(&prefix)).map_err(|e| e.to_string())?;
            let local_put = |name: &str, bytes: &[u8]| -> Result<(), String> {
                let relative = format!("{prefix}/{name}");
                if let Some(previous) = &self.previous {
                    let existing = snapshots.join(&previous.snapshot).join(&relative);
                    if read(&existing, bytes.len() as u64).is_ok_and(|old| old == bytes)
                        && fs::hard_link(&existing, stage.join(&relative)).is_ok()
                    {
                        return Ok(());
                    }
                }
                put(&relative, bytes)
            };
            local_put(
                "compartment.json",
                &serde_json::to_vec(compartment).map_err(|e| e.to_string())?,
            )?;
            let beliefs: Vec<_> = model
                .report
                .beliefs
                .iter()
                .filter(|b| b.compartment == compartment.id.as_str())
                .collect();
            local_put(
                "beliefs.json",
                &serde_json::to_vec(&beliefs).map_err(|e| e.to_string())?,
            )?;
            let contradictions: Vec<_> = model
                .report
                .repository_mind
                .contradiction_history
                .iter()
                .filter(|c| c.compartment == compartment.id.as_str())
                .collect();
            local_put(
                "contradictions.json",
                &serde_json::to_vec(&contradictions).map_err(|e| e.to_string())?,
            )?;
            let mut rows = Vec::new();
            for id in &compartment.observations {
                if let Some(observation) = lookup.get(id.as_str()) {
                    serde_json::to_writer(&mut rows, observation).map_err(|e| e.to_string())?;
                    rows.push(b'\n');
                }
            }
            local_put("observations.jsonl", &rows)?;
        }
        let destination = snapshots.join(&model.snapshot);
        if destination.exists() {
            // Compare every byte and relative entry. A matching orphan may be
            // published; partial/foreign evidence stays untouched and blocks.
            fn entries(
                root: &Path,
                dir: &Path,
                out: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
            ) -> Result<(), String> {
                for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
                    let p = entry.map_err(|e| e.to_string())?.path();
                    contained(root, &p)?;
                    let meta = fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
                    if meta.file_type().is_symlink() {
                        return Err("Ungrep orphan is a symlink".into());
                    }
                    #[cfg(windows)]
                    {
                        use std::os::windows::fs::MetadataExt;
                        if meta.file_attributes() & 0x400 != 0 {
                            return Err("Ungrep orphan is a reparse point".into());
                        }
                    }
                    if out.len() >= 4096
                        || out
                            .values()
                            .map(Vec::len)
                            .sum::<usize>()
                            .saturating_add(meta.len() as usize)
                            > 128 * 1024 * 1024
                    {
                        return Err("Ungrep orphan comparison budget exceeded".into());
                    }
                    if meta.is_dir() {
                        entries(root, &p, out)?;
                    } else if meta.is_file() {
                        out.insert(
                            p.strip_prefix(root)
                                .map_err(|e| e.to_string())?
                                .to_path_buf(),
                            read(&p, 32 * 1024 * 1024)?,
                        );
                    } else {
                        return Err("Ungrep orphan unsupported entry".into());
                    }
                }
                Ok(())
            }
            let mut expected = std::collections::BTreeMap::new();
            let mut actual = std::collections::BTreeMap::new();
            entries(&stage, &stage, &mut expected)?;
            entries(&destination, &destination, &mut actual)?;
            if expected != actual {
                return Err("Ungrep snapshot collision; existing evidence preserved".into());
            }
        } else {
            fs::rename(&stage, &destination)
                .map_err(|e| format!("Ungrep publish snapshot: {e}"))?;
        }
        let mut pointer =
            tempfile::NamedTempFile::new_in(&self.directory).map_err(|e| e.to_string())?;
        serde_json::to_writer(
            pointer.as_file_mut(),
            &serde_json::json!({"snapshot":model.snapshot,"model_sha256":super::hash(&bytes),"relationship_index_sha256":super::hash(&index_bytes)}),
        )
        .map_err(|e| e.to_string())?;
        pointer.as_file().sync_all().map_err(|e| e.to_string())?;
        pointer
            .persist(self.directory.join("current.json"))
            .map_err(|e| format!("Ungrep publish pointer: {e}"))?;
        Ok(())
    }
}
