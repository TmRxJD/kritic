# Governed local pipeline

`kritic pipeline` provides versioned local intake, source-backed ACS context,
mandatory typed project memory before executable planning, pinned explicit
operations, once-only durable execution, typed evidence verification and local
atomic report publication. Existing `kritic job` remains the sole scheduler.
Execution is opt-in through trusted local policy; without an executable policy,
the original intake/context foundation still stops at `authorize_plan`.
See [execution setup and limits](pipeline-execution.md).

The exact original prompt is retained separately from the caller's proposed
interpretation. Rich relevant context is permitted: relevant compartments and
their evidence matter more than minimizing initial tokens. Inactive compartment
facts are excluded from the working packet. Existing whole-corpus verification
still reads the declared corpus; this is not a fast relationship query.

## Commands and API

```
kritic pipeline schema
kritic pipeline validate --request /absolute/request.json
kritic pipeline submit --request /absolute/request.json
kritic pipeline status JOB_ID
kritic pipeline result JOB_ID
kritic pipeline inspect JOB_ID
kritic pipeline project JOB_ID --through SEQUENCE
kritic pipeline advance JOB_ID --wait-ms 30000
kritic pipeline cancel JOB_ID
```

`--request -` reads one bounded UTF-8 JSON document from stdin. Files must be
absolute local regular files. Unknown/duplicate fields, flags and verbs fail.
The default and only renderer emits one JSON object to stdout. Invalid command
grammar uses Clap's existing stderr diagnostics. API version is
`kritic.pipeline.v1`; requests are at most 256 KiB, original prompt at most 64 KiB.
IDs use 1..64 ASCII alphanumerics, underscore or hyphen. `schema` describes the
implemented request surface and its explicitly deferred actions.

In-process callers use `pipeline::run(config, raw_bytes, decider)` with the same
validation as the CLI. `pipeline::validate(raw_bytes)` performs static checks
only and does not admit a job. `schema` and `validate` work without companion
bootstrap. Submission checks companions after preserving intake.

Actions are `submit`, `status`, `result`, `inspect`, `project`, `advance` and `cancel`; observations
contain `api_version`, `action`, `job_id`, `ok`, and `data` or `error`. A successful
observation may describe a failed task. Missing IDs return `not_found`.
`events`, human flavor, MCP transport and fork/replay are deferred;
the retained December design schema describes a larger proposed API and is not
a conformance claim for this slice. No new HTTP server is installed.

Exit codes: 0 observation/validation success, 2 invalid request, 4 missing job,
5 failed terminal submit/result/advance/cancel. Verified successful publication exits 0.
A status or inspect call of a failed job exits 0. `goal_verified` requires typed
criterion evidence; `approval` stays null.

## Operator context policy

An operator configures `<KRITIC_HOME>/pipeline-policy.json`; a request cannot
supply this policy or its own context receipt. `examples/pipeline/` supplies an
illustrative request and policy. Bind exact policy/authority references and the
SHA-256 of original prompt UTF-8 bytes. Set one canonical existing repository
root, 1..8 exact compartment IDs/names, and context budget 2000..16000 bytes.
The request's cwd must match, and all requested read paths must remain contained.
Write/capability declarations are retained **proposals**, never authorization.

Before submission, that repository needs a current existing Ungrep model built
from an explicit bounded manifest and applied Researcher/WSNH provenance. Use
the existing `kritic ungrep` workflow in `docs/ungrep.md`; pipeline does not
silently analyze the entire repository or invent missing evidence.

`contracts` and `known_failures` are separately pinned UTF-8 source files (at
most 16 each, 16000 bytes each); combined packet is capped at 64 KiB. `unknowns`
remains explicit. The receipt includes active compartments, selected beliefs,
confidence and contradictions, supporting observations, omissions/coverage,
task focus, source/authority/dependency pins and selection rationale. It adds
verified contract/failure text. Executable policies additionally activate the existing typed semantic, episodic,
procedural, prospective, corrective and hypothesis memory API. Conflicting
corrections, unknown operations and incomplete mandatory coverage block planning.
Optional explicit outcome capture imports validated episodes through the same
project policy. This does not claim complete humanlike memory.

Policy is local operator configuration. It is not authenticated session identity,
proof of host permissions/update/storage/ownership gates, a filesystem sandbox,
or proof that Kritic controls the actual frontier provider request. These remain
cooperative boundaries pending a tested host adapter. Windows reparse components,
symlinks and network/device paths are refused; concurrent hostile replacement
is outside the proven boundary.

## Stages and evidence

The ordered stages are intake -> admit -> context -> normalize -> plan ->
authorize_plan -> execute -> verify -> publish. Intake preserves original source
and raw/typed hashes. Admission checks the configured bounded context policy and
companions. Context invokes real `ungrep::context::execute` with explicit
compartments and `use_kev=false`, verifying existing Researcher/source bindings.
It does not call the decider. Normalize binds the caller proposal to original
source and context. With an executable policy, Plan checks a pinned exact backend
plan against source, revision, context snapshot, typed memory and criterion bindings.
AuthorizePlan durably publishes its immutable intent before the sole backend
Submit. Without that policy, non-executable requirements end in a fail-closed
AuthorizePlan receipt. Execution never asks a model to invent a command.

Each reached stage has entry, a hashed foundation receipt/check and exit, or
exact failure. Production invariant IDs INTAKE-01 through CLOSE-01 are enumerated
with separate **unverified production coverage**: foundation passes cannot
attest complete host authority, exact executable planning, external effects or
goal completion. There is no stage transition API that accepts caller "pass"
claims. Planning cannot be entered without a reconstructed context receipt.

Context is verified once per new invocation through existing ACS, then its actual
dependency pins are retained. Identical same-ID submissions return the original
journal without reacquisition or work; a changed typed source envelope conflicts.
Whitespace changes do not change typed identity; raw intake hash remains distinct.
Same-ID reuse is historical observation, not current freshness. New-ID submission
revalidates context. Changed/added/deleted sources or stale Researcher pins reject
context before normalization. Individual changed pins can be identified while
unaffected bindings remain retained, but **granular ACS invalidation is deferred**.

## Journal, projection and limits

New journals are `<runs_dir>/pipelines/<id>/journal.json`. Legacy
`jobs/<id>/pipeline/journal.json` remains hash-verified read-only evidence for
inspection, projection and identical resubmission; it is never migrated or
resumed. Conflicting source envelopes or journals in both namespaces fail.
Durable job inventory excludes only verified pipeline-only legacy parents;
backend artifacts, unknown contents and corrupt evidence still fail admission.
Rejections also use the separate pipelines namespace. Existing job-store
locking serializes writers. Each critical event is atomically published and
fsynced before the next stage. One snapshot contains intake, context and ordered
hash-linked events, avoiding a claimed multi-file transaction. Limits are 128
events and 1 MiB per journal; publication overlap needs a separately admitted
storage budget. No deletion/rotation, drive fallback or unbounded export queue.
Do not include secrets: ingress secret scanning/redaction is not implemented.

Invalid API submissions retain hash-only intake rejection receipts under the
reserved `pipeline-rejections` job directory, capped at 128 unique sources.
Malformed CLI `submit` uses that same retained path; a different action cannot
be smuggled through the submission command. Source text is omitted. Serde
diagnostics retain only a structured code, category and line/column; untrusted
field names and enum/capability strings are neither echoed nor persisted.
New diagnostic receipts use schema v2 and a separate versioned filename; unsafe
historical v1 receipts are preserved and never reused as sanitized evidence.
Rejection publication failure is exposed separately as
`trace_storage_error`; no complete durable trace is claimed in that case.
Static validation and unreadable CLI input files do not create rejection records.

Events carry job/branch/operation/attempt IDs, sequence, previous/current hashes,
invariant/outcome, source reference, UTC observation time and monotonic elapsed
time with clock identity. Serialization is pinned Rust/serde JSON v1, **not**
the draft's cross-language canonicalization. Existing backend Plan hashing is
unchanged. Hashes detect accidental corruption relative to retained data; no
authenticated external head protects against wholesale ledger replacement or
valid-tail removal. Directory-fsync/power-loss guarantees remain unqualified.

`inspect` reads and verifies existing data only. `project --through N` verifies
the entire retained ledger and reduces a prefix without running tools; future
context is excluded from earlier projections. Unknown sequence or corruption
returns an error, not fabricated continuity. Source freshness is historical on inspection; completed verification artifacts
remain byte-pinned and tampering is reported. Interrupted journals require
reconciliation; repeated submit never resumes a missing outcome or replays work.

Measured values include API-local elapsed time and prompt/context bytes. Provider
tokens, reasoning tokens, lifetime usage, retained context tokens, corrective
turns, CPU/GPU/RAM peaks and billing are null with coverage reasons. Monotonic
elapsed time is not trusted upstream ingress, queue time or provider latency.
No hidden reasoning is collected. Per-stage adapter receipts report observed
monotonic or wall latency and effect dispatch counts; unavailable stage tokens
and resource peaks remain explicit. WebSocket/OpenTelemetry, authenticated
checkpoints and end-to-end native bypass denial remain unqualified.


## Explicit source mutations

An exact executable plan may opt into `mutation`: ordered `steps` name a child
`command_id` and bounded Rust-source `writes`, each with a relative `path` and
nullable exact `before`/`after` SHA-256. Null denotes permitted creation/removal.
All children must run serially with an explicit dependency on the preceding child.
The controller retains original model/context and preimage artifacts before Submit.
Before each launch it compares the entire manifest corpus with the expected
intermediate inventory, while immutable controls/programs and raw memory revision
stay pinned. Declared writes require original user write scope. This monitors the
explicit corpus and pinned controls; opaque descendant effects outside it remain
unqualified cooperative coverage.

The mutation plan must pin an immutable applied `research_plan` containing the
final exact corpus inventory. The refresh uses this explicit override with the
existing Researcher validator, without changing the manifest, old plan, authority,
accepted baseline or original context. A predicted successor snapshot is only a
recovery discriminator: actual source bytes, verified model, Researcher binding,
publication pointer and reconstructed post-edit context are checked before Verify.
Typed criteria still require real captured successful command evidence. The report
and typed episode retain both revisions through an immutable refresh receipt.
When all declared mutation commands complete successfully and a later verifier
exits nonzero with complete capture, the pipeline retains the terminal process
receipt and checks the actual final corpus against the admitted inventory before
refreshing it under live authority. It records a process-failed episode against
the refreshed context and leaves the goal unverified. A blocked refresh can be
retried by advancing the same terminal pipeline ID.

Known source effects never authorize another Submit or backend ID. Failed refresh
retains `mutation-pending.json` and pending `memory-capture.json`; resolve the
recorded blocker and advance the same ID. Failed import retains the immutable
capture intent/outcome and leaves publication pending. Exact orphan model artifacts
may be published only after complete candidate-byte comparison; foreign or partial
artifacts block without replacement. Repeated advance never reruns mutation commands.

Project memory uses persistent OS locking at `writer-v2.lock`, so a new-protocol
crash releases the lock without deleting evidence. Legacy `writer.lock` markers
remain protected and block import unless the mutation plan pins
`memory_lock_recovery`. That controller receipt must be trusted as an exact
`authority_sources` binding by project memory policy and contain schema revision1,
exact `legacy_marker_sha256`, `terminal:true`, nonempty `writer_identity` and
`reason`. The legacy marker is preserved. Supplied terminality and local identity
are cooperative evidence, not OS-authenticated proof; unknown writers require
reconciliation rather than lock stealing.
