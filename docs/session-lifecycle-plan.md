# Conversation lifecycle and durable task state

Research/design: 2026-11-30. Targeted primary-source engineering review, not a
systematic review or a benchmark demonstrating a universal degradation threshold.

## Problem and separate measurements

The supplied partial sample reports 4,491 main-agent responses, average response
input of 243,000 tokens, 1,781 singleton wrappers, 182 repeated-call candidates and
4.2 million output tokens including reasoning. These are observations from a
partial sample, not account-wide billing or proven avoidable work. Child coverage
is incomplete. Do not add reasoning to output a second time.

Conversation length is the lifetime sequence of model responses, tool operations
and accumulated output for one session. Compaction does not reset it. Context
length is the input supplied to one response. A compacted but thousand-response
conversation and a fresh session with a large initial input are different cases.
Task history spans successive sessions; it must survive without inheriting the
old session's lifetime response budget or recursively copying every old packet.

## Research and decisions

| Primary evidence | Implication and limit |
| --- | --- |
| [Anthropic long-running harnesses](https://www.anthropic.com/research/effective-harnesses-for-long-running-agents) | Persistent progress artifacts, explicit feature obligations and tested incremental work address lost state and premature completion. Their application experiment does not calibrate our response limit. |
| [OpenAI memory and compaction example](https://developers.openai.com/cookbook/examples/agents_sdk/building_reliable_agents_memory_compaction) | Compact at meaningful phase boundaries; retain cited facts in artifacts and unresolved concerns. Compaction and durable memory solve different problems. This API pattern does not establish desktop automatic-launch support. |
| [Lost in the Middle](https://arxiv.org/abs/2307.03172) | Retrieval depends on relevant information's location in long inputs. This motivates explicit protected evidence; it does not prove every long conversation is impaired. |
| [Existing broader evidence review](session-continuity-research.md) | Current multi-turn evidence is task/model-dependent; operational budgets must be configurable and tested against real work. |

## Implementation

1. Extend the Rust session critic with independent conversation response, tool and
   output budgets, plus separately labelled mean-context budgets. Provider usage
   is distinct from source byte/user-turn counts. Missing usage stays unknown.
   Native Codex usage deduplicates response IDs; cumulative event counters are
   never added. No extra model call is required.
2. Pin an independent task ledger from the session case. Each immutable revision
   cites its predecessor, retains all previous entries unchanged and appends
   original source-case/event/quote evidence. Requirement and correction sources
   must be user events. Preserve rejected approaches as failure/decision entries,
   tests with original artifacts, current fixture bindings and unresolved work.
   Verified content hashes, rather than fact IDs alone, are required in handoff
   and ownership acceptance. No model can silently discard a protected item.
3. A standard-library Python integration owns durable event processing in SQLite:
   atomic updates, event/response deduplication, conflicting replay rejection,
   warning/hard budgets, unknown telemetry and independent compaction events.
   Python follows the existing Python host-integration stack; Rust owns critic
   evidence validation. There are no local-model or cloud dependencies.
4. Observe mode only reports. Explicit enforce mode blocks the *next turn* after
   a budget is due; the current turn may finish. Status, checkpoint, receipt and
   recovery remain accessible. Completed tasks do not generate more work.
   A covered pinned handoff and observed boundary precede launch intent. Intent
   is persisted before an external controller launches. Unknown outcomes require
   reconciliation, never blind retry. New user/model activity invalidates a
   prepared checkpoint. Source remains gated after successor acknowledgement.
5. Actual same-worktree ownership uses the existing transactional prepare/bind/
   accept protocol. It rechecks workspace, user-event epoch and evidence. Add
   protected ledger content acknowledgements to its final acceptance. The lifecycle
   journal never claims to transfer ownership or authenticate a host identity.

## Host contract and deployment boundary

The integration consumes normalized host events, not arbitrary native hook JSON.
The host must submit every response, user input and observed turn completion, and
honor the decision before starting the next turn. A pre-tool hook alone cannot
enforce model round trips; an MCP call alone cannot force a new desktop session.
The follow-up [Codex native adapter](../integrations/session-lifecycle/CODEX.md)
implements explicit local installation and event mapping. Model-request hooks are
diagnostic-only; prompt/Stop boundaries supply the supported controls. Claude/Hermes
still require normalized adapters. No automatic fresh-session launcher is included.
A host controller must explicitly enroll and implement unsupported lifecycle operations;
unsupported lifecycle control is a setup gap, never a claim of seamless rollover.

No global no-handoff rule is changed. The sample policy defaults to observe.
Enforce requires an explicit user enrollment reference. Automatic launch additionally
requires a configured controller ID, actual launch receipt and successor evidence
acknowledgement. Receipt content is caller-attested, not authenticated by Kritic.
Do not use an unavailable desktop launch path as an overnight blocker: detect that
capability during enrollment and retain a checkpoint before starting long work.

## Verification and acceptance

- One user turn with many model responses trips conversation limits despite small
  current context. Compaction never resets response or accumulated-output counters.
- Duplicate provider/event IDs never charge twice; conflicting payloads fail.
- Missing output usage remains unknown, with an explicit enforce-mode decision.
- Omitted correction from a successor summary survives via the independent ledger.
  Dropped/rewritten ledger history or stale acknowledgements fail validation.
- Changed fixture authority and dirty work remain guarded by existing regressions.
- Disabled/observe policy, completed task and mid-turn crossings never launch.
- Persisted unknown launch is reconciled after process restart; no replay or
  writer transfer occurs from a pending card, ID list or model score.
- New activity invalidates a checkpoint; exact ledger acknowledgements are checked
  in the real ownership transfer transaction.

Budgets 128 responses, 512 tool calls and 100,000 output tokens in the example are
starting operational choices, not scientifically validated quality cliffs. Tune
them using successful/failed task outcomes and telemetry coverage. Singleton and
repeat candidates remain advisory efficiency signals, never automatic evidence
that a necessary operation should be skipped. No subscription savings are claimed.
