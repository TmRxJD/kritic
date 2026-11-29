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

Limits: 16 commands, 1–4 explicit concurrency, 600-second overall deadline, 2,048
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
