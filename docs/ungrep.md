# Ungrep: compartment memory and purpose-bound traces

Experimental test-release subsystem. Independently validate its observations and
findings. Repository beliefs describe observed patterns, not authority or proof
that a design is correct. See the validation section for tested scope.

Ungrep separates repository knowledge from conversation history. Observations
come from bounded Rust syntax analysis and literal Markdown structure. Beliefs
are deterministic interpretations of repeated evidence. Kev may annotate facts
or select an existing compartment; it cannot create observations or beliefs.

## Units of understanding

- Architecture compartments use observed directory/module naming cohesion.
  These regions are provisional, not asserted semantic business domains.
  Flat naming groups larger than 16 files refine by successive underscore tokens
  (up to four tokens). Unsplittable groups are explicitly marked oversized;
  overlap lineage survives splits. This avoids one undifferentiated `source_*`
  or `math_*` bucket without guessing what those files mean.
- DocumentationStyle compartments retain local heading/fence observations.
- CodingStyle compartments retain supported syntax patterns; author intent and
  advanced preferences such as dependency-injection policy are not inferred.
- Confidence is evidence strength for a specific resource or local style pattern,
  not a correctness probability. There is no global repository confidence score.
- Contradictions retain stable identity, first/last-seen sequence, affected
  compartment, source evidence and active/resolved/incomplete state.

## ACS provenance

The ACS source snapshot had no Git revision. Port provenance uses file SHA-256.
Shared cognitive-core identity, provenance and candidate validation primitives
are vendored with Apache-2.0 attribution and source hashes.

The actual ACS graph.rs runtime was ported with an import-path adaptation.
Upstream SHA-256:
`8eec2928f63d251dcbe9980904f68e2dc2b1f7948714518d16034ba0b52b4e42`.
It is used for bounded, symbol-specific evidence traces, not a repository graph
database. Trace edges describe observed syntax, never proven runtime execution
order, complete dataflow or absence of other behavior.

## Interfaces

- `architecture_critic`: update compartment beliefs and review contradictions.
- `compartment_activate`: reconstruct a bounded packet of named compartments,
  beliefs, risks and supporting observations; no conversation-history loading.
- `continuity_critic`: inspect a source-hash-pinned insertion neighborhood and
  compare proposed text with repeated local conventions.
- `architecture_trace`: materialize an exact-symbol trace inside explicit
  compartment scope, using ACS validation and strict node/edge/depth budgets.

MCP exposure is opt-in through `capabilities.architecture=true`. Explicit CLI
commands live under `kritic ungrep`, with `activate`, `continuity` and `trace`
subcommands. See `examples/ungrep` for the manifest and a deliberate UI ownership
violation. CLI findings remain advisory; operation/setup errors are distinct.

## Setup

Start with an explicit bounded corpus in `.kritic/ungrep.toml`:

```toml
version = 1
corpus = ["src/inventory", "src/persistence", "README.md"]
# Optional, only when a selected source exceeds the default 512 KiB:
# max_file_bytes = 1048576
# Optional larger bounded case; default 20000, hard ceiling 50000:
# max_observations = 50000
min_support = 3
confidence_threshold = 0.7
automatic_state_ownership = true
```

Use actual paths. Automatic state ownership groups observed assignments by their
declared Rust state type. Semantic claims such as “inventory persistence” need
explicit resource bindings; the classifier does not invent them. For example,
only if these APIs and layers actually exist:

```toml
[[layers]]
id = "domain"
paths = ["src/inventory"]

[[layers]]
id = "presentation"
paths = ["src/ui"]

[[resources]]
id = "inventory_save"
label = "inventory persistence"
concept = "persistence"
writer_functions = ["crate::persistence::SaveManager::save_inventory"]
state_types = ["crate::inventory::InventoryState"]
allowed_layers = ["domain"]

[[forbidden_dependencies]]
from = "presentation"
to = "domain"
```

Overlapping layer assignments and unknown layer references are rejected. The
dependency direction above is an example policy, not a recommended universal
architecture. Select the rules appropriate to your repository.

Enable MCP tools in the main Kritic config and reconnect the client:

```toml
[capabilities]
architecture = true
```

The environment equivalent is `KRITIC_CAP_ARCHITECTURE=true`. Explicit CLI use
does not require enabling MCP. No GPU, embedding model or additional cloud key
is needed. `use_kev=true` / `--use-kev` explicitly enables optional typed model
annotations or compartment selection through the configured Kev/Jev backend.

## Working routes

```bash
kritic ungrep --base-dir /project
kritic ungrep --base-dir /project --full
kritic ungrep --base-dir /project activate --compartment inventory
kritic ungrep --base-dir /project --use-kev activate --question "How does inventory persistence work?"
kritic ungrep --base-dir /project continuity --path README.md --line 12 --proposal "## Another installation option"
kritic ungrep --base-dir /project trace --request trace.json
```

`trace.json` names one exact observed symbol and any intentional scope expansion:

```json
{
  "symbol": "crate::inventory_service::InventoryService::add",
  "compartments": ["inventory", "persistence"],
  "direction": "both",
  "max_depth": 2,
  "max_nodes": 32,
  "max_edges": 64
}
```

Without an explicit trace scope, only the seed's architecture compartment is
eligible. Blocked boundary observations are counted; a caller must explicitly
expand scope. Every edge references an observation and source hash. The ACS graph
includes evidence nodes, so its node/edge budgets include those nodes and links.
MCP returns readable routes within 8,000 bytes; the full validated graph is kept
at `evidence_path`. CLI trace returns that full bounded report.

Literal let-bound closures and directly invoked literal closures have explicit
lexical identities. Their body observations retain the original resource owner
and enclosing function, so nested syntax cannot inflate ownership-confidence
counts. Uniquely visible, unaliased named bindings can supply direct call targets;
shadowing, reassignment, escape and macro references leave targets uncertain.

Captured local declarations, reads and direct assignments are separate facts,
not new ownership beliefs or borrow/dataflow proofs. A scalar may have writers
in several lexical scopes. Use returned closure/local symbol strings verbatim
when tracing; their span-qualified identities must be refreshed after edits.
Arbitrary anonymous callbacks and unsupported binding forms remain explicit
unknown scopes, rather than false direct edges from the enclosing function.

Activation requires exact compartment names/IDs, or an explicitly enabled typed
classifier request. It never silently falls back to keyword search. Its default
6,000-byte packet contains beliefs, active contradictions and selected source
observations, with explicit omission counts. The declared corpus is hash-checked,
including added/deleted files, before activation or tracing. Stale models must be
updated rather than treated as fresh memory.

Continuity uses exactly one unique literal anchor or a one-based line. A hash
from an earlier read can be supplied with `expected_sha256` / `--expected-sha256`;
stale or ambiguous anchors are rejected. `proposal` means text inserted before
the anchor's first line. Neighbor defaults are 80 lines before/after and 16,000
UTF-8 bytes; maxima are 500 lines each and 64,000 bytes. These bounds cover source
context, not the complete JSON envelope. Prefer `--proposal-file` for multiline
content. Repeated local Markdown observations support heading depth/case/fence
conventions; tone and authorial intent remain unknown. Architecture memory and
continuity use the same Markdown observation parser.

## Durable evidence

`.kritic/ungrep/current.json` points to an immutable snapshot containing
observations.jsonl, beliefs.json, compartments.json, contradictions.json,
boundaries.json, repository_mind.json and the full architecture report. Hashes,
writer locking and staged publication protect against mixed revisions. Changed
or deleted files retract previous observations; unchanged observations can reuse
cached analysis. Activation and traces verify the configured source inventory.
Analysis revisions also invalidate extraction caches while preserving accepted
baselines, snapshots and contradiction history; stale analysis cannot activate.
The v2 extractor identifies completed observations by their source and evidence,
including both ends of a Rust span and the final resolution. Exact duplicate
records share one observation. Re-run analysis to refresh a v1 model. Prior
IDs remain in their original snapshots and historical records.
Continuity profiles and traces retain their own immutable evidence.

Each snapshot also exports `compartments/<id>/compartment.json`, `beliefs.json`,
`contradictions.json` and `observations.jsonl`. Unchanged exports may share immutable
file content with the prior snapshot; no global belief score is recomputed from
unrelated compartments. Parsing/extraction caches invalidate on source or symbol
catalog changes. The writer lock prevents concurrent lost updates. Failed staged
writes preserve prior authority and retain partial evidence. No automatic cleanup
or expiry is installed; budget and retain repository evidence deliberately.
The store contains local source excerpts and history. Decide whether to share it
in version control; Ungrep neither redacts nor commits it. The example ignores
generated model state while keeping its explicit manifest.

The first inventory-complete scan establishes a baseline from supported facts.
Later contradictions challenge that reference instead of silently replacing it.
Use `--rebaseline-reason "reviewed explanation"` only after reviewing an intended
architectural change; prior snapshots/history remain. Manifest changes require
that explicit operation. Confidence is resource-specific distinct-function support
divided by the number of distinct resource-writing functions plus one; “independent
functions” in the data means distinct lexical functions, not statistical independence.
Style scores are observed local pattern frequencies. Correlated findings and their
reported impacts must not be summed as independent defects.

`coverage.complete` describes supported-file inventory/parsing;
`coverage.observations_complete` separately reports opaque or unresolved behavior.
Missing facts in an affected scope with uncertain coverage retain an incomplete
contradiction state. They do not become evidence that a violation was fixed.

The configured corpus is bounded; Rust and Markdown are supported. Macros,
dynamic dispatch, unresolved bindings and other languages remain explicit gaps.
Repository knowledge does not replace current instructions, task obligations,
ownership, permissions or source admission requirements.

## Scope and verification

This MVP supports Rust AST facts and Markdown structure. It does not execute the
target application, expand macros, type-check traits/generics, prove runtime
control/data flow, infer causal regression history or understand every language.
Conditional imports remain uncertain; colliding canonical crate/module identities
are rejected rather than merged. For repositories with both lib.rs and main.rs,
narrow the corpus to a single target until multi-target resolution is supported.

Analysis limits: 256 supported files, 4 MiB total source, 512 KiB per file by
default (explicit `max_file_bytes` may allow up to 1 MiB), 4,096
directory entries/frontier, 20,000 observations by default (explicit
`max_observations` may allow up to 50,000), and 32 MiB canonical model.
Literal top-level `#[path]` module declarations bind selected physical files to
their logical Rust module names. No unselected sources are loaded. Missing
modules remain coverage gaps; multiple mounts, cycles and unsupported binding
forms fail explicitly. This is still lexical analysis, not compiler resolution.
Classification is capped at 32 annotations and a 20-second shared deadline; an
unavailable model leaves explicit gaps. Unchanged requests reuse annotations,
including failed attempts, rather than repeatedly starting model work.

The executable example requires Python 3.11+ and Cargo, runs in a new permanent copy and refuses to overwrite
an existing destination:

```bash
python examples/ungrep/demo.py --binary /path/to/kritic --destination /permanent/project-data/ungrep-demo
```

The runner honors the existing Cargo target configuration. If the operator
explicitly chooses another build drive, pass `--cargo-target-dir /build/location`
for the example's two test runs; this does not edit global Cargo configuration.

It exercises the real CLI and MCP, tests the example before/after the UI change,
checks ownership/boundary findings without an approval veto, activates knowledge,
compares documentation continuity and verifies the retained graph. Models are
explicitly disabled. Raw command output, RPC exchanges and proof remain in the
destination's `evidence/` directory. This is a fixture proof, not a production
accuracy or token-savings benchmark.

Run source gates with `cargo test --lib`, `cargo test --test specs`,
`cargo test --test setup_guidance`, `cargo test -p cognitive-core` and
`cargo clippy --all-targets -- -D warnings`. Tests include conditional alias
uncertainty, canonical collisions, incomplete-history handling, directory budgets,
local confidence, stale sources, continuity scope and bounded cyclic traces.

### Verified fixture behavior

On 2026-11-30, the executable example passed against a built Kritic binary with
models explicitly disabled. Both versions passed their ordinary Cargo tests.
The candidate nevertheless produced ownership, duplicate-ownership,
responsibility-leak and layer-boundary findings. Separate MCP calls verified
persisted compartment activation, local documentation continuity and bounded
ACS trace evidence. Subsequent source verification passed 208 library tests,
both shared cognitive-core tests, 10 spec tests, eight setup-guidance tests,
formatting and all-target Clippy. The explicit telemetry timing probe was ignored.
The broader workspace/all-target acceptance run passed 635 tests across 68
top-level targets, with nine explicit ignores and no failures. Its configuration
contract exposed a missing telemetry example section, which was added and retested.
The Hermes integration suite passed 92 tests against the exact real Hermes
`ContextEngine` commit pinned by CI; calibration-policy checks passed both tests.
The local Python environment used pytest 8.4.1 and ruamel.yaml 0.18.6 rather than
CI's pins, so these are local acceptance results, not a claim that remote CI ran.
The earlier mailbox timeout is addressed by bounded 30-second lock admission,
with delayed-writer and finite-deadline regressions; the full library suite passes.
