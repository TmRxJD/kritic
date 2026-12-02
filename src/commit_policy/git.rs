//! Git plumbing uses NUL-separated paths; invalid UTF-8 is rejected, never lossy-mapped.
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
    process::Stdio,
};

pub(super) fn output(base: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let result = crate::proc::hidden_command("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(base)
        .args(args)
        .output()
        .map_err(|e| format!("Run git: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&result.stderr).trim()
        ));
    }
    Ok(result.stdout)
}

fn text(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes)
        .map_err(|_| "Git path or text is not UTF-8; cannot audit safely".into())
}

fn paths(bytes: Vec<u8>) -> Result<Vec<String>, String> {
    bytes
        .split(|b| *b == 0)
        .filter(|b| !b.is_empty())
        .map(|b| text(b.to_vec()))
        .collect()
}

pub(super) fn staged_paths(base: &Path) -> Result<Vec<String>, String> {
    if !output(base, &["ls-files", "--unmerged", "-z"])?.is_empty() {
        return Err("Unmerged index entries must be resolved before policy review".into());
    }
    paths(output(
        base,
        &[
            "diff",
            "--cached",
            "--name-only",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "-z",
            "--",
        ],
    )?)
}

pub(super) fn tree(base: &Path) -> Result<String, String> {
    Ok(text(output(base, &["write-tree"])?)?.trim().into())
}

pub(super) fn plan_path(base: &Path) -> Result<PathBuf, String> {
    let raw = text(output(
        base,
        &["rev-parse", "--git-path", "kritic-scope-plan.json"],
    )?)?;
    let path = PathBuf::from(raw.trim_end_matches(['\r', '\n']));
    Ok(if path.is_absolute() {
        path
    } else {
        base.join(path)
    })
}

pub(super) fn line_counts(base: &Path) -> Result<(usize, usize, Vec<String>), String> {
    let raw = output(
        base,
        &[
            "diff",
            "--cached",
            "--numstat",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "-z",
            "--",
        ],
    )?;
    let mut added = 0usize;
    let mut deleted = 0usize;
    let mut binary = Vec::new();
    for record in raw.split(|b| *b == 0).filter(|b| !b.is_empty()) {
        let mut fields = record.splitn(3, |b| *b == b'\t');
        let a = fields.next().ok_or("Missing added count")?;
        let d = fields.next().ok_or("Missing deleted count")?;
        let path = text(fields.next().ok_or("Missing numstat path")?.to_vec())?;
        if a == b"-" || d == b"-" {
            binary.push(path);
            continue;
        }
        let count = |v: &[u8]| -> Result<usize, String> {
            std::str::from_utf8(v)
                .map_err(|e| e.to_string())?
                .parse()
                .map_err(|e| format!("Invalid Git line count: {e}"))
        };
        added = added.checked_add(count(a)?).ok_or("Added count overflow")?;
        deleted = deleted
            .checked_add(count(d)?)
            .ok_or("Deleted count overflow")?;
    }
    Ok((added, deleted, binary))
}

pub(super) fn patch_bytes(base: &Path) -> Result<u64, String> {
    // Count a stream rather than retaining or spooling a potentially huge binary patch.
    let mut child = crate::proc::hidden_command("git")
        .arg("-C")
        .arg(base)
        .args([
            "diff",
            "--cached",
            "--binary",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().ok_or("Missing Git patch stdout")?;
    let bytes = std::io::copy(&mut stdout, &mut std::io::sink()).map_err(|e| e.to_string())?;
    let result = child.wait_with_output().map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(format!(
            "Read staged patch: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    Ok(bytes)
}

pub(super) fn binary_bytes(base: &Path, paths: &[String]) -> Result<u64, String> {
    let mut total = 0u64;
    let has_head = output(base, &["rev-parse", "--verify", "HEAD"]).is_ok();
    for path in paths {
        let indexed = !output(base, &["ls-files", "--stage", "-z", "--", path])?.is_empty();
        let spec = if indexed {
            format!(":{path}")
        } else {
            format!("HEAD:{path}")
        };
        let mut bytes = text(output(base, &["cat-file", "-s", &spec])?)?
            .trim()
            .parse::<u64>()
            .map_err(|e| e.to_string())?;
        if indexed
            && has_head
            && !output(base, &["ls-tree", "-z", "--name-only", "HEAD", "--", path])?.is_empty()
        {
            let old = text(output(base, &["cat-file", "-s", &format!("HEAD:{path}")])?)?
                .trim()
                .parse::<u64>()
                .map_err(|e| e.to_string())?;
            bytes = bytes.max(old);
        }
        total = total
            .checked_add(bytes)
            .ok_or("Binary byte count overflow")?;
    }
    Ok(total)
}

fn under(path: &str, prefixes: &[String]) -> bool {
    prefixes.iter().any(|prefix| {
        path == prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|tail| tail.starts_with('/'))
    })
}

fn source(path: &str) -> bool {
    let excluded = [
        "node_modules",
        "dist",
        "build",
        ".turbo",
        "coverage",
        "target",
        "vendor",
        ".git",
    ];
    if path.split('/').any(|part| excluded.contains(&part)) || path.contains("graphify-out/cache/")
    {
        return false;
    }
    matches!(
        Path::new(path).extension().and_then(|v| v.to_str()),
        Some(
            "rs" | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "mjs"
                | "cjs"
                | "vue"
                | "svelte"
                | "py"
                | "go"
                | "java"
                | "kt"
                | "kts"
                | "c"
                | "h"
                | "cpp"
                | "hpp"
                | "cs"
                | "rb"
                | "php"
                | "swift"
                | "sh"
        )
    )
}

pub(super) fn source_files(
    base: &Path,
    staged_only: bool,
    prefixes: &[String],
) -> Result<super::SourceInventory, String> {
    // Resolve both sides so a legitimate project-root junction is supported while
    // a tracked path through an internal junction cannot read outside that root.
    let resolved_root = base
        .canonicalize()
        .map_err(|e| format!("Resolve repository root: {e}"))?;
    if !output(base, &["ls-files", "--unmerged", "-z"])?.is_empty() {
        return Err("Unmerged index entries must be resolved before source review".into());
    }
    let names = if staged_only {
        staged_paths(base)?
    } else {
        paths(output(base, &["ls-files", "-z"])?)?
    };
    let mut files = Vec::new();
    let mut excluded_paths = Vec::new();
    let mut coverage_errors = Vec::new();
    let mut source_warnings = Vec::new();
    let mut total = 0usize;
    for path in names {
        if !source(&path) || under(&path, prefixes) {
            excluded_paths.push(path);
            continue;
        }
        match source_text(base, &resolved_root, &path, staged_only) {
            Ok(Some(contents)) => {
                if contents.contains('\0') {
                    source_warnings.push(format!("{path:?} contains NUL; UTF-8 text audited, use the project parser to validate syntax"));
                }
                if contents.len() > 134_217_728 - total {
                    let error = format!(
                        "Source coverage incomplete: {path:?} exceeds remaining 128 MiB audit budget"
                    );
                    if staged_only {
                        return Err(error);
                    }
                    coverage_errors.push(error);
                } else {
                    total += contents.len();
                    files.push((path, contents));
                }
            }
            Ok(None) => (),
            Err(error) if staged_only => return Err(error),
            Err(error) => coverage_errors.push(error),
        }
    }
    Ok(super::SourceInventory {
        files,
        excluded_paths,
        coverage_errors,
        source_warnings,
    })
}

/// A failed source read is a named coverage gap, never an implicit exclusion.
fn source_text(
    base: &Path,
    resolved_root: &Path,
    path: &str,
    staged_only: bool,
) -> Result<Option<String>, String> {
    let bytes = if staged_only {
        // Deleted paths have no index blob, and therefore contribute no current source.
        let listed = output(base, &["ls-files", "--stage", "-z", "--", path])?;
        if listed.is_empty() {
            return Ok(None);
        }
        if !listed.starts_with(b"100644 ") && !listed.starts_with(b"100755 ") {
            return Err(format!(
                "Source coverage incomplete: {path:?} is not a regular index blob"
            ));
        }
        let entry = listed.split(|b| *b == b'\t').next().unwrap_or_default();
        let oid = std::str::from_utf8(entry.split(|b| *b == b' ').nth(1).unwrap_or_default())
            .map_err(|_| "Invalid index object name")?;
        if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "Source coverage incomplete: {path:?} has an invalid index object name"
            ));
        }
        let size = text(output(base, &["cat-file", "-s", oid])?)?
            .trim()
            .parse::<usize>()
            .map_err(|e| e.to_string())?;
        if size > 2_097_152 {
            return Err(format!(
                "Source coverage incomplete: {path:?} exceeds 2 MiB"
            ));
        }
        output(base, &["cat-file", "blob", oid])?
    } else {
        let local = base.join(path);
        let resolved = local
            .canonicalize()
            .map_err(|e| format!("Source coverage incomplete for {path:?}: {e}"))?;
        if !resolved.starts_with(resolved_root) {
            return Err(format!(
                "Source coverage incomplete: {path:?} resolves outside the repository root"
            ));
        }
        let info = std::fs::symlink_metadata(&local)
            .map_err(|e| format!("Source coverage incomplete for {path:?}: {e}"))?;
        if info.file_type().is_symlink() || !info.is_file() {
            return Err(format!(
                "Source coverage incomplete: {path:?} is not a regular file"
            ));
        }
        if info.len() > 2_097_152 {
            return Err(format!(
                "Source coverage incomplete: {path:?} exceeds 2 MiB"
            ));
        }
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(local)
            .map_err(|e| format!("Source coverage incomplete for {path:?}: {e}"))?
            .take(2_097_153)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Source coverage incomplete for {path:?}: {e}"))?;
        if bytes.len() > 2_097_152 {
            return Err(format!(
                "Source coverage incomplete: {path:?} exceeds 2 MiB"
            ));
        }
        bytes
    };
    Ok(Some(text(bytes).map_err(|error| {
        format!("Source coverage incomplete for {path:?}: {error}")
    })?))
}

pub(crate) struct BuilderSources {
    pub files: Vec<(String, String)>,
    pub gaps: Vec<String>,
    pub excluded: usize,
    pub staged_edits: BTreeMap<String, Vec<StagedHunk>>,
}

#[derive(serde::Serialize)]
pub(crate) enum StagedHunk {
    Current(Range<usize>),
    /// Deleted lines lay between this surviving line and the one after it.
    DeletionAfter(usize),
}

impl StagedHunk {
    pub(crate) fn affects(&self, lines: &Range<usize>) -> bool {
        match self {
            Self::Current(range) => lines.start < range.end && range.start < lines.end,
            // A deletion at a function boundary is not evidence against the
            // previous or next surviving function.
            Self::DeletionAfter(line) => {
                lines.contains(line) && lines.contains(&line.saturating_add(1))
            }
        }
    }

    pub(crate) fn line(&self) -> usize {
        match self {
            Self::Current(range) => range.start,
            Self::DeletionAfter(line) => line.saturating_add(1),
        }
    }
}

pub(super) fn builder_sources(
    base: &Path,
    staged: bool,
    corpus: &[String],
    exclusions: &[String],
    expected_absent: &BTreeSet<String>,
) -> Result<BuilderSources, String> {
    const MAX_FILES: usize = 256;
    const MAX_BYTES: usize = 4 * 1024 * 1024;
    if corpus.is_empty() || corpus.len() > 32 || corpus.iter().any(|p| p.len() > 512) {
        return Err("builder corpus requires 1-32 literal paths, each at most 512 bytes".into());
    }
    if !output(base, &["rev-parse", "--show-prefix"])?
        .trim_ascii()
        .is_empty()
    {
        return Err("builder base_dir must be the Git worktree root".into());
    }
    if !output(base, &["ls-files", "--unmerged", "-z"])?.is_empty() {
        return Err("Unmerged index entries must be resolved before source review".into());
    }
    let root = base
        .canonicalize()
        .map_err(|e| format!("Resolve repository root: {e}"))?;
    let args: Vec<_> = ["ls-files", "-z", "--"]
        .into_iter()
        .chain(corpus.iter().map(String::as_str))
        .collect();
    let names = paths(bounded_git(base, &args, 2 * 1024 * 1024)?)?;
    let changed = if staged {
        let mut args = vec![
            "diff",
            "--cached",
            "--name-only",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "-z",
            "--",
        ];
        args.extend(corpus.iter().map(String::as_str));
        paths(bounded_git(base, &args, 2 * 1024 * 1024)?)?
    } else {
        Vec::new()
    };
    let mut out = BuilderSources {
        files: Vec::new(),
        gaps: Vec::new(),
        excluded: 0,
        staged_edits: BTreeMap::new(),
    };
    for selector in corpus {
        if !names
            .iter()
            .chain(expected_absent)
            .any(|path| under(path, std::slice::from_ref(selector)))
        {
            out.gaps.push(format!(
                "{selector}: declared corpus selector has no tracked post-image"
            ));
        }
    }
    let mut total = 0;
    let mut attempted = 0;
    for path in names {
        if !source(&path) || under(&path, exclusions) {
            out.excluded += 1;
            continue;
        }
        if !path.ends_with(".rs") {
            out.gaps.push(format!(
                "{path}: builder function extraction supports Rust source"
            ));
            continue;
        }
        attempted += 1;
        if attempted > MAX_FILES || total >= MAX_BYTES {
            out.gaps.push(format!(
                "builder corpus exceeds {MAX_FILES} Rust files or 4 MiB of source"
            ));
            break;
        }
        if changed.contains(&path) {
            match staged_ranges(base, &path) {
                Ok(lines) => {
                    out.staged_edits.insert(path.clone(), lines);
                }
                Err(err) => out.gaps.push(err),
            }
        }
        // A validated pipeline transition can intentionally remove an indexed
        // file from the worktree. A file that still exists must be read.
        if expected_absent.contains(&path)
            && std::fs::symlink_metadata(base.join(&path))
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            continue;
        }
        match source_text(base, &root, &path, staged) {
            Ok(Some(contents))
                if contents.len() <= 256 * 1024
                    && contents.len() <= MAX_BYTES - total
                    && !contents.contains('\0') =>
            {
                total += contents.len();
                out.files.push((path, contents));
            }
            Ok(_) => out.gaps.push(format!(
                "{path}: unreadable or exceeds builder source budget"
            )),
            Err(err) => out.gaps.push(err),
        }
    }
    for path in changed {
        if under(&path, corpus)
            && source(&path)
            && !under(&path, exclusions)
            && !out.files.iter().any(|(name, _)| name == &path)
        {
            out.gaps.push(format!("{path}: staged change has no readable Rust function evidence in the selected snapshot"));
        }
    }
    Ok(out)
}

fn staged_ranges(base: &Path, path: &str) -> Result<Vec<StagedHunk>, String> {
    // Disable diff helpers and parse only numeric hunk coordinates. Never treat a
    // line of source as a hunk header (all content lines carry a diff prefix).
    let bytes = bounded_git(
        base,
        &[
            "diff",
            "--cached",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--unified=0",
            "--",
            path,
        ],
        4 * 1024 * 1024,
    )?;
    let mut spans = Vec::new();
    let lines = bytes.split(|b| *b == b'\n');
    if lines
        .clone()
        .any(|l| l.starts_with(b"Binary files ") || l == b"GIT binary patch")
    {
        return Err(format!(
            "{path}: staged binary diff has no Rust function hunks"
        ));
    }
    for line in lines.filter(|l| l.starts_with(b"@@ ")) {
        let header = String::from_utf8_lossy(line);
        let plus = header
            .split_ascii_whitespace()
            .nth(2)
            .and_then(|s| s.strip_prefix('+'))
            .ok_or_else(|| format!("{path}: malformed staged hunk header"))?;
        let (start, len) = plus.split_once(',').unwrap_or((plus, "1"));
        let start = start
            .parse::<usize>()
            .map_err(|_| format!("{path}: invalid staged hunk start"))?;
        let len = len
            .parse::<usize>()
            .map_err(|_| format!("{path}: invalid staged hunk length"))?;
        spans.push(if len == 0 {
            StagedHunk::DeletionAfter(start)
        } else {
            StagedHunk::Current(start..start.saturating_add(len))
        });
    }
    Ok(spans)
}

fn bounded_git(base: &Path, args: &[&str], limit: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;

    let mut child = crate::proc::hidden_command("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(base)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Run git {}: {e}", args[0]))?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or("Git stdout is unavailable")
        .and_then(|stdout| {
            stdout
                .take(limit as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "Read Git stdout")
        });
    if read.is_err() || bytes.len() > limit {
        let _ = child.kill();
    }
    let status = child
        .wait()
        .map_err(|e| format!("Wait for git {}: {e}", args[0]))?;
    read?;
    if bytes.len() > limit {
        return Err(format!(
            "Git {} exceeds the {limit}-byte builder inventory bound",
            args[0]
        ));
    }
    if !status.success() {
        return Err(format!("git {} failed: {status}", args[0]));
    }
    Ok(bytes)
}
