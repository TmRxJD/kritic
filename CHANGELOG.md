# Changelog

## 0.5.0-test.15 - test release candidate

- Add opt-in focus review with exact human goals, evidence-bound notices, and
  separate acknowledgement records for the Codex native observer.
- Forward an explicitly enrolled, source-pinned correction as a scoped Codex
  advisory and retain its forwarding and acknowledgement evidence.
- Add bounded Rust reuse review through `kritic builder` and `builder_critic`.
  Governed pipelines can require a review bound to the current source.
- Add `kritic config-critic` and opt-in MCP configuration review for canonical
  ownership, declared overrides and source-bound typed consumption evidence.
- Add governed pipeline intake and execution with source-bound ACS context,
  mandatory typed project memory, pinned plans, once-only durable job recovery,
  typed criterion verification and local report capture.
- Require pinned, compatible WSNH and Researcher companions for operational
  CLI/MCP. Ungrep analysis requires applied Researcher evidence for the current
  corpus and provides bounded relationship queries and typed memory reconstruction.
- Fix Ungrep observation IDs for shared-start Rust spans and distinct evidence
  at one span. Fold identical records and refresh legacy extraction caches while
  preserving accepted baselines and historical snapshots.
- Share one critic request clock across preparation, admission and scoring.
  Retain phase timings, partial diagnostic verdicts and cancellation evidence.
- Add supervised jobs with durable progress, optional monotonic execution
  ceilings and bounded client waits. Recover terminal mutation publication
  without replaying a job or its effects.
- Add configurable feature telemetry with compact, redacted records and separate
  lifetime and retained-context accounting.

Runtime enforcement depends on compatible pinned companions, installed trusted
host hooks and explicit local policy. Evidence and telemetry cover their declared
scope. Native host and Tower project canaries, live CPU prompt inference and
release packaging require separate verification.

- Prevent Windows detached job workers from inheriting the submit client's
  capture handles. Verify capture EOF while the worker remains behind a barrier.
- Add an opt-in local Codex host adapter for native model-attempt accounting,
  requested-tool counts, prompt gating, Stop control and compaction observations.
  Preserve retry identity, missing-usage gaps and separate conversation/context
  counters. Model-request hooks remain diagnostic-only.
- Add additive content-addressed Codex deployment, exact recovery commands and
  isolated-Python/native-format regressions. Preserve native hook trust and
  default observe mode; no automatic replacement session or ownership takeover.

- Distinguish conversation lifetime response/tool/output budgets from current and
  mean input context. Compaction never resets conversation counters; missing
  provider usage remains unknown and reasoning is not charged twice.
- Add a source-pinned append-only task ledger and content acknowledgements to
  handoff review and worktree ownership acceptance, preserving corrections omitted
  from a successor's summary and rejecting rewritten history.
- Add an explicitly enrolled host-neutral lifecycle journal/gate with warnings,
  next-turn enforcement, recovery access, checkpoint invalidation and durable
  launch-intent reconciliation. Default observe mode; no automatic native hook
  installation, session launch, global policy change or ownership transfer.

- Preserve the caller's runtime environment in detached jobs; the worker must not
  override child Tokio concurrency settings. CLI regression verifies inherited values.

- Add opt-in durable command jobs with stable identities, explicit executable/cwd
  enrollment, hidden workers, bounded delta waits, cooperative cancellation and
  retained command receipts. Interrupted outcomes remain unknown and are never replayed.
- Add a typed local mailbox with idempotent messages, progress coalescing, bounded
  cursor reads and retained history. Native agent dispatch and urgent control remain explicit.
- Stop owned Unix process groups on command timeout/cancellation; retain the
  command capture limits. Enroll suspended Windows commands into owned Job Objects,
  and retain Unix group identity through draining so cancellation after root exit
  also stops pipe-holding descendants.
- Recover terminal jobs from a validated authoritative receipt if a worker stops
  before publishing its state mirror; mismatched outcome evidence is never accepted.

- Tune agent tool usage from observed repeated build polling: bounded completion
  waits, one observation channel per job, compact parallel waits and revision-aware
  evidence reuse, preserving required checks and interactive control.

- Add a deterministic token critic with project/session/window scoping, provider-
  specific cache accounting, deduplicated response usage, ranked tool-efficiency
  recommendations and explicit conditional savings scenarios. Retain normalized
  reports and descriptive comparisons; never infer exact billing or verified savings.
- Expose the critic through a compact deferred MCP schema and `kritic token-critic`
  CLI, with opt-in periodic review during ongoing sessions and explicit coverage gaps.
- Keep large-output evidence labels aligned with the collector's 20,000-character threshold.
- Include token critic setup instructions in the installed agent reference.

- Default hybrid Qwen planning to reasoning low / 2,048 tokens after exact-request
  replays improved on reasoning off / 512 tokens; individual effects were not isolated. Preserve planner inputs,
  HTTP requests and raw responses, and give terminal Kev checks the full selected
  packet. Non-thinking local models can explicitly set `reasoning=false`.

- Restrict Kev control choices to the proposed phase with stable option order;
  preserve source coordinates and tell the local planner to stop once the goal is
  evidenced. Return only its selected snippets while retaining the full evidence
  file, with regressions for phase legality, option order and packet selection.

- Clarify local control phases so missing initial evidence requests gathering
  instead of premature escalation; keep the conservative confidence gate. Support
  cold model startup within a 240-second default local-task budget. Lower the default
  critic-pass deadline to 240 seconds to leave headroom under common MCP limits;
  unfinished review coverage remains explicit.

- Add a deferred `cli_run.task` local evidence loop: Qwen proposes bounded reads
  and searches, Kev selects typed actions, and Rust retains hashed evidence without
  frontier callbacks between steps. Explicit corpus/budgets, persistent partial
  results and fail-closed escalation; no shell, writes or automatic cloud fallback.
- Keep the Hermes coordination capability probe reachable through the native
  executor funnel without bypassing inner permission checks.

- Add an opt-in native Hermes executor-only schema and pre-tool funnel, retaining
  runtime-origin identity and existing checks on nested calls. Expand router hook
  matching to all supported native events and log built-in tool identities.

- Add deferred-schema command batches to `cli_run`: explicit bounded concurrency,
  dependencies, whole-batch prevalidation, compact shared output budgets and no
  automatic retries. Preserve ordered statuses and durable request/result evidence.
- Stream command output into bounded permanent evidence before returning previews;
  report capture failures explicitly and cancel abandoned reader tasks. Single MCP
  calls default to 2,000 preview characters per stream. Clipping markers now fit
  inside the requested budget.
- Document real Tower Sim wrapper-only usage and batch-first orchestration limits;
  the earlier Git/CI benchmark does not imply automatic adoption or quota savings.

## 0.5.0-test.14 — test release (2026-11-19)

- Add explicit prompt cloud output-format selection for supporting OpenAI-compatible/OpenAI endpoints. A live compatible-API generation returned non-JSON; schema mode requests the canonical candidate contract while retaining strict decoding and original-prompt authority. Generic prompt-only compatibility remains the default.

- Gate Windows release packaging on a reproducible CPU-only live Qwen prompt-provider smoke. Verify the downloaded runtime checksum, enforce commit reserve and an owned process-tree memory limit, retain model/output evidence, and confirm no test descendants remain.
- Require nonempty source-to-brief mappings in both the generated prompt schema and validator. A live small-model reply exposed the previous schema/validation mismatch; rejected evidence-free assessments retain the original prompt.

- Add opt-in prompt intake with bounded deterministic checks and explicit local generative Qwen, existing cloud API, or official Codex CLI/login providers. Preserve exact originals, reject concrete literal/condition drift, and keep model briefs advisory with semantic equivalence unproven.
- Add nonblocking supplementary prompt hooks for compatible Codex/Claude Code hosts and an optional Hermes pre-LLM adapter. Keep errors fail-open, avoid self-review recursion, and leave tool permissions, worktree ownership and original user authority intact. Native augmentation does not claim input-token savings.
- Document supported subscription/API boundaries and the task-manager integration direction. Direct ChatGPT OAuth and a full independent execution harness are not advertised as implemented.

- Add opt-in session and handoff evidence critics: pinned original captures, explicit user corrections and solutions, current fixture bindings, complete dirty-work inventories, and operational session limits. Missing evidence or context-budget overflow stays blocked; no model approval is implied.
- Add explicit same-worktree ownership succession to the worktree critic. Prepare at an observed turn boundary, bind an actual fresh-session identity, then accept the pinned handoff and evidence inventory. Preserve task, scopes, HEAD, index and dirty bytes; fence previous writers and retain successor ownership across process exit/resume. Cancellation preserves the original assignment. Unattended session launching remains a separate controller integration.
- Separate runtime presence from durable work ownership. Session-end events no longer silently release editing claims. An undeclared peer cannot edit but no longer blocks a correctly declared owner. Database guards preserve durable reservations when an older coordinator attempts a conflicting declaration.
- Add an optional model-free agent message contract with strict task/result/blocker/question/update envelopes, explicit scope/evidence/check fields, bounded size and concise prose. Native Codex, Claude and Hermes adapters reject invalid messages without silently altering evidence; unsupported/opaque paths remain directive-only.

## 0.5.0-test.13 — test release (2026-11-19)

- Keep tool discovery and agent messaging available before scope declaration. Hook denials now include the actual caller identity and an exact restricted native-command bootstrap when the MCP tool is not loaded; the bootstrap cannot append arbitrary shell commands or declare another actor.

- Ship Kev Tools 0.3.0 as a workspace crate and Windows/Apple Silicon companion binary, with the matching Python coordinator beside it. No GPU is required for deterministic provenance selection or worktree coordination.
- Add opt-in schema-enforced version/provenance selection with content hashes, explicit authority, current/historical modes and optional bounded Kev advice. Ambiguous, mutated or stale authority evidence blocks selection.

- Add opt-in cross-harness worktree intent and scope coordination under `integrations/coordination`. Enrolled Codex, Claude Code and Hermes agents declare separate editing worktrees, task/change explanations and nonoverlapping file/folder scopes. Shared transactional reservations preserve intent history.
- Add a read-only merge-review engine for the Kev Tools bridge. It compares explicit main/base/head evidence, separates already integrated, unrelated and diverged changes, and produces individually reviewed hunk plans while preserving unfinished work. The integration documents structured-write coverage, opaque-command limits and Codex subagent identity constraints.

## 0.5.0-test.12 — test release (2026-11-17)

- Add opt-in workflow discovery and execution for any MCP client. Discover exact input schemas on demand, or run the read-only Git/CI workflow directly for a compact checkout and pull request summary with a bounded failed-check excerpt when available.
- Add a reproducible synthetic benchmark for direct calls, host tool deferral, and batched results. It verifies the same evidence across all three paths and reports cached and uncached input separately.
- Simplify the CLI runner's Git write-scope check to satisfy Clippy while preserving the same write restrictions.
- Document setup for the workflow tools and CLI runner in the installed skill. Pass Windows skill-junction paths as data, validate the Claude executable override, and surface router input and logging failures.

- `cli_run`: CLI builder tool. Runs `program`+`args`, or a `script` {language, code}, with `stdin`/`cwd`/`env` and no shell, so heredoc/sed/`-c` quoting can't mangle commands; shell-string forms are rejected; `dry_run` previews the resolved command.
- `integrations/tool-router`: tool router for Claude Code and Codex (skills, MCP, plugins, subsets, presets, per-session plan enforcement, new-skill registration, shell-through-kritic enforcement) with a kritic plugin that audits usage against the plan.

## 0.5.0-test.11 — test release (2026-11-10)

### Added

- Adaptive native Kev memory profiles: `auto` by default, with explicit `low-commit`
  and resident `high-commit` overrides. Usage averages, measured commit/VRAM headroom,
  hysteresis and idle unload guide profile selection.
- Cooperative memory reservations before local vision and UI testing. Kev unloads
  before acknowledging a lease and rejects inference while any reservation is active.
  Cleanup, cancellation, expiry and workload deadlines bound the reservation lifecycle.
- Reproducible native-server source patch and memory-profile/protocol documentation.

### Changed

- Distribute the optional native Kev adaptation as source patches only. Upstream
  declares MIT, but its referenced top-level license file is absent at the pinned
  revision; no native server binary is bundled in this test release.
- Extract cloud vision transport and UI review lifecycle handling into dedicated modules.
  Preserve a single no-growth ceiling for the legacy MCP registry at its pre-task
  size, reduced from 2314 to 2281 lines; freeze the reduced ceiling and keep the
  remaining organization debt visible.
- Declare the repository's default focused commit budgets and organization checks
  explicitly; require exact staged scope plans without installing Git hooks.
- Stream large Hermes JSON logs instead of parsing the complete source; preserve
  existing extraction decisions while bounding intermediate allocations.
- Require a changelog entry for every update, with unreleased work kept separate
  from published versions.

### Fixed

- Compile only the Kritic package with one codegen unit in dev, test and release
  profiles after Windows rustc exited with 0xc0000374 (STATUS_HEAP_CORRUPTION)
  during debug compilation and 0xc0000005 (STATUS_ACCESS_VIOLATION) during release
  compilation. The same-source single-CGU library diagnostic passed; the underlying
  compiler fault remains unconfirmed. Preserve release optimization level 3 and ThinLTO.
- Keep unsupported devices/graphs, including F16/Q4-only models, out of automatic
  Q8 streaming. Isolate lifecycle tests from live local model services.
- Update rmcp to 3.9.0 to address RUSTSEC-2026-0457, RUSTSEC-2026-0461 and
  RUSTSEC-2026-0462; no dependency findings are suppressed.
- Move portable CI off the retired macOS 14 runner.

## 0.5.0-test.10 — test release

- Judge weighted visual coverage against each criterion's stated scope.
  Coarse or positional comparisons use the visible evidence in each frame.
  Partial evidence still withholds the weighted score.

## 0.5.0-test.9 — test release

- Add an optional Codex CLI follow-up for visual critiques. Kritic opens a fresh
  judgment session using the CLI login and retains its report beside the primary
  result with the same original image hashes.

## 0.5.0-test.8 — test release

- Add weighted visual rubrics with project criteria, ordered references and
  evidence requirements for concept and photorealistic comparison.
- Add a shared independent review policy. Hosts can use separate sessions, or
  configured cloud providers can review visual inputs and bounded critique packets.
- Validate independent host visual responses against the original image hashes
  and rubric before computing a weighted score.

## 0.5.0-test.7 — test release

- Compare baseline and candidate captures on a shared timeline with frame times, FPS, worker activity and resource samples.
- Add optional scene-aware visual review. Reports separate observations from unverified coverage and preserve HTTP error details when a vision provider rejects a request.
- Reject empty browser reports and distinguish unverified interaction effects from confirmed failures.
- Preserve finite command exit status and limit resource cleanup to processes authenticated as owned by the run.
- Add explicit GPU placement for locally managed model services and support Hermes host YAML parsing.

- **Policy runner** (`policy_schema`, `policy_run`, `trajectory_diagnose`): a game-agnostic frame loop over a documented framed-buffer protocol (loopback TCP or stdio), schema-driven state/action decoding, pluggable policies (defer, scripted, external process, Kev at low frequency), `lockstep` and `hold` modes with per-tick latency against the native budget, JSONL telemetry, and trajectory diagnostics: behavior families, stuck states, oscillation, unrecoverable metrics, and a veto of 0%-success families with their coordinate signatures. See [docs/policy-runner.md](docs/policy-runner.md).
- **Docs**: [other testing uses for Kev](docs/kev-testing-uses.md).

## 0.5.0-test.6 — test release

- Add the standalone Rust `kev` / `kev-filter` CLI: finite noninteractive command
  supervision, byte-exact raw stream archives, bounded extractive output and retrieval.
  Default filtering requires no model/GPU/MCP. Optional local Kev ranks ordinary stdout;
  it cannot run commands, generate summaries or alter the child's success/failure.
- Bound execution, capture and inference; expose clipping, fallback and incomplete
  evidence. Contain owned child processes with Windows Job Objects / Unix groups.
  HTTP ranking is restricted to numeric loopback endpoints without proxies/redirects.
- Include the filter in the Windows package and provide an Apple Silicon CLI-only
  archive, matching tracked source, versions and per-binary hashes. Run portable CLI
  checks on Linux and macOS as well as the Windows workspace checks.
- Include native Kev / MLX transport and explicit 0.8B Mac testing / larger production
  profiles, with pinned setup and measured M1 evidence. Configuration selection is
  separate from weight loading; smaller-model smoke tests do not establish 4B parity.
- Document installation, optional ranking, log privacy, resource/process boundaries,
  failure codes and coverage limits without increasing MCP tool-schema overhead.
- Update Tokio to address RUSTSEC-2026-0386. Disclose the unresolved transitive
  block-buffer advisory in the browser dependency stack; no forced semver substitution
  or scanner suppression is used. Standalone CLI filtering does not use that stack.

## 0.5.0-test.5 — test release (2026-10-22)

- Optional model-free test-staleness and invariant review share one canonical ownership/test
  manifest, bounded inventory, reviewed hashes and explicit JSON fixture projection. Work-contract
  checks use the same graph. No automatic test blessing or semantic/execution attestation.

- Refresh certificate-verification dependencies and the optional desktop harness's Pillow
  dependency for newly published security advisories; the CPU benchmark also explicitly pins
  a patched certifi release for reused environments. No model download is required.

- Project-aware, read-only setup guidance for every tool through optional `status(base_dir)`
  and `doctor --base-dir`; scoped contract loading errors now include recovery steps. The
  packaged skill includes an offline setup reference rather than passing raw missing-file errors
  to users. Presence checks never establish readiness, execution or acceptance.

- Optional deterministic debugging-framing review and a local independent-review packet, with
  explicit artifact/context binding and linked causal evidence. Disabled by default; no root-cause
  attestation, automatic commands, network/indexing or model inference. The framing-only stalled-debugging
  exception leaves ordinary critics at end of task. Included in this release with matching setup documentation.

- Compact MCP discovery: short shared instructions and tool summaries; redundant schema
  titles/examples/empty defaults are omitted. All tools, input constraints, field descriptions,
  meaningful defaults and execution opt-ins remain available. No tools are disabled to save tokens.

- Correct Windows inventory path normalization, Cargo audit CVSS scoring and nested OSV
  manifest provenance. Hermes compression now bounds the whole request and enforces its
  absolute output cap.
- Present the governance workflow, hardware/capability boundaries and incremental setup in
  the README. Release packaging includes only tracked harness files, rejects stale staging,
  and records binary/source provenance with version/tag consistency checks.

## 0.5.0-test.4 — test release

- Optional, disabled-by-default technical-debt review: offline dependency inventory, pnpm v9
  workspace resolutions, explicit maintenance/migration notes and bounded comment-marker leads.
  Online public-registry evidence is separately authorized; urgency/effort remain advisory,
  with no automatic upgrades or compatibility guarantee.
- Corrected the MCP review-history output schema to declare object-shaped results; regression
  coverage guards client schema validation. The packaged MCP server uses the corrected schema.

- Optional, disabled-by-default review history: explicit reports and input/context hashes,
  bounded historical comparison and sanitized low-trust jcode-format export. No cached approval,
  automatic indexing, live jcode modification or demonstrated memory-savings claim.

- Model-free repository policy review and explicit staged-index hooks, with broad/focused/atomic
  commit budgets, tree-bound scope plans and declared naming/layer/import rules.
- Ordinary code-quality review includes physical/nonblank file sizes, oversized-file baselines
  and explanatory-comment review signals. Static compliance is not semantic architecture approval.
- Stricter provisional visual-quality rubric and an optional CPU semantic-map benchmark;
  no embedding candidate met the declared retrieval gate.
- Explicit external ownership of Kev/vision services prevents Kritic from starting, stopping
  or unloading services managed by the user or an external router. GPU routing stays with that owner.

## 0.5.0-test.3 — published test release

[Published release and packaged binaries](https://github.com/TmRxJD/kritic/releases/tag/v0.5.0-test.3).
Deterministic checks are the default; local/cloud reviewers remain optional. The release includes
the test-release skill, work contracts, capability configuration and client setup documentation.
New repository enforcement and expanded organization review are included in test.4 above.

## 0.5.0-test.1 — historical preparation (not published)

- Test-release skill: independently verify critic claims, evaluate workflow viability, reproduce
  and fix Kritic defects with regressions and upstream PRs.
- Deterministic-by-default setup/config; local models and cloud reviewers explicitly optional.
- OpenAI/OpenAI-compatible, Anthropic, Gemini and JEV transports; optional cloud vision,
  strict bounded responses, redacted errors, provider-origin-bound saved credentials.
- Work contracts: declared acceptance checks, coverage gaps, current input hashes, stale evidence,
  final revalidation, separately reported static enforcement wiring and prose sources.
- Capability/tool toggles, no GPU side effects for cloud/off, scoped calibration provenance,
  rejection of empty/skipped/vacuous approvals, synchronized docs and offline CI.

## 0.4.0 — 2026-09-29: kritic

First public release, under the name **kritic** ("k" for Kev). Earlier versions (0.1–0.3) were a
private, single-machine tool with the working name *jev_governance*.

- **Renamed** throughout: crate and binary `kritic`, MCP server `kritic`, environment variables
  `KRITIC_*`, repo folder `.kritic/` (plugins and `ux.toml`), skill `kritic`.
- **Config file**: `kritic.toml` (`$KRITIC_CONFIG`, else `$KRITIC_HOME/kritic.toml`) with every
  setting; environment variables still override it. `status` reports the file read and any errors.
- **No machine-specific defaults**: everything defaults under `~/.kritic` or to PATH lookups. laya is
  found in `~/.kritic/laya/` or one folder below; its log moved to the log directory.
- **`[tools] disabled`**: hide tools from the client. `map_eval` (Beat Saber) is off by default.
- **Install scripts**: `scripts/install.sh` (binary + harness + config) and
  `scripts/fetch-models.sh` (laya for CUDA/Vulkan/Metal, Kev-4B GGUF, Windows CUDA runtime DLLs).
- **Unity `ux_critic`**: `app.shot_dir` replaces an app-specific environment variable.
- **Calibration scripts** take `--corpus`, `--history` and `--maps` instead of fixed paths.
- **Benchmark** (`bench/`): 14 defect/clean case pairs reviewed without and with kritic.
- **Docs and examples**: `docs/`, `examples/` (config, Claude Code skill/agent/rule, a repo plugin,
  `ux.toml` for web and Unity).
