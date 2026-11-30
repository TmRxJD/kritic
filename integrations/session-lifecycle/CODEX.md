# Codex native integration

Native adapter verified against installed `codex-cli 0.171.0-alpha.13.2` on Windows.
The local app-server accepted all six event registrations, with no validation
warnings/errors. Registration and Python subprocess tests are distinct from
trusted execution by a live Codex conversation. Hook trust must be reviewed in
Codex; this installer never writes trusted hashes or bypasses that gate.

## Supported boundaries

| Native event | Kritic action | Control limits |
| --- | --- | --- |
| `SessionStart` | Inspect persisted counters | Resume/compact does not reset conversation length. No automatic handoff is read. |
| `PostModelRequest` | Count each `request_id` + `attempt_number` once; record provider input/output | Diagnostic only. Cannot reject or rewrite a model request. Failed/cancelled attempts count too; missing usage remains unknown. |
| `PreToolUse` | Count stable `tool_use_id` once | Counts tool requests, including requests another hook might deny; not proof of execution. Model callbacks pass zero tool calls to avoid double-counting. |
| `UserPromptSubmit` | Preserve original prompt, invalidate old checkpoint, gate next turn | Observe never rejects. Enforce returns the native prompt-block schema. |
| `Stop` | Record observed boundary and warn | Unknown task completion remains unknown. Enforce due returns `continue:false`; never `decision:block`, which would create additional inference. |
| `PostCompact` | Mark current context unknown | Conversation response/output/tool counters persist. Maintenance-model usage counts as attempts without replacing the task's current input measurement. |

The issuing `thread_id` is used for model events, rather than folding every child
into the shared parent session. Other native events use their `session_id`.
Cross-thread boundary/ownership coverage is not claimed when the host cannot
provide matching identities. Models without tool calls still generate model-hook
accounting, but cannot be interrupted at each request by these diagnostic hooks.
Long single turns can exceed a budget before Stop. A true per-request hard cap
needs a controlling app-server client; this adapter does not pretend to supply one.

Attaching after startup, resuming an unobserved chat, or receiving a first event
without a genuine fresh-start callback records a persistent coverage gap. Observed
counts are then lower bounds, not complete conversation totals. A later resume or
compaction cannot clear that gap. No full historical transcript is ingested on
every hook, and missing earlier activity is never treated as zero.

## Enrollment

Create private permanent policy/enrollment files. Use observe first:

```json
{
  "version": 1,
  "projects": [{
    "root": "/absolute/project",
    "task_id": "explicit-stable-task",
    "policy": "/absolute/private/policy.json",
    "database": "/absolute/private/lifecycle.sqlite3",
    "evidence": "/absolute/private/native-events"
  }]
}
```

Paths are absolute; longest enrolled root wins. Unenrolled projects are unchanged.
Declare worktrees separately. `task_id` is an explicit task lineage, not an inferred
classification of every future prompt. Keep the same task ID for its authorized
continuations; unrelated tasks need separate enrollment/journals. Never reset a
session's counters by changing its ID or policy.

```text
python deploy_codex.py --runtime-root /absolute/runtime/codex-lifecycle \
  --hooks /absolute/codex-home/hooks.json \
  --enrollment /absolute/private/enrollment.json \
  --python /absolute/python
```

The installer preserves existing groups, retains a backup, copies immutable
content-addressed runtime files and atomically replaces the hooks file. Repeated
installation is idempotent. Its active manifest identifies the exact registration
it owns; upgrades replace only that registration rather than accumulating handlers.
It does not edit Codex `config.toml`, approval settings, login state or hook trust.

Open `/hooks` in Codex and review/trust these exact definitions. Current Codex
requires review of non-managed hooks before execution. Untrusted or modified
hooks are skipped; a valid `hooks/list` registration alone does not mean protection
is active. Start/resume a test conversation after trust and inspect the journal
before enabling enforce. Do not automatically enable enforcement for every repo.

The hook retains prompt evidence and compact event metadata locally. It does not
copy tool arguments, credentials, tool output or assistant bodies into a second
transcript. Normal hooks return `{}`. Warning and block messages include an exact
status-command argv with the actual session and enrollment paths; no missing-tool
bootstrap is needed. The standalone status command remains available outside a
gated prompt:

```text
python -I /absolute/runtime/codex_host.py --enrollment /absolute/enrollment.json \
  --status --session ACTUAL_THREAD_ID --cwd /absolute/project
```

Unsupported payloads are surfaced and recorded as durable coverage gaps when a
session is identifiable. Enforce-mode prompt handling blocks on that unknown
coverage; observe remains nonblocking. A source defect must be repaired and
coverage reconciled explicitly, not hidden by deleting its journal. Unknown
current-context telemetry after compaction remains unknown; a context-limit policy
can therefore require review before continuation. Conversation-only enforcement
does not depend on estimating a fresh context.

This integration neither starts a replacement session nor transfers ownership.
It preserves the explicit global no-automatic-handoff policy. Fresh-session
controller enrollment, protected ledger acknowledgement and the existing worktree
transfer transaction are separate. No `Stop` hook loops, fork-as-fresh shortcuts,
subscription credential extraction or Remote Control bypasses are used.

## Evidence and tests

Run `python -B -m unittest discover -s integrations/session-lifecycle -p 'test_*.py'`
from the repository. Tests execute the installed `python -I` command, exercise
native-format model/prompt/tool/Stop events, and cover stale Stop/compaction
receipts, retries, missing telemetry, current-context separation, tool invalidation
and additive deployment. No model invocation is required.

Primary source: [Codex hooks](https://learn.chatgpt.com/docs/hooks), especially
model-request diagnostic limits, UserPromptSubmit blocking, Stop continuation
semantics and hook trust. The [upstream model-hook schema](https://github.com/openai/codex/blob/main/codex-rs/hooks/schema/generated/model-request.command.input.schema.json)
documents request/attempt identity; upstream main can be newer than an installed
release. Validate registration and actual observed payloads on the target host.
