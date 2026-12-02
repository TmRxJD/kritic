# Token critic

`token_critic` reviews session usage and tool-call patterns without another model,
GPU or paid API call. It returns observed token counts, up to three prioritized
recommendations, evidence references and clearly labeled savings scenarios. It
does not edit code/configuration, control agents or approve their work.

## Run once

```sh
kritic token-critic --base-dir /absolute/project --window-minutes 50 --json
kritic token-critic --base-dir /absolute/project --session SESSION_ID --json
kritic token-critic --schema
```

For MCP, discover the deferred contract once:

```json
{"request":{"schema":true}}
```

Then call with the project and window:

```json
{"request":{"base_dir":"/absolute/project","window_minutes":50}}
```

Optional explicit `transcripts` and `session_ids` bound the log corpus. Discovery
uses project/session metadata and registered Git worktrees; directory names alone
do not establish project ownership. Inspect coverage, read limits and parse errors.
Do not treat a partial report or unavailable source as zero spending.
Automatic discovery honors `CODEX_HOME` and `CLAUDE_CONFIG_DIR`. It uses file
last-write time only as an explicit append-log discovery optimization; actual row
timestamps determine accounting. Bounded metadata probes prioritize verified
project logs while retaining mixed/unknown active sources and older parent
metadata. Probe bytes, skipped inactive bodies and remaining gaps are reported.
Use explicit transcript paths when investigating imported or rewritten history.

## What it measures

Supported Codex and Claude JSONL logs supply provider-reported response usage,
input/cache/output categories, context volume, model/session attribution where
present, model-visible tool calls, output characters and schema characters. Claude
sidechain activity is included when attributable. Logical response/message IDs
deduplicate copied or streamed records; equal token numbers do not identify a call.
Overlapping turn/thread cumulative counters are not added to response totals.

Processed input includes cache reads and writes. Non-cache-read input is processed
input minus cache reads; cache writes are a subset, not an additional chargeable
token total. Reasoning tokens are a subset of output and are never added again.
Provider categories follow [OpenAI's cache accounting](https://developers.openai.com/api/docs/guides/prompt-caching)
and [Anthropic's cache accounting](https://platform.claude.com/docs/en/build-with-claude/prompt-caching).
Token counts do not reveal exact subscription allowance or dollar charges.

Tool source patterns identify candidates for batching, repeated lookup review,
less polling, smaller returned output and narrower context/reviewer scope. These
are heuristics: regex references cannot prove which dynamically selected inner
tools executed, repetition can be necessary after source changes, and characters
are not tokens. Inspect evidence before acting on a recommendation.

Hermes and uncorrelated local-model counters are coverage gaps unless the report
can establish their scope and accounting. Stale legacy logs cannot prove current
project usage. No collector is allowed to silently subtract incompatible counters
or assign account-wide meters to one project.

## Savings and comparisons

Each finding can show the observed mean usage of **one hypothetically eliminated
model response**. The assumptions are explicit: that response must be unnecessary,
and its usage must resemble the measured bucket. This is an illustrative unit of
potential, not a claim that every repeated call is avoidable. Scenarios overlap
and must not be summed.

Saved report comparisons describe changed observations. Rolling windows may
overlap, and workload/model/coverage changes can explain a decrease. Verified
savings require a matched before/after task with equivalent results; the critic
does not invent that experiment or label ordinary decreases as verified savings.

## Periodic use

Periodic critique is opt-in. An explicit user request can enroll a host scheduler
to run this read-only critic during ongoing work, for example every 50 minutes.
This does not change the end-of-task timing of other critics or authorize session
restarts, handoffs, agent interruption, settings changes or editing active worktrees.
Merely registering the tool starts no background monitor.
When coordination hooks are enrolled, the reviewing agent must declare its actual
identity and read-only scope; it must not take editing ownership from active agents.

The host should run one collector call, inspect the compact report and report only
meaningful changes or recommendations. It must not spend more tokens recreating
the investigation, loading full transcripts or launching broad reviewers.

Complete normalized reports and a latest-report pointer are kept under the
configured `runs_dir/token-critic/`. The returned summary includes the exact report
paths and at most three session/model buckets. Original transcripts are read-only;
reports contain metrics and evidence locations, not full prompts or tool arguments.
Reports are not automatically deleted. Treat identities and paths as private data.
