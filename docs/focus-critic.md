# Focus critic

The focus critic compares observed work with the original human goal and the
feedback applicable to the current criterion. It cites verified observations
and gives a concrete next check. A local model can explain a repetition as
productive or drifting based on the goal, evidence and counterevidence.

Enable `capabilities.focus = true` or `KRITIC_CAP_FOCUS=true`. Use
`kritic focus schema` for the request, observation and report schemas. Run
`kritic focus check --request focus-request.json` for one bounded window.
MCP `focus_critic` accepts `{"schema":true}` once, then a typed request or
`{base_dir, request_file:{path,sha256}}` in its compact `request` field. A
pinned request must belong to that workspace.

## Human intent

The native lifecycle adapter retains exact scoped `UserPromptSubmit`
envelopes for explicitly enrolled threads and actors. Each envelope binds the
project, task, issuing thread, shared native session and turn. The operator reviews its contents, pins the
entire envelope in the ACS capture policy, then imports the quote as
`human_intent` with `intent: goal` or `intent: feedback` and a matching
`occurrence` containing its thread and turn. Child occurrences also require
the exact `actor` from the receipt. This actor binds the child to the shared
native session. A first complaint requires no
prior record to supersede. Use a `corrective` record for a genuine correction.

For the original goal, the pinned continuity task ledger must cite the same
exact native envelope as the ACS record. Use a `codex_hook_prompt` capture and
`turn:<turn_id>` for that single prompt. Set `capture.codex_actor` for a child
capture to match its enrolled actor. Across threads, feedback requires a
reviewed `feedback` entry matching the exact original source of the ACS record.
The focus request selects applicable feedback by ID and precondition within
authorized compartments. Historical complaints stay in durable storage,
including lengthy quotes outside the active packet.

A newer native human turn clears the current observation run. The monitor
requires the reviewed request to acknowledge that source hash as
`intent.human_frontier_sha256` before offering new advice. The original goal
source satisfies this check for its own event. Reports include exact source
pins by default. Use `include_quotes: true` when an exact full quote is needed.

## Monitoring

`kritic focus observe --request focus-request.json --state focus-state.json
--notice focus-notice.json` runs the scoped observer. The state and notice
paths are workspace-relative. The observer leases its state file and
atomically updates its checkpoint and queue. Use `--once` for one iteration
and `--interval-ms` to adjust the check cadence within 250–5000 ms. Keep a
single admitted writer for each observation stream.

Rows carry a project, task, thread, actor, stable occurrence ID, increasing
sequence and typed observation. Preserve the sequence across rotation.
Fingerprints should cover the effective source revision, inputs, check or
hypothesis identity and observed outcome. A producer can include a short,
reviewed `excerpt` about the observable experiment and result. Supply only
safe summaries and hashes of tool input/output. An independent gate tag
credits progress only when a separately pinned obligation matches the exact
scope, criterion and check, and has a distinct effective input/outcome.

The cursor preserves incomplete rows by offset and revalidates cited rows
after a local decision. The queue holds a newly detected condition through
backlog and clears when the supporting evidence changes. Reports retain
historical coverage gaps. A later complete observation episode can still
qualify for scoring. A late attachment starts at EOF with a reported gap.

Set `use_model: true` for one local typed decision over excerpts of the
verified goal and selected feedback, current criterion and the cited recent
work and counterevidence. The service receives the bounded packet only.
Uncertain or unavailable model outcomes leave the deterministic check
available in the report. The automatic queue with model mode enabled needs
an evidence-backed drift or blocker disposition. Deterministic queue mode is
available when model mode is disabled.

## Native boundary path

Enrolled Codex projects can add a `focus` object with `project`, `thread`,
`actor`, workspace-relative `stream` and `notice` paths, and optional
`validation` rules. For Codex 0.171.0-alpha.13.2, enroll a root using its
native `session_id` as `thread` and `root:<session_id>` as `actor`. For
a thread-spawned child, use its native `agent_id` as `thread` and
`subagent:<session_id>:<agent_id>` as `actor`. The shared session comes
from the native payload. The adapter keeps raw native identity fields in
receipts alongside the derived `focus_scope`. Root `Stop` and
`SubagentStop` are separately scoped observations of an inactive stop hook.
When migrating an older enrollment, use a fresh stream and observer state for
the new scope.

A validation rule names `tool`, `input_sha256`,
`criterion`, a `basis` file pin, and a safe `excerpt`. The producer matches
exact canonical input hashes and the pinned effective basis, then retains
canonical outcome hashes. Unsupported callbacks and unrecognized tool
activities supply no inferred validation outcome. Native prompt, Stop and
recognized completion waits also have bounded observation projections.

At an eligible `PreToolUse`, the lifecycle adapter verifies the queue scope,
committed stream frontier and each cited row. It records an attempt once and
returns a fixed advisory via model-visible `additionalContext`. This never
grants permission, alters arguments or forces a Stop continuation. A
subsequent observed scoped `focus_critic` acknowledgement with the issued
nonce promotes the receipt from attempted forwarding to acknowledgement
observed. Query the lifecycle adapter's `--status` for those receipts.
[Codex hook output contract](https://developers.openai.com/de-DE/docs/hooks).

### Forward a reviewed correction

For an explicitly enrolled receiver, the optional `focus.correction` forwards
one exact completed Codex app user message at that scope's matching native
`PreToolUse`. The enrollment pins the retained human source and binds it to
the receiving turn. Use the same original source bytes as the reviewed ACS
correction when one is available.

```json
{
  "turn": "<receiving native turn_id>",
  "source": {
    "path": "authority/reviewed-correction.json",
    "sha256": "<64 lowercase hex characters>"
  }
}
```

The workspace-relative source holds the complete `event_msg` →
`item_completed` → `UserMessage` app record, with one text block of up to
4096 characters and a 64 KiB total file limit. The hook verifies the file
hash and forwards the exact text as advisory context. On that turn, the
correction takes precedence over observer notices. Invalid or stale
corrections allow the underlying tool to proceed.

The SQLite receipt retains the source pin, target turn, tool ID and delivery
state across compaction and later turns. The same source occurrence is
deduplicated within its enrolled scope, even if it is pinned to another
turn. Forwarding to a new task, session or actor requires a fresh, explicitly
matched enrollment. A later turn uses its own applicable correction. The
delivery receipt records forwarding independently of ACS activation and
progress scoring.

For a native canary, deploy the adapter with `deploy_codex.py` into an
isolated hook configuration, select lifecycle `mode: observe`, and verify
the versioned adapter and native `PreToolUse` and `PostToolUse`
registrations. Review the isolated definitions through Codex's native hook
trust flow. Bind the observed actor and turn, exercise an eligible tool
request, and query the adapter with `--status` to verify the attempted
forwarding and source pin. Observe an exact scoped nonce acknowledgement
before reporting delivery as acknowledged.

The source fixture exercises the producer, compiled observer and hook output
consumer. A live registration and trusted host acknowledgement still need
their own evidence. The observer sees supported events and selected excerpts.
Hidden reasoning and raw tool transcripts are outside its input.
