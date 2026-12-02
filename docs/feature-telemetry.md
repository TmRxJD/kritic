# Feature telemetry and tool compliance

Kritic records each MCP dispatch attempt before argument validation, and each CLI
command before execution. This includes unknown tools, invalid arguments, early
failures and disabled features. Recording does not require a model or GPU.
It measures Kritic execution; it does not observe every action in the coding app.

## Choose detail

Add these settings to your existing Kritic configuration, then restart its server:

```toml
[telemetry]
level = "features"
segment_bytes = 2000000
max_segments = 8
```

| Level | Records |
| --- | --- |
| `off` | No feature events or writer thread |
| `aggregate` | Call counts, outcomes, bytes and durations without feature labels |
| `features` (default) | Per-tool/CLI calls and correlated provider usage |
| `stages` | Features plus instrumented internal start/finish/audit measurements |

Environment overrides are `KRITIC_TELEMETRY_LEVEL`,
`KRITIC_TELEMETRY_SEGMENT_BYTES` and `KRITIC_TELEMETRY_MAX_SEGMENTS`.
Segment size is clamped to 16 KiB–16 MiB, count to 1–64 per process instance.
Defaults permit about 16 MB per instance, not a global disk quota. Existing
evidence is never automatically deleted. Long-running processes stop recording
when their segment budget is exhausted; `dropped` exposes the gap. New instances
have independent budgets. Review storage through a separately authorized cleanup.

## Inspect usage

- MCP: `feature_metrics({"request":{}})` returns up to 16 features ranked by calls.
  Use `{"request":{"limit":64}}` to expand, up to 256. Omitted rows are counted.
- CLI: `kritic telemetry` returns the full bounded aggregate.
- `status` includes this process's live recording health. `feature_metrics` adds
  the number of registered MCP tools, so newly registered tools inherit coverage.
- Evidence is JSONL under `features/` beside the configured audit log.

Root records include a unique call ID, parent ID when available, timestamp,
duration, surface, self-reported host, outcome and serialized payload byte counts.
Tool-result errors and transport errors are distinct. A critic rejecting code is
a domain rejection, not a failed RPC. Cancellation requests are recorded without
changing tool execution, killing subprocesses or replaying mutations. A dropped
call guard records cancellation, panic or abandonment when observable.

Task-local correlation follows instrumented async and blocking workers. Internal
provider usage and progress events can be joined by call ID. Stage metrics use a
scalar allowlist. Internal stages are instrumented boundaries, not a trace of
every function. Detached workers and separate processes need their own records;
their parent relationship is not automatically inferred.

## Privacy and attribution

Feature events retain no prompts, argument values, result bodies, raw error text
or source file contents. Serialized payload bytes are counted without retaining
the payload. An optional declared repository scope and
`KRITIC_TELEMETRY_SESSION_ID` are SHA-256 hashed; these are caller-supplied labels,
not verified identity or repository provenance. Host identity is self-reported.
Hashes can remain linkable and are not an anonymization guarantee.

This policy applies to the new feature stream. Existing review artifacts and
legacy audit logs have their own content and retention rules.

Provider input/output counts remain null when unavailable. Output already
includes reasoning where the provider defines it that way; never add it twice.
Payload bytes, timings and tool-call counts are not host input tokens, subscription
charges or savings. The report deliberately leaves host attribution and token
savings null. Compare matched workloads at the same revision using provider/host
usage before claiming savings.

The writer has a bounded 256-event queue and never blocks the operation on queue
capacity. Inspect `emitted`, `persisted`, `dropped` and `write_errors`. Health is
live for the current process; it is not a historical all-process loss counter.
A bounded two-second flush can fail. Missing completion records can mean an
in-flight operation, shutdown, crash or telemetry loss; they do not prove a tool
failure. Reports flag malformed rows and bounded-reading gaps. They inspect at
most 128 segments, 32 MB total and 16 MiB per file from a bounded directory scan;
this is retained evidence, not a complete chronological session census.
Durations are inclusive: adding nested durations double-counts time.

## Verify enforcement instead of assuming compliance

Run `python -I integrations/tool-router/tool-router.py compliance` from the source
checkout, or the exact installed router path. This reports configured hooks,
policy flags and coverage limits. Configuration alone reports activation as
unverified. A native hook invocation produces separate observed evidence.

For an explicitly enrolled test session:

1. Ensure Kritic `status` actually reports `cli_run` available. A successful native
   status/CLI response can enroll an existing session when CLI enforcement is on.
2. Trust the exact installed hooks using the coding app's native controls.
   Updating a script or hook definition can require renewed trust.
3. Attempt a harmless shell command through the native shell tool: it should be
   denied with recovery instructions. Execute the same approved work through
   `cli_run`; it must still pass ownership, update and host permission checks.
4. Confirm a native hook record includes host, event, call ID when supplied and
   enrollment state. Verify policy denial as well as successful recovery.

The router recognizes Codex `exec_command` and namespaced aliases alongside
Claude `Bash`/`PowerShell`. Recovery bootstrap permits only the exact installed
router's read/discovery commands. Mentioning its filename is not a bypass.
Policy exceptions deny enrolled shell/MCP operations while preserving Kritic and
coordination recovery tools. This is not a replacement for host sandboxing.

Native host coverage varies. Specialized/hosted tools and opaque nested wrappers
may not emit interceptable events. No prompt instruction or hook configuration
proves universal enforcement. Codex model-request hooks are diagnostic-only;
they cannot block a model call. Claude command-hook fail-closed behavior depends
on supported `onFailure: "block"` configuration and host version. This update
does not silently change native trust, install global policies or enable lifecycle
rollover. Test both hosts after installation before calling them enforced.

## Findings behind this update

The token critic separates `completion_waits`, `repeated_completion_waits`
and `repeated_work_candidates` within `repeated_inputs`. Native completion
waits of at least ten seconds and interactive stdin writes have separate
semantics. Classification of opaque script bodies remains heuristic.

The router audit also found shell-name coverage gaps, a filename-substring
bootstrap bypass, and existing sessions that never enrolled after capability
became available. Regressions exercise these paths. Code changes and fixture
denials do not prove the installed Codex host has trusted the hooks.

## Verification and measured overhead

The implementation's focused checks passed: 27 telemetry-related unit tests,
27 token-critic tests, an actual stdio MCP process test and 66 router checks.
The MCP test exercises unknown tools, invalid arguments and a successful model-free
operation, then verifies completion records and absence of a private sentinel.
Tests also exercise invalid UTF-8 report budgets, full recording budgets,
propagated worker context, cancellation, missing provider counts and write failure.

A synthetic debug-build probe ran 500 root calls with 16,398 serialized input
bytes each: off took 17.1 ms, features 298.1 ms, stages 299.1 ms, including periodic
flushes. Both recording levels persisted all 1,000 events with zero reported drops
or write errors. This is approximately 0.56 ms added per call in that probe,
not a production latency guarantee. It exercises root records, not an internal
stage-heavy workload. This overhead probe does not measure token savings.

A separate matched synthetic Codex consumption test used the same three command
decisions as raw results and as compact batch projections. Provider counters were
40,092 versus 35,512 input tokens, zero cached input in both, and 47 output tokens
in both. Both returned exactly the expected answer, including the exit-code-2
failure and its complete diagnostic, without tool calls. The observed reduction
was 4,580 uncached input tokens (11.42%). This one pair establishes a bounded
evidence-consumption result, not a production rate, subscription saving or fewer
frontier round trips. Raw streams and source decisions were retained and checked.

Security scanners reported no Gitleaks, Bandit or Semgrep source findings.
The unchanged dependency lockfile still has medium/informational advisories;
this work does not claim a clean dependency audit.

## Research basis

- [Codex hooks](https://learn.chatgpt.com/docs/hooks): native trust, diagnostic
  model hooks, nested Code Mode coverage and host-specific limitations. A blocked
  Stop can request more inference; it is not a token-saving termination signal.
- [Claude Code hooks](https://code.claude.com/docs/en/hooks): synchronous tool
  denials, timeout/failure behavior and version-dependent fail-closed support.
- [GenAI semantic conventions](https://github.com/open-telemetry/semantic-conventions-gen-ai):
  tool correlation, usage attribution and sensitive-content handling. This is a
  lightweight local JSON format, not an OpenTelemetry SDK/OTLP implementation.

Prioritize fewer model round trips: batch independent evidence gathering, project
compact results, preserve raw evidence, reuse verified results at unchanged
inputs, and use bounded native completion waits. Do not retry an operation with
unknown side effects merely to obtain cleaner output.
