# Explicit session lifecycle enrollment

For local Codex, see the [native event adapter and installation](CODEX.md).

This adapter is a host-neutral event gate, not a native hook installer or model
launcher. Requires Python 3.11+ standard library. Existing host integrations use
Python; evidence and source validation remain in Kritic's Rust continuity crate.
No GPU, Kev, Qwen or paid model is required.

Start with `policy.example.json` in **observe** mode. Keep the policy and SQLite
journal in permanent private project storage, such as `.kritic/session-state/`;
ignore that directory in Git. Never store requested work in disposable scratch.

```
python lifecycle.py --policy /absolute/policy.json --database /absolute/lifecycle.sqlite3
```

Supply one JSON object on stdin. Exit 0 is allow/observation, 2 is a blocked next
turn, and 1 is a contract/evidence/storage error. The host must honor the result;
errors are not permission to continue with unknown state. Reuse event IDs only for
identical mutation events. Duplicate delivery returns its original receipt.
`status` and `before_turn` observations require fresh IDs; an old allow decision
cannot authorize later work. Policy/task changes require an explicit migration,
not replacement of an existing journal or resetting a session counter.

Every event has exactly `event_id`, `session_id`, `task_id`, `kind`, and `data`.
`session_id` must be the host's actual conversation identity, not a model response,
turn, compacted window or a user-created label. Reusing the same session across
compaction preserves all counters. A genuinely fresh session starts new counters
while retaining the same task ledger. Identities and authorization are caller
attested; this is a cooperation contract, not an authentication boundary.

| kind | data | Required host behavior |
| --- | --- | --- |
| `model_response` | `response_id`, `tool_calls`; optional provider `input_tokens`, `output_tokens` | Submit once per actual model response, with a stable response ID. Input includes cached input. Output includes reasoning exactly once. Missing usage stays unknown. |
| `compaction` | `input_tokens` | Update current context size only; never reset conversation counters. |
| `user_input` | `source={path,sha256}` | Pin a permanent JSON source event and invalidate any prepared checkpoint. |
| `turn_complete` | `task_state=active\|complete\|unknown` | Emit only after native turn completion. Never infer this from a model's proposed stop. |
| `before_turn` | `{}` | Call before each next turn; honor block in enforce mode. Missing required usage blocks explicitly rather than pretending to be zero. |
| `status` | `{}` | Always accessible for diagnosis. |
| `checkpoint` | `report={path,sha256}`, `ledger={path,sha256}` | Supply the full covered Rust handoff report, not its compact wrapper. Rechecks original evidence and ledger ancestry; only at an observed boundary. |
| `launch_intent` | `controller_id` | Explicit enforce enrollment, due rotation, active task, boundary and checkpoint required. Persist returned intent before launching. Unknown intent means reconcile, not repeat launch. |
| `launch_receipt` | `intent_id`, `successor_session_id`, `receipt={path,sha256}` | The actual controller writes receipt JSON containing exactly intent ID, actual successor ID and controller ID. A pending card is not proof of startup. |
| `successor_ack` | `source_session_id`, `ledger_acknowledgements`, `report_sha256` | Submit under the actual bound successor's own session ID. Bind it to protected content. Then use worktree coordinator prepare/bind/accept; this gate does not transfer ownership. |

All pins use absolute existing files and SHA-256. Evidence is private and bounded.
Enforce mode needs an explicit user authorization reference. `controller_id` is
optional; omit it when the host cannot create and reconcile fresh sessions.
The example's limits are tunable operational budgets, not universal quality cliffs.
Warnings start at 75% of conversation budgets. Current context limits are separate.
Mean-context analysis lives in `session_critic`, not the conversation counter.

The current turn may finish after a limit crosses. The host gates the next turn;
it must keep status/checkpoint/recovery available outside that gate to avoid a
deadlock. Completed tasks do not launch successors. Source remains blocked after
launch/acknowledgement. Resume it only through an explicit reviewed recovery path;
never reset its journal to evade a budget or ownership reservation.

## Native coverage and setup verification

- Codex has an opt-in native hook adapter with model-attempt accounting and
  prompt/Stop boundary controls; see [coverage and trust](CODEX.md). Claude/Hermes
  can supply normalized events through their own explicit host integrations.
- Native pre-tool hooks: can guard tool calls, but cannot prove complete model
  response coverage or gate a tool-free model turn. Do not claim those semantics.
- MCP tools: session/handoff critics evaluate supplied evidence; they do not run
  before every model response or create desktop conversations automatically.
- Desktop/remote launch: verify the actual host API and policy at enrollment. If
  unavailable, use observe mode and durable checkpoints; do not promise automatic
  overnight continuation. No launch command is run by this script.

Before enabling enforce mode, run a disposable synthetic session through warning,
boundary block, status recovery, checkpoint, persisted unknown launch, real host
receipt, acknowledgement and the existing coordinator ownership acceptance.
Test controller restart between launch and receipt. Replaying an unknown launch
is forbidden. Recheck current workspace/user generation through the coordinator.
Full context hashes demonstrate delivery, not comprehension; independent semantic
review of continuation questions and original evidence is still required.

Task ledger heads are shared transactionally across sessions. A new session cannot
replace them with an unrelated generation-1 ledger, and enforce mode gates its
first turn until acknowledgement of the bound source launch. Fresh sessions get
fresh conversation counters; compaction in the same session never does.

Run `python -m unittest -v` in this directory. These tests are synthetic contract
proof, not an end-to-end native desktop rollover test or measured token savings.
