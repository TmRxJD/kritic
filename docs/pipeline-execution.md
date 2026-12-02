# Governed execution adapter

Execution is enabled only by the operator-owned `pipeline-policy.json` `execution`
object. The caller cannot supply its own policy or a passing stage receipt.
The original prompt, source mapping and raw/typed request hashes remain retained.
The existing jobs/batch engine runs 1–16 top-level commands, respecting explicit
dependencies and concurrency. Governed execution requires its runtime callback;
a missing callback refuses the entire governed batch before any command starts.
Nested commands remain cooperative; this is not OS sandboxing or native interception.

## Operator setup

Keep the existing bounded ACS policy and current applied Researcher source model.
Configure the existing `execution.json` exact executable/root allowlist. This is a
real local operator boundary, distinct from native host permissions.

Add `execution` with:

- `plan`: absolute local `{path,sha256}` pin for the exact executable JSON plan.
- `memory`: the existing explicit `ungrep::memory_context::Request`; root and
  selected compartments must equal the ACS selection. The enabled project memory
  capture policy must exist even if its current store is empty. Unknown-effect or
  conflicting corrective evidence blocks planning before command execution.
- `required_gates`: nonempty names, each with exactly one configured `gates` entry.
  Missing requirements deny execution. Names alone or authorization strings confer
  no admission. Production configurations should require ownership, updates and
  resources, and a real external host-permission adapter when the operation needs it.
- `initial_wait_ms`: optional 0..60000 bounded initial backend wait; default 0.
- `capture_outcomes`: explicitly enable typed project episode import. The request's
  write scope must cover project `.kritic` and the existing memory capture policy
  must authorize the selected scope. No assistant-profile memory is written.

A pinned plan contains `version:1`, `original_prompt_sha256`, `input_revision`,
`context_snapshot`, `memory_sha256`, an existing `jobs::Plan` in `job`, and `criteria`.
Its goal/revision/criteria must match the retained source interpretation exactly.
Each criterion is `{kind:"stdout_sha256",description,command_id,sha256}` and grades
actual complete captured stdout bytes. Windows text producers may emit CRLF;
expected hashes must represent real bytes. Exit zero alone cannot verify a goal.
The current criterion set intentionally makes no generic semantic grading claim.
Executable files and input artifacts are bounded to 32 MiB each.

## Real installed gate adapters

A gate has `name`, executable `program:{path,sha256}`, optional `args`, source/config
`artifacts:[{path,sha256}]`, and optional typed `native` selection. Pin the actual
installed module/config closure in artifacts; a filename or unrelated downloaded
copy does not prove the active provider. Every configured pin is checked at launch.

Native adapters use the pinned Python interpreter without a shell:

- `native.kind:"coordinator"`: `script` pins the installed coordinator; supply
  `host`, `session_id`, `agent_id`, expected `generation`, and exact `worktree`.
  The real action=status response must contain the matching active edit owner.
  Cwd must remain in its worktree and declared write targets must fit exact scopes.
  Registered ownership does not authenticate the caller identity.
- `native.kind:"updates"`: pin installed updater `script` and `config`; supply
  `host` and `session_id`. Every actual inner executable/argv is passed to the
  installed updater's pretool hook. Its deny response blocks launch. Expired or
  unavailable checks remain denied with the installed refresh route; this adapter
  never marks an unsuccessful check fresh. Unenrolled tools and explicit exclusions
  retain the updater's stated coverage limits.
- `native.kind:"resources"`: configure `root`, `peak_disk_bytes`,
  `outstanding_disk_bytes`, `floor_disk_bytes`, `peak_commit_bytes`,
  `floor_commit_bytes`, and `physical_bytes`. Windows measurements use actual free
  disk space and GlobalMemoryStatusEx commit/physical availability. Budget failures
  deny launch. Reservation counts are operator-supplied cooperative accounting,
  not a quota or atomic storage broker. Unsupported global commit providers deny.

Without `native`, the pinned executable receives bounded JSON stdin containing
`binding_sha256`, immutable `intent`, and `phase:"launch"` for initial admission.
Each child's final callback supplies `phase:"child_launch"`, an exact resolved
`child:{id,program,args,cwd,evidence_dir}`, and a payload binding the intent and
backend plan hashes. It must return bounded
JSON `{allowed:true,binding_sha256:<same hash>}` with successful process exit.
Use this for actual external host adapters. An accepting fixture proves this
protocol and binding only, not ownership, updates, permissions or resource checks.
Gate stdout is bounded, stderr discarded, and timeouts kill only the owned adapter.

## Durable execution and recovery

Before Submit, pipeline writes immutable `intent.json` binding the source and raw
request, current context and mandatory memory projection, exact canonical backend
plan and ID, policy/source/program pins, typed criteria and configured gates.
The backend worker performs initial admission, then the required callback rechecks
source/memory/profile/program pins, backend identity and actual configured gates
immediately before every top-level OS spawn. Native updater checks at this boundary
receive that exact child's executable/argv/cwd. Controls are rechecked after the
adapters return; cancellation/deadline arrivals during admission still deny spawn.
Each successful callback durably writes a child-specific `launch-gate.json`, whose
hash is carried in the command outcome and the Verify journal. Denials retain
`launch-denied.json` and earlier outcomes. Read-only inspection verifies retained
child receipt pins. A gate receipt proves admission; it does not prove a process
started or succeeded. `process-started.json` records actual OS process creation.
Job status separates `claimed_commands`, `known_spawned_commands` (also exposed as
`started_commands`), `denied_before_spawn_commands` and `unknown_spawn_commands`.
A scheduling claim without a start/outcome receipt remains unknown, including a
crash between OS spawn and durable recording; it never authorizes replay. Backend IDs already present before
this intent are rejected, even if their commands appear similar.

Submit occurs at one code site and is never replayed. `advance ID --wait-ms N`
accepts 0..60000, performs Status/Wait against that same admitted ID and progresses
verified terminal evidence. Repeated Submit is historical observation. Status,
result, inspect and prefix projection never execute tools or create context.
Transport loss, worker interruption, cancellation and unknown state never allocate
another backend ID. Missing backend evidence requires reconciliation; it does not
prove effects were absent. `cancel ID` uses only the existing backend Cancel.

Reconnection to Verify/Publish requires unchanged controlling policy/plan/context
evidence. A durable capture intent declares the exact episode before memory
import. Recovery recognizes a changed memory revision only if removing that one
exact episode reconstructs the original entire snapshot; unrelated drift blocks
publication. Its own import remains idempotent and preserves original provenance.
Cancellation binds the immutable admitted backend ID/plan and rechecks applicable
live ownership/host adapters without requiring unrelated source/update/resource
freshness. A changed owner cannot cancel a successor through the old intent.
The conservative source freshness check also rejects changed source inventories;
source-mutating jobs require an explicit research/context reconciliation before
further dependent stages. Current coverage is bounded operator-admitted commands
whose source context remains current; no autonomous source reanalysis is inferred.

Actual immutable terminal receipts and complete command captures back criterion
verification. Pipeline pins a retained receipt copy and its backend original;
read-only inspection reports changed verification artifacts. Only passing typed
criteria set `goal_verified`. Interrupted Execute-exit, Verify and Publish
checkpoints resume idempotently through `advance` without Submit. A local `report.json` is atomically published after
verification. External publication remains a separately authorized operation.

When enabled, terminal outcomes project through existing typed project memory:
`goal_verified`, `criterion_failed`, `process_failed`, or `unknown`. Exact original
source and outcome receipts remain under `.kritic/pipeline-memory/ID`; idempotent
record IDs prevent duplicate imports. All terminal paths, including immediate Submit failures and explicit terminal
advance, share idempotent capture finalization. Capture errors remain explicit retained
evidence. Failed/unknown episodes never authorize replay or become verified goals.
A stale ACS model can block import; preserve the outcome receipt for explicit
reconciliation rather than pretending the episode was published.

Every reached stage retains validated receipts, observed latency/effect attempts
and explicit unavailable token/resource coverage. Cross-process monotonic latency
is unknown; wall duration is separately labeled. No native enforcement, universal
permission coverage, hidden reasoning or invented billing metrics are claimed.
