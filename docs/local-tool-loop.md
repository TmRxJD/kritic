# Local evidence orchestration

Give Kritic a bounded evidence goal once. Local Qwen proposes reads/searches;
Kev selects the next typed action; Rust executes it and repeats without a cloud
model turn between steps. The frontier agent reviews the returned evidence and
owns edits, tests and final decisions. Kev never generates code.

Use the existing `cli_run` tool with `{"task":{"schema":true}}` to discover the
deferred contract once. `task`, `batch` and single-command arguments are exclusive.

```json
{"task":{
  "goal":"Find the implementation setting the default command preview budget",
  "cwd":"/absolute/project",
  "corpus":["src/server.rs"],
  "local":{"url":"http://127.0.0.1:11440","model":"qwen3.5:9b-text-local"},
  "budgets":{"steps":12,"timeout_s":240,"output_bytes":4000}
}}
```

The explicit corpus is the only readable source. There is no implicit repository
index. Symlink escapes, generated dependency/build directories, unsupported actions,
repeated actions and exceeded budgets cause escalation. This first executor supports
literal search and bounded line reads. It cannot call arbitrary host MCP tools,
run a shell, write files or implement the requested change. Use command batches
for known approved commands, and native host Code Mode for other available tools.

Qwen must already be available through a numeric loopback HTTP OpenAI-compatible
endpoint. Kev must be configured locally. There is no automatic model download,
service startup or cloud fallback. Omit `local` only when the operator has created
`KRITIC_HOME/tool_loop.json` (normally `~/.kritic/tool_loop.json`):

```json
{"version":1,"local":{"url":"http://127.0.0.1:11440","model":"qwen3.5:9b-text-local"}}
```

The example uses gpu-pipeline-router's scheduler-owning HTTP endpoint, not a
private Ollama worker port. Keep the router's GPU placement and memory admission
policy. A direct Ollama endpoint is an explicit operator deployment and must have
its own resource controls; loopback validation alone does not establish scheduler
ownership. Dedicated Kev and Qwen GPUs can remain active together.
The runner uses `/v1/chat/completions` with a strict action response schema.
Hybrid Qwen reasoning is enabled by default with a 2,048-token local output cap;
set `local.reasoning=false` for a compatible non-thinking model (512-token cap).
In exact saved-request replays, the tested hybrid model chose broad scans and
redundant reads with reasoning off / 512 tokens, and the targeted search and
evidence-backed finish with reasoning low / 2,048 tokens. Both settings changed;
their individual effects were not isolated. These are local tokens, not cloud
subscription tokens.
The router's Ollama-compatible `/api/chat` is for vision;
it is not the text-planning endpoint. Context allocation remains router policy.
Cold model loading can take several minutes; the default job budget is 240
seconds, leaving response headroom below common 300-second MCP limits. An explicit
300-second budget requires a longer client timeout. Choose a smaller budget for
warm workers. A timed-out HTTP
request does not guarantee cancellation of a job already admitted by an external
model server; its scheduler and stage limits still govern that work.

Defaults: 12 steps, 240 seconds, 256 files, 256,000 source bytes and 4,000 serialized
evidence bytes. Bounds apply to the whole local job. Context and model responses
also have fixed caps. The output budget covers evidence, not JSON status overhead.
Every result retains a permanent evidence directory with request, proposed actions,
control inputs, decisions and source/excerpt hashes. Interrupted partial runs are
preserved. Inputs and traces can contain sensitive source; retention is not redaction.
Exact bounded planner states, HTTP requests and raw completed responses are retained
for replay. Terminal Kev review receives the full selected packet within its cap;
gathering previews are explicitly labeled.
Successful packets include only the evidence IDs selected by the local planner;
the full collected evidence remains in `evidence.json`. Escalations return partial
evidence for diagnosis. Selection remains an untrusted model judgment.

`evidence_gathered` means observed evidence was retained; it does not establish
that the goal is satisfied or the source is correct. `escalated` includes the exact
reason and partial evidence. Kev routing confidence is uncalibrated: the conservative
0.85 probability/confidence gate is a routing policy, not a correctness probability.
Independently check the returned locations and hashes before acting. No quota or
general task performance saving is claimed from a narrow smoke test.

## Live control checks

A real MCP smoke using local Qwen3.5 9B and Kev-4B completed the repository's
default-preview assignment lookup in two local steps through one `cli_run.task`
call. The selected implementation/value and source/excerpt hashes were checked
independently. No frontier callbacks or cloud model requests occurred inside that
job. This is one narrow retrieval case, not a production accuracy or billing benchmark.

A local Kev-4B check exposed an ambiguous original control question: an initial
search was rejected because the loop had no evidence yet. The clarified contract
distinguishes gathering from finishing and offers only phase-legal choices,
retaining the 0.85 gate unchanged. On four
targeted states, the gate admitted the relevant search and grounded finish and
blocked an irrelevant search and empty finish. Kev's top label for the irrelevant
search was actually wrong; its low confidence blocked it. These checks demonstrate
why the deterministic boundaries, uncertainty gate and frontier evidence review
remain necessary. Four states are not a calibrated accuracy benchmark.
