# Contained jobs and agent coordination

These tools are opt-in execution/communication helpers, separate from end-of-task
critics. No model, GPU, cloud key or additional daemon is needed. They do not
intercept arbitrary Codex/Claude/Hermes native calls. Enroll the workflow explicitly;
existing sessions must reconnect to discover a newly installed MCP tool.

## Job enrollment

Discover `job_run({request:{action:"schema"}})` or `kritic job --schema`.
Create `<KRITIC_HOME>/execution.json` (normally `~/.kritic/execution.json`):

```json
{"version":1,"enabled":true,"allowed_roots":["/absolute/approved/project"],
 "allowed_programs":["/absolute/path/to/python3"],"max_active_jobs":2}
```

Choose real canonical paths; Windows paths work too. Exact executable and cwd
enrollment is an operator policy, **not a filesystem/network sandbox**. An enrolled
interpreter or build tool can perform its ordinary side effects. Before submit,
the calling agent must satisfy host permissions, declared worktree scopes, tool
update gates and resource admission for every actual command. Kritic does not
automatically replay host hooks for nested commands. `authorization` records that
evidence; it is caller-attested and grants no new permission. Do not submit a job
when a required gate cannot inspect/authorize its children.

Example request (replace the program/cwd with your enrolled paths):

```json
{"action":"submit","plan":{"job_id":"check-current-input-v1",
 "goal":"Validate the pinned input and summarize its result",
 "authorization":"User-authorized validation; enrolled gates checked for both commands",
 "input_revision":"git-sha plus input-sha256",
 "completion_criteria":["Pinned input passed validation; summary matches retained evidence"],
 "batch":{"commands":[
   {"id":"check","program":"/absolute/path/to/python3",
    "args":["validate.py"],"cwd":"/absolute/approved/project"},
   {"id":"summarize","program":"/absolute/path/to/python3",
    "args":["summarize.py"],"cwd":"/absolute/approved/project",
    "depends_on":["check"]}],
 "concurrency":1,"timeout_s":120,"max_output_chars":4000}}}
```

CLI: `kritic job --request /absolute/job.json`; stdin accepts the same JSON.
MCP: put the same request inside `job_run.request`. There are no implicit commands,
automatic retries, generated code execution or automatic model fallbacks.
Use the separate local `cli_run.task` read/search loop when a configured local
planner is appropriate; a job executes an explicit approved batch, not arbitrary
model suggestions. Child commands have null stdin: interactive jobs are unsupported.
Use the host's interactive interface for them; do not wait indefinitely for input.

## Observe once and wait for changes

### Long builds: supervise execution instead of extending a tool call

A command timeout and a client connection timeout are different limits. A host
may disconnect a blocking call at 300 seconds even when its command requests 600.
Increasing that command timeout does not extend the host connection. Never infer
that the command stopped, and never replay an unknown mutation to recover output.

For hosts with enabled `execution.json` enrollment, MCP `cli_run` rejects requests
whose execution budget exceeds `sync_call_budget_s` (default 240 seconds), before
starting any command. Its `durable_job_required` response supplies the job setup
and recovery recipe. The operator can set this profile field to the actual host's
budget (1–600 seconds). This is a synchronous-call guard, not a detached-job limit;
it does not promise that shorter calls cannot disconnect or that unenrolled hosts
intercept long commands. Direct CLI execution keeps its existing contract.

For a known long-running, authorized command, submit a durable job with a stable
ID. Add `"supervision": {}` to its plan and set `"batch": {"timeout_s": 0, ...}`.
This explicit combination runs until completion or cancellation, independently of
short client check-ins. Ordinary blocking `cli_run` calls still reject zero.
To impose a deliberate execution ceiling, use
`"supervision": {"max_runtime_s": 3600}` instead. Explicit child `timeout_s`
limits are also honored. Check-ins never silently renew those limits.

The deterministic local worker owns the command loop; no cloud or local language
model is required to keep it alive. After submit returns, the client may disconnect
and use `status` or `wait` from a new connection with the same job ID. A wait
deadline means observation finished, not execution finished. If submit itself
disconnects, observe that exact ID first; do not invent a replacement ID.

Packets include worker heartbeat, active commands, elapsed time and observed
output-byte activity. Quiet output is **not** proof of a hang. A stale heartbeat
indicates that the observer is unresponsive; it does not establish whether the
command or its external effects stopped. Retain the job and reconcile evidence.
The main cursor and `changed` flag describe command outcomes, launches and
cancellation. Progress is a separate current observation: inspect it even when
`changed:false`. Heartbeat ticks do not repeatedly return saved command output.

For measurable work, a supervised command can atomically publish this bounded
JSON to the path provided in its `KRITIC_PROGRESS_FILE` environment variable:

```json
{"completed": 25, "total": 100, "unit": "items", "label": "Checking input records"}
```

These are command-reported counters, not task approval. ETA requires advancing,
consistent samples separated in time and expires when progress becomes stale.
Without that evidence it is `null`, with a reason. Output bytes, CPU activity,
elapsed time and model guesses are not completion percentages. Do not fabricate
a total for a compiler that does not expose one.

Use the packet's suggested check-in interval with bounded native waits; keep one
observation channel. Inspect raw logs only on failure, missing output or a concrete
stall. Cancellation, process-tree containment, resource admission, enrollment,
permissions, ownership and update checks continue to apply to every child.

Submit returns a stable ID, cursor and permanent evidence directory. A hidden
per-job worker continues across ordinary MCP-client disconnects, without a watcher
per client. Repeated submission of the same ID and normalized plan observes it;
changed content under that ID is rejected. Never invent a new ID to replay an
uncertain mutation. Worker binaries must remain installed until their jobs finish.

```json
{"action":"wait","job_id":"check-current-input-v1","after":"returned-64-character-cursor","wait_ms":30000}
```

Default wait is 30 seconds, maximum 60. It reads durable changes internally and
never starts a command. Routine successful checkpoints stay internal until
completion or the wait deadline; a newly observed command failure returns early.
Unchanged packets omit command outputs. Use the returned
cursor for the next wait; batch independent waits in host Code Mode. `status` is
an immediate diagnostic, not a second polling channel. `cancel` requests cooperative
termination and stops further scheduling; the terminal receipt follows reaping and
capture. Completion that wins the race stays complete. Cancellation/timeouts may
leave already-performed side effects: do not retry them automatically.

Command output is bounded in model context, with full captured stdout/stderr and
per-command exit codes retained under the job directory. Capture retains the
existing 16 MiB-per-stream ceiling; overflow is an explicit incomplete-capture
failure. Shared preview limits apply to output text, not all JSON metadata. Exact
errors and omitted-content indicators remain available. Request JSON, launch IDs,
per-command checkpoints, final receipts and worker identity are correlated by job
and command IDs. These traces cover this executor, not opaque native host calls.

`succeeded` means the commands exited successfully with complete capture. It does
not approve the task: packets retain `goal_verified:false` and `approval:null`.
The frontier verifies declared `completion_criteria` against retained evidence
and task-specific checks before accepting the deliverable.

Limits: 16 commands, 1–4 explicit concurrency, a 600-second overall deadline for
legacy bounded plans (supervised plans use their explicit policy), 2,048
inventory entries, and the profile's active-job cap (default two). Per-job concurrency
also cannot exceed that cap; this is not a machine-wide RAM guarantee. Unknown
jobs conservatively retain an admission slot until explicitly reconciled.

The worker holds an OS lease and records PID/start identity. A claimed job cannot
be claimed again. If it disappears without a terminal receipt, observation returns
`outcome_unknown` and preserves evidence instead of rerunning commands. A worker
crash does not prove that all external effects stopped. Reconcile actual artifacts
and processes before operator repair. This release does not automatically resume
unfinished operations after a worker crash or guarantee exactly-once side effects.
The final receipt binds the admitted plan and is authoritative: if publication of
the small state mirror is interrupted, observation validates the completed receipt
and recovers its terminal status. Missing/mismatched outcomes remain explicit errors.
Windows commands start suspended, enter an owned kill-on-close Job Object, then
resume. Unix retains the unreaped root/group identity through output draining.
This strict lifetime containment applies to enrolled jobs, not ordinary `cli_run`
calls; legacy managed-service launch behavior remains available through host tools.
Cancellation also covers the period after root exit while descendants hold pipes.
Windows worker launch disables handle inheritance, so a detached worker cannot
keep the submit client's capture pipes open. Null standard streams and hidden
creation flags alone did not provide that guarantee in the live test. A barrier
regression requires capture EOF before releasing the worker, followed by a
same-ID completion check. The native boundary follows
[CreateProcessW handle-inheritance semantics](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw).

Durable identity and deferred result retrieval also follow the separation described
by [MCP Tasks](https://modelcontextprotocol.io/specification/2025-11-25/basic/utilities/tasks).
Kritic's JSON job tool and CLI work without native Tasks negotiation; this is not
a claim that a connected client supports that experimental protocol extension.
Bounded commands must not be used to launch persistent services; owned descendants
are stopped when capture finishes or fails. Use the managed service launcher instead.
Nothing in job control transfers worktree ownership or restarts an agent session.

## Explicit pull-based mailbox

Discover `agent_mailbox({request:{action:"schema"}})` or `kritic mailbox --schema`.
Each room/recipient has a durable journal. Sender/recipient IDs are caller-declared
metadata within the local account, not authenticated identities or access control.
Supply one valid agent-message v1 JSON **string**; no rewriting occurs:

```json
{"action":"post","room":"input-audit-r1","recipient":"lead","sender":"producer",
 "task_id":"cold-context","message_id":"producer-progress-1",
 "message":"{\"kind\":\"update\",\"summary\":\"Validation running\",\"refs\":[\"reports/validation.json\"]}"}
```

`message_id` is idempotent: identical retries return the original sequence; changed
content under that ID is rejected. Unknown/duplicate fields, excess bytes/words,
placeholders and agent pleasantries are rejected against the existing contract.
The embedded schema is generated from `integrations/agent-messages/contract.py`;
its parity test prevents silent schema drift. Rust performs validation at runtime,
so end users need no Python for these tools.

Pending `update` messages from the same sender/task coalesce for delivery. A later
message for that task supersedes old progress; results, blockers and questions are
never coalesced. Every original message remains in history. Read or wait with a
separate cursor for each room/recipient:

```json
{"action":"wait","room":"input-audit-r1","recipient":"lead","after":0,"wait_ms":30000}
```

`read` supports `limit` (1–16, default eight) and a shared event-output budget
(5,000–16,000 characters, default 6,000). Follow `has_more` and the returned cursor;
never advance beyond delivered/superseded events. `ack` accepts `through` and marks
delivery acknowledged without deleting history. Reads do not acknowledge messages.
An old cursor may observe acknowledged/superseded sequence gaps; these are explicit
delivery decisions, not lost terminal messages.

The journal retains up to 4,096 events, 256 pending messages and an 18 MiB serialized
budget per room/recipient. Capacity errors are explicit and publish nothing; retain
the existing history and choose a new room or use the host's urgent channel.
There is no automatic cleanup. A mailbox wait delivers newly available messages
to its caller; it does not inject notifications into native sessions or replace
host delegation, interruptions, permissions, ownership or required user questions.
Use the native urgent channel when a blocker must interrupt an agent immediately.
Routine progress does not wake a mailbox wait early: it coalesces until the
deadline. A task, question, blocker or result can wake it when visible in the
bounded page. Follow pagination promptly to reach later messages.
`urgent_pending` exposes bounded task/question/blocker/result references even
behind a page of progress, and wakes a wait. Use `get` with `room`, `recipient`
and `message_id` to retrieve one exact message without moving the delivery cursor;
then consume/ack the ordered stream deliberately. Nothing is silently acknowledged.

For enrollment, give each bounded assignment its room, actual identities, scope,
completion criteria and evidence location. Post routine progress to the mailbox;
the parent consumes bounded deltas at useful decision points. Keep native dispatch
for starting assignments and urgent control. Do not forward full history or create
an acknowledgment-only conversation around each update.

## Evaluation and limits

Regression tests cover cancellation, descendants, failed dependencies, durable
receipts, lost workers, unchanged waits, coalescing, pagination, duplicates, concurrent
publishers and schema parity. Compare matched tasks and required outcomes before
claiming savings. A smaller packet or fewer frontend wrappers is not a billing
measurement. Provider/model token accounting remains in the token critic; this
executor makes no subscription-cost claim and performs no automatic context trimming.
