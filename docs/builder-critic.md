# Builder critic

Use the builder critic once before editing a proposed function and once after staging a
finished change. It compares the proposed API or changed Rust functions against a
declared source corpus. Run the CLI with a request from stdin or an absolute JSON
file path.

```text
kritic builder schema
kritic builder review --request -
```

MCP `builder_critic` accepts `{"schema": true}` or `{"request": {...}}`. The
CLI and MCP return the same compact report. Both are model-free by default and
use the repository capability. The CLI operates directly on Git and Rust source.

## Before editing

Send the worktree root as `base_dir`, up to 32 literal tracked paths or directories
as `corpus`, a task `goal`, and `review` with `mode: "before_edit"` and a
`contract`. The contract records the function signature, purpose, input types and
units, defaults, outputs, errors, effects and ownership, and a call example.
`variants` lists actual construction cases that could share the API. Use an
empty array when there are no known variants.

```json
{
  "base_dir": "/absolute/path/to/project",
  "corpus": ["src/indexing"],
  "goal": "Calculate triangular table offsets for both table readers",
  "review": {
    "mode": "before_edit",
    "contract": {
      "purpose": "Convert a triangular table row to its start offset",
      "signature": "fn triangular_offset(row: u32) -> Option<u32>",
      "inputs": "Zero-based row index",
      "defaults": "None",
      "output": "Start offset in elements",
      "errors": "None if the offset overflows u32",
      "effects_and_ownership": "Pure arithmetic",
      "call_example": "triangular_offset(3) == Some(6)",
      "variants": ["Read a packed table", "Build a packed table"]
    }
  }
}
```

The review shows existing candidates and a concrete API/signature for each. If
there are several evidenced construction cases and no local match, it suggests
a reusable builder for review. A shortlist miss is inconclusive. A niche
candidate requires a compared alternative with a distinct call shape and
observed effects. Check actual callers and coverage before keeping it local.

## After staging

Send the same `base_dir`, `corpus`, and `goal` with `review: {"mode":
"staged_diff"}`. The reference corpus and function body both come from the index.
Unchanged tracked Rust files supply reference candidates. Post-image staged hunks
select functions to review. Binary diffs, missing selectors, removed files and
hunks outside supported functions appear as coverage gaps. A deletion-only
hunk is assigned to a surviving function only when the surrounding lines
are both inside that function.

Functions carry source path, owner, symbol, SHA-256 of the complete file, and
exact byte and line/column coordinates. Bytes are zero-based and the end is
exclusive. Names, signature types, normalized body tokens, and resolved call
targets can shortlist functions. The report also records observed failure or
effect syntax, private visibility, and unresolved behavior. A parser failure,
unsupported syntax or source language, or an exceeded bound narrows coverage.
The corpus is read in memory and capped at 256 Rust files, 256 KiB per file,
4 MiB total source, 4,096
functions, 12 reported targets, and three candidates per target. Review one
Rust crate target at a time to avoid ambiguous symbol identities.

Use a candidate directly if its behavior fits. If equivalent behavior is shared
behind distinct APIs, keep the existing wrappers and compare the smaller
implementation. Before consolidating, verify inputs and units, defaults, outputs
and errors, effects and ordering, ownership and concurrency, retry and partial
failure behavior, and caller regressions. The critic reports unverified
equivalence and runs no test commands or refactors.

## Optional local semantics and pipeline receipt

Set `use_local_model: true` to request one typed Kev classification of a bounded
comparison. Complete selected bodies and the actual goal and contract are passed
to an existing loopback service. The report records unavailable, insufficient
evidence, or an advisory relationship. Truncated evidence cannot yield a
classification. The result grants no approval and the request cannot select a
cloud backend.

A local operator can add `"builder_review": {"corpus": [...], "contract": {...}}`
to `pipeline-policy.json`. Its corpus must stay within the admitted read/write
scope. At Plan, the pipeline constructs the deterministic review from the exact
goal, operator contract and live tracked source. It rejects incomplete source
inventory and retains the source-bound receipt in the immutable intent. The
launch gates check freshness before every child. The mutation planner's
admitted intermediate revisions account for intended source effects. Other
builder source dependencies and repository policy remain pinned. Submit
requests cannot supply a substitute receipt. An omitted policy field keeps existing pipelines compatible.

Repository conventions can be set in the optional `[builder]` policy section.
See [repository policy](repository-policy.md).
