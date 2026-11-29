# Command batching and context budgets

For a goal whose next reads depend on previous evidence, use the
[local Qwen/Kev evidence loop](local-tool-loop.md). It owns the bounded local loop
without a frontier call between reads. Batches below execute already known commands.

For native-only execution and inner dispatch checks, see the
[Code Mode funnel adapters](../integrations/code-mode/README.md).

Code Mode saves work only when one execution does several useful operations and
returns a small decision packet. Wrapping each command in JavaScript and printing
its entire result preserves the expensive model turn between every command.

## Batch before returning to the model

Use the existing `cli_run` MCP tool from Codex, Claude or another client. No model,
GPU or additional eagerly advertised tool is required. Its optional `batch` field
has a deferred schema: request `{"batch":{"schema":true}}` once when needed, then
reuse the contract. Do not rediscover a known schema for every invocation.

```json
{
  "batch": {
    "commands": [
      {"id":"status","program":"git","args":["status","--short"],"cwd":"/project"},
      {"id":"owners","program":"rg","args":["-n","--max-count","6","PipelineConfig|StageSettings","src"],"cwd":"/project"},
      {"id":"types","program":"rg","args":["-n","--max-count","6","struct Stage|interface Stage","src"],"cwd":"/project"}
    ],
    "concurrency": 2,
    "max_output_chars": 4000
  }
}
```

Commands use executable plus argument arrays, never a reconstructed shell string.
There are at most 16 commands. Concurrency defaults to **one**; explicitly select
2–4 for independent operations with enough memory/CPU. Mutating commands need the
same authorization and declared worktree/file scopes as ordinary command calls.
Batching grants no new permissions. Host hooks see an outer call, not necessarily
every child; opaque commands remain the caller's responsibility. Do not use batch
execution to bypass ownership, update checks, host approval or sandbox rules.
The shared execution deadline defaults to 120 seconds (`timeout_s`, maximum 600).
Children receive at most the remaining time; unstarted work is skipped when the
deadline expires. Process termination and stream collection add bounded cleanup time.

`depends_on` lists earlier command IDs. A failed prerequisite skips dependents;
unrelated commands still finish. `stop_on_error=true` also skips unstarted work
after an observed failure. Already running commands finish. Nonzero exits, timeouts,
capture failures, invalid JSON and missing JSON pointers remain explicit failures.
In particular, `rg` exit 1 means no matches; it is not silently converted to success.
Invalid batch structure, missing programs and invalid directories are checked
before launching any command. External state can still change after validation.

No command is retried automatically. This matters for mutations: recover evidence
from the returned directory rather than rerunning a command merely to see output.
Use `dry_run=true` inside `batch` to validate and resolve without executing.

## Return the evidence needed for the next decision

Each command may specify one deterministic output projection:

```json
{"id":"checks","program":"gh","args":["pr","view","44","--json","statusCheckRollup"],
 "output":{"json_pointer":"/statusCheckRollup"}}
```

Or use `"output":{"contains":"error"}` to keep matching literal stdout lines. Selection
does not prove omitted material irrelevant. JSON projection applies to stdout;
stderr is retained as a preview so diagnostics are not silently filtered away.
The shared `max_output_chars` budget covers stdout/stderr previews across the batch,
including clipping markers; statuses, errors and evidence paths add JSON overhead.
It is a character budget, not an exact tokenizer or account-usage budget.

Persistent request/checkpoint/result files and raw stdout/stderr are written under
the configured `runs_dir`, outside disposable scratch. Each stream is capped at
16 MiB. Exceeding the cap, disk/write/read failure or inherited-pipe timeout marks
capture incomplete and the command unsuccessful. In-memory preview retention is
bounded while output is drained. Partial evidence is kept. There is no automatic
cleanup, redaction or retention guarantee; treat command arguments and output as
potentially sensitive. Read the saved stream in bounded ranges or run a focused
analysis against it without re-executing the original command.

Single-command MCP calls also preserve raw evidence and default to 2,000 preview
characters per stream. An explicit `max_output_chars` still selects a larger
preview. The Rust library's legacy `run` helper remains available for callers
that do not request persistent evidence.

## Orchestrator discipline

### Completion waits instead of repeated inspection

Observed session evidence showed the same 1-second empty `write_stdin` request
16 times and the same build-log/process inspection 14 times in one 50-minute window.
Those counts identify a workflow to inspect; they do not prove every call was
unnecessary or establish billed savings.

1. Start the authorized command once. Retain the returned session/job ID and raw
   evidence path; do not rerun the command to recover its output.
2. If still running, use the host's native completion wait with a 30–60 second
   budget, capped at its supported maximum. Empty `write_stdin` polls should use
   `yield_time_ms: 60000` where supported, rather than `1000`. A `functions.exec`
   cell ID uses `functions.wait`; it is distinct from an exec process session ID.
3. Use one observation channel. Do not also tail the same log and list compiler
   processes on every wait. Read a bounded log excerpt after failure, missing
   output or evidence of a stall. Preserve interactive input and cancellation.
4. For independent jobs, wait together using `Promise.allSettled`, retaining each
   job's identity. Return compact status, new diagnostic lines and evidence paths.
   Keep waits bounded to 60 seconds so the host can process steering and progress.
5. Recheck successful evidence only after a relevant input/revision changes or a
   named uncertainty/freshness interval requires it. Mutations are never cached
   or replayed; required post-change validation still runs.

Example inside native Code Mode, with an actual running process session:

```javascript
const result = await tools.write_stdin({
  session_id: runningSessionId, chars: "", yield_time_ms: 60000,
  max_output_tokens: 2000
});
text({exit_code: result.exit_code, session_id: result.session_id,
      output: result.output});
```

Do not turn a single long wait into an unbounded polling loop. A genuinely
interactive job may need prompt handling sooner. These are portable agent
instructions, not a claim that Kritic can intercept every opaque host call.
Verify adoption using actual model-response counts and required evidence parity;
changed workload, caching and overlapping windows confound apparent savings.

### Decision and evidence discipline

- Define the decision and required evidence before dispatching. Batch the known
  independent searches/reads/checks for that decision, then reassess the results.
- In host Code Mode, use `Promise.allSettled` for independent tools and retain
  identifiers/statuses. Project results in code before printing; do not `text`
  every full tool response. Mutations and dependent steps remain sequential.
- Reuse facts already observed at the same revision. Recheck when an input or
  relevant revision changes, rather than repeating broad inventories.
- Give reviewers a narrow question, exact files, a stopping condition and a small
  result contract. A broad reviewer doing thousands of searches is another full
  agent workload, not free validation. Avoid repeated acknowledgment/status messages.
- Wait for a meaningful completion/event instead of asking for progress every
  second. Prefer one bounded job and a terminal result over repeated short polls.
- After a bounded investigation fails to resolve the decision, state the missing
  evidence and reassess the framing. Do not continue an unbounded tool loop.

These are execution and adoption controls. Kritic cannot intercept arbitrary host
`functions.exec` code, remove existing conversation history, measure the user's
subscription quota reliably or start a fresh session without host support and
authorization. Do not claim an account-wide saving from an output-size benchmark.

## Evidence motivating this change

A local Tower Sim audit found 14 sessions with calls, approximately 12,000 tool
calls and 24 million uncached input tokens. Of 9,935 host `exec` wrappers, 8,887
contained one literal nested tool call; only 45 used explicit `Promise` batching.
Tool outputs totaled approximately 40 million characters. No Kritic workflow or
`cli_run` calls appeared in those logs. The main session averaged approximately
236,000 input tokens per recorded model step, mostly cached. These observations
describe that captured workload; they are not a general billing model or proof
that all its work was unnecessary.

The earlier [Git/CI workflow benchmark](tool-efficiency.md) measured a controlled
small fixture. It did not establish that large real orchestrations would adopt
batching automatically. Validate command counts, required evidence, failure
handling, model turns and usage on matched real tasks after enabling this path.
