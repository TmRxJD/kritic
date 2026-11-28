//! Bounded source discovery, project metadata and parent-session priority.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use super::{Coverage, DiscoveryStats, Identity, Parser, Request, attributed, norm};

// Read Git's registered worktree metadata, never infer project scope from names.
pub(super) fn project_roots(base: &Path) -> BTreeSet<String> {
    let mut roots = BTreeSet::from([norm(base)]);
    let git = base.join(".git");
    let git_dir = if git.is_dir() {
        git
    } else {
        let Ok(contents) = std::fs::read_to_string(&git) else {
            return roots;
        };
        let Some(path) = contents.trim().strip_prefix("gitdir:") else {
            return roots;
        };
        base.join(path.trim())
    };
    let common = std::fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map(|p| git_dir.join(p.trim()))
        .unwrap_or(git_dir);
    if let Some(main) = common
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        && main.join(".git").is_dir()
    {
        roots.insert(norm(&main));
    }
    if let Ok(entries) = std::fs::read_dir(common.join("worktrees")) {
        for entry in entries.flatten().take(4096) {
            if let Ok(path) = std::fs::read_to_string(entry.path().join("gitdir"))
                && let Some(worktree) = Path::new(path.trim()).parent()
            {
                roots.insert(norm(worktree));
            }
        }
    }
    roots
}

fn discover(
    root: &Path,
    paths: &mut Vec<PathBuf>,
    visited: &mut usize,
    cap: usize,
    coverage: &mut Coverage,
) {
    if *visited >= cap {
        coverage.gap("Transcript discovery entry budget reached");
        return;
    }
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => {
            coverage.gap(format!(
                "Transcript discovery root/directory unavailable: {}",
                root.display()
            ));
            return;
        }
    };
    for entry in entries {
        if *visited >= cap {
            coverage.gap("Transcript discovery entry budget reached");
            break;
        }
        *visited += 1;
        let Ok(entry) = entry else {
            coverage.gap("Unreadable transcript directory entry");
            continue;
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            discover(&entry.path(), paths, visited, cap, coverage);
        } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "jsonl") {
            paths.push(entry.path());
        }
    }
}

pub(super) fn initial_identity(path: &Path) -> Identity {
    let mut frame = Identity {
        session: format!("file:{}", norm(path)),
        agent: "main".into(),
        model: "unknown".into(),
        ..Identity::default()
    };
    if path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|p| p == "subagents")
    {
        frame.parent = path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .map(|p| p.to_string_lossy().into_owned());
    }
    frame
}

struct Candidate {
    path: PathBuf,
    modified: Option<std::time::SystemTime>,
    frame: Identity,
    cwds: BTreeSet<String>,
}

fn metadata_probe(
    parser: &mut Parser,
    candidate: &mut Candidate,
    end: DateTime<Utc>,
    remaining: u64,
    tail: bool,
) -> Result<u64, String> {
    let mut file = File::open(&candidate.path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("Transcript metadata requires a regular file".into());
    }
    let before = parser.coverage.bytes;
    let head = metadata.len().min(16_384).min(remaining);
    parser.metadata_only = true;
    parser.metadata_cwds.clear();
    let result = parser.region(
        &mut file,
        &candidate.path,
        0,
        head,
        &mut candidate.frame,
        end,
    );
    let result = result.and_then(|()| {
        let spare = remaining.saturating_sub(parser.coverage.bytes - before);
        if tail && metadata.len() > head && spare > 0 {
            let length = (metadata.len() - head).min(8_192).min(spare);
            parser.region(
                &mut file,
                &candidate.path,
                metadata.len() - length,
                length,
                &mut candidate.frame,
                end,
            )
        } else {
            Ok(())
        }
    });
    candidate.cwds = std::mem::take(&mut parser.metadata_cwds);
    parser.metadata_only = false;
    result.map(|()| parser.coverage.bytes - before)
}

pub(super) fn auto_paths(
    request: &Request,
    source_roots: &[PathBuf],
    roots: &BTreeSet<String>,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    parser: &mut Parser,
) -> (Vec<PathBuf>, BTreeMap<PathBuf, Identity>) {
    let mut paths = vec![];
    let mut visited = 0;
    for root in source_roots {
        discover(
            root,
            &mut paths,
            &mut visited,
            request.max_files.saturating_mul(64).max(1024),
            &mut parser.coverage,
        );
    }
    let mut unique = BTreeSet::new();
    paths.retain(|p| unique.insert(norm(p)));
    let mut stats = DiscoveryStats {
        candidates: paths.len(),
        ..DiscoveryStats::default()
    };
    let mut all = paths
        .into_iter()
        .map(|path| {
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            Candidate {
                frame: initial_identity(&path),
                path,
                modified,
                cwds: BTreeSet::new(),
            }
        })
        .collect::<Vec<_>>();
    all.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.path.cmp(&b.path)));
    let mut recent = vec![];
    let mut inactive = vec![];
    for candidate in all {
        if candidate
            .modified
            .is_some_and(|t| DateTime::<Utc>::from(t) < start)
        {
            stats.inactive_bodies_skipped += 1;
            inactive.push(candidate);
        } else {
            recent.push(candidate);
        }
    }
    stats.recent = recent.len();
    parser.coverage.gaps.insert("Automatic discovery assumes append-only logs with reliable last-write timestamps; inactive bodies are skipped, actual row timestamps still control accounting".into());
    let metadata_budget = (request.max_bytes / 8).min(8 * 1024 * 1024);
    let metadata_limit = request.max_files.saturating_mul(4).clamp(16, 1024);
    for candidate in &mut recent {
        if stats.metadata_files >= metadata_limit || stats.metadata_bytes >= metadata_budget {
            parser.coverage.gap(
                "Metadata probe budget reached; unprobed recent files retained with unknown scope",
            );
            break;
        }
        let before = parser.coverage.bytes;
        if let Err(error) = metadata_probe(
            parser,
            candidate,
            end,
            metadata_budget - stats.metadata_bytes,
            true,
        ) {
            parser
                .coverage
                .error(format!("Metadata {}: {error}", candidate.path.display()));
        }
        stats.metadata_files += 1;
        stats.metadata_bytes += parser.coverage.bytes - before;
    }
    // File names only locate potential ancestors. Parsed source/session identity,
    // never a directory encoding or file name, establishes inherited scope.
    let mut pending = recent
        .iter()
        .filter_map(|c| {
            c.frame
                .parent
                .clone()
                .map(|id| (c.frame.source.clone(), id))
        })
        .collect::<Vec<_>>();
    let mut attempted = BTreeSet::new();
    while let Some((source, id)) = pending.pop() {
        if !attempted.insert((source.clone(), id.clone())) {
            continue;
        }
        if let Some(parent) = parser.identities.get(&(source.clone(), id.clone())) {
            if parent.cwd.is_some() {
                continue;
            }
            if let Some(next) = &parent.parent {
                pending.push((source.clone(), next.clone()));
            }
        }
        let mut matched = false;
        for candidate in inactive.iter_mut().filter(|c| {
            c.path
                .file_stem()
                .is_some_and(|s| s.to_string_lossy().contains(&id))
        }) {
            if stats.metadata_files >= metadata_limit || stats.metadata_bytes >= metadata_budget {
                parser.coverage.gap(
                    "Older parent metadata budget reached; some recent child scope may be unknown",
                );
                break;
            }
            let before = parser.coverage.bytes;
            if let Err(error) = metadata_probe(
                parser,
                candidate,
                end,
                metadata_budget - stats.metadata_bytes,
                false,
            ) {
                parser.coverage.error(format!(
                    "Parent metadata {}: {error}",
                    candidate.path.display()
                ));
            }
            stats.metadata_files += 1;
            stats.metadata_bytes += parser.coverage.bytes - before;
            if candidate.frame.source == source && candidate.frame.session == id {
                matched = true;
                if let Some(next) = &candidate.frame.parent {
                    pending.push((source.clone(), next.clone()));
                }
                break;
            }
        }
        if !matched
            && !parser
                .identities
                .get(&(source, id))
                .is_some_and(|p| p.cwd.is_some())
        {
            parser.coverage.gap("Required older parent metadata unavailable in bounded discovery; child attribution may be incomplete");
        }
    }
    let priority = |candidate: &Candidate| {
        if candidate.cwds.iter().any(|cwd| roots.contains(cwd))
            || attributed(
                &candidate.frame,
                &parser.identities,
                roots,
                &request.session_ids,
            )
        {
            0
        } else if candidate.cwds.len() != 1 {
            1
        } else {
            2
        }
    };
    recent.sort_by(|a, b| {
        priority(a)
            .cmp(&priority(b))
            .then(b.modified.cmp(&a.modified))
            .then(a.path.cmp(&b.path))
    });
    stats.prioritized_project_files = recent.iter().filter(|c| priority(c) == 0).count();
    stats.mixed_or_unknown_files = recent.iter().filter(|c| c.cwds.len() != 1).count();
    if recent.iter().any(|c| c.cwds.len() > 1) {
        parser.coverage.gap("Mixed-scope transcript metadata observed; recent bodies retained, missing-cwd inheritance may remain ambiguous");
    }
    let frames = recent
        .iter()
        .map(|c| (c.path.clone(), c.frame.clone()))
        .collect();
    let paths = recent.into_iter().map(|c| c.path).collect();
    parser.coverage.discovery = Some(stats);
    (paths, frames)
}

pub(super) fn configured_roots(
    home: &Path,
    codex_home: Option<PathBuf>,
    claude_config: Option<PathBuf>,
) -> Vec<PathBuf> {
    vec![
        codex_home
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".codex"))
            .join("sessions"),
        claude_config
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".claude"))
            .join("projects"),
    ]
}
