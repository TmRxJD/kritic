# Agent setup and recovery

`prompt_critic`: opt in with `capabilities.prompts=true`; `prompt.backend=off`
is deterministic. Choose local installed Qwen, explicit cloud API credentials, or
the official Codex CLI/login in `[prompt]`. Use `kritic prompt --schema` and
`kritic prompt --provider-status`. Native prompt hooks add advisory context and
retain the original; errors must not block the task. See `docs/prompt-pipeline.md`.

`session_critic` and `handoff_critic`: opt in with `capabilities.sessions=true` in
a matching build, then use `kritic session --schema`. Pin actual capture, workspace,
user corrections and canonical fixture bindings under permanent
`.kritic/session-state/`. Unknown capture coverage/controller capability cannot
authorize automatic continuation. See `docs/session-continuity.md` in the source.

Use this when a critic is absent, unconfigured, or cannot collect evidence. Diagnose and repair
ordinary setup within the authorized task; do not merely relay an OS error to the user. Ask only
when the target, real requirements, credentials, paid/network disclosure or resource permission
cannot be determined safely. Do not ask the user to invent a contract when the repository already
defines the relevant acceptance commands and rules.

## Verify the required test.15 companions

1. Follow the matching package's [quickstart](../../../../../README.md#quickstart-install-the-minimum-then-choose-extras).
   Keep both genuine skill folders in permanent locations. Use the release's
   `integrations/wsnh/SKILL.md` and the Researcher archive pinned in the quickstart.
   Verify the Researcher `SKILL.md` SHA-256 there before recording its file pin.
2. With compatible Python, run `python -I -B integrations/wsnh/install.py --root /absolute/install-root --python /absolute/python`.
   The JSON receipt's `root` identifies the installed `companion.py`, `validator.py`
   and `plan.schema.json`. This installer installs the standalone bundle.
3. Bind the Python executable, both actual `SKILL.md` files and the three installed
   runtime files in `$KRITIC_HOME/companions.json` as described in
   `docs/configuration.md#required-standalone-companions`. Use reviewed absolute
   paths and SHA-256 file pins. A changed hash needs source and compatibility
   review. Keep CI fixture authority outside end-user installations.
4. Run `kritic doctor --base-dir <repo> --json` with the same home and executable
   as MCP. Check companion verification first. A refused MCP startup needs local
   repair before `status` is available through that connection. Already connected
   sessions can still return diagnostic status.

Core verification, project plugin discovery and host hook enrollment each have
their own setup. The Python probe verifies the WSNH protocol without a model.

## Start with scope and effective configuration

1. Resolve the actual repository root from the current task/tool request. Do not use the skill's
   directory, the Kritic source checkout or a scratch chat directory as the reviewed project.
2. On initial setup or a setup failure, call `status(start=false, base_dir=repo)` when supported.
   `project_setup.tools` gives each
   tool's capability, default project path, presence state and recovery action. Missing
   `config_errors` means an empty list in current binaries; it is separate from `spec_errors`.
   If an older binary omits `project_setup`, use this reference and its supported `status` and
   `doctor --json` rather than repeatedly sending unsupported arguments.
3. With shell access, use that same configured executable for
   `kritic doctor --base-dir <repo> --json`. On older releases, use `doctor --json` plus the
   project checks below. Read `checks[].fix`. These are diagnostics, not execution approval.
4. Select critics relevant to the project and requested work. A disabled optional critic is
   not an installation error; a Rust game does not need Unity, and model-free work does not
   need local weights, vision or a new API subscription. `present_unvalidated` means only that
   a prerequisite path exists; the actual critic must parse it and collect real evidence.

Read the matching `examples/kritic.toml`/documentation before editing global configuration.
Use supported keys only; preserve unrelated settings, credential references, GPU UUIDs and
externally managed services. Back up existing configuration. Unknown keys are errors, not a
reason to disable strict validation. Reconnect the MCP connection after binary/global-config
changes; active processes cache that configuration. Project manifests are reread per call.

For a genuinely new CPU-only installation, `kritic setup --backend off --no-vision --no-register`
provisions deterministic dependencies without a model; use `--no-scanners` or `--no-harness`
when those groups are irrelevant. Setup may download packages. **Do not run this command over
an existing model-enabled configuration blindly.** Inspect `setup --help`, the current settings
and doctor fixes first; preserve the user's chosen backends and external ownership.

## Repair a missing project contract

`contract_critic` needs a project contract, not a global switch or a model. Its `base_dir` and
`contract_path` identify the exact attempted scope. When `setup.code=contract_setup_required`:

- Check the supplied root and look for an existing in-repository contract at another path;
  use `contract_path` if that is authoritative. Never borrow another project's contract.
- Read this repository's AGENTS.md, ownership/schema rules, build/test manifests, hooks/CI and
  the user's current acceptance criteria. Create `.kritic/contract.toml` if absent, preserving
  existing requirements if repairing one. The format example is not a ready-made project policy.
- Use `version=1`, a meaningful `title`, attributed `sources`, and required requirements with
  unique IDs, precise descriptions, real `checks` and actual `enforcement` where required.
  Use the project's canonical aggregate validation command where available. Never replace it
  with `echo`, file existence, broad regexes, zero tests or an all-optional manifest.
- Commands use `kind="command"` and `command="<actual project command>"`. Hook/CI bindings
  use `path` and a precise `pattern`; `require_enforcement=true` requires that wiring. Static
  wiring is not proof a hook executed, CI passed, or branch protection exists.
- Preserve semantic/manual obligations as explicitly unverified when no meaningful executable
  evidence exists. Do not delete them or invent an attestation just to produce approval.
- Rerun with `run_commands=false`, inspect parsing, sources and coverage, then execute reviewed
  commands only within authorization and resource limits. A skipped command is unverified.
  Inspect test discovery and effects; an exit code alone cannot establish the full task.

For example, if a repository already defines `cargo xtask verify`, references `OWNERS.toml`,
and wires `.githooks/pre-commit` to that command, bind those real requirements. Do not invent
`cargo test` as a substitute for the repository's broader gate. Do not overwrite game/app code
to repair missing reviewer configuration.

## Every critic's setup boundary

Paths below are defaults relative to the selected repository. Read matching source/package
documentation when a tool supports an explicit path override. Install only relevant dependencies.

| Tool | Setup / corrective action |
|---|---|
| `status` | Inspect configuration, effective tools, backend health and optional project setup. Keep `start=false` for diagnosis. External services remain externally owned. |
| `artifact_validate` | Supply real changed paths and reviewed project commands. Use `use_model=false` for deterministic validation. No project manifest or separate reviewer needed. |
| `contract_critic` | Author/repair `.kritic/contract.toml` as above; `capabilities.contracts=true`. Missing file means setup required, not a broken engine. |
| `staleness_critic` | `capabilities.staleness=true`; derive `.kritic/test-contracts.toml` from real canonical owners, explicit test corpus and reviewed input/test hashes. `kritic staleness --schema` is authoritative. `sync` is dry-run; `sync --write` projects only declared JSON fixtures. Never auto-bless review hashes or rewrite assertions to match broken code. See `docs/staleness.md`. |
| `invariant_critic` | `capabilities.invariants=true`; use the same test-contract manifest to declare key boundaries, rationale/failure behavior, release guards and mapped negative-test bindings. Textual presence is not proof that a guard executes or an invariant is sensible. Run real negative cases and independently review them. See `docs/staleness.md`. |
| `repository_critic` | Git plus relevant `.kritic/repository.toml` rules; `capabilities.repository=true`. Choose focused/broad/atomic deliberately. Hook installation is separate; preserve existing hooks and staged work. |
| `builder_critic` | With `capabilities.repository=true`, use `kritic builder schema`. Run `kritic builder review --request /absolute/request.json` with a tracked Rust corpus and a proposed API contract or staged change. Review its source evidence. |
| `focus_critic` | With `capabilities.focus=true`, use `kritic focus schema`. Run `kritic focus check --request focus-request.json` with the original goal, applicable feedback and bounded observations. Local model analysis is optional. |
| `config_critic` | With `capabilities.config=true`, use `kritic config-critic schema`. Run `kritic config-critic review --request /absolute/request.json` with the typed resolver and bounded corpus. Compare independently pinned producer evidence. |
| `architecture_critic`, `compartment_activate`, `architecture_trace` | With `capabilities.architecture=true`, declare an exact corpus in `.kritic/ungrep.toml` and a full current applied Researcher/WSNH plan (default `.kritic/research.json`). Run `kritic ungrep --base-dir /absolute/project` before activating compartments or tracing exact symbols. |
| `continuity_critic` | With `capabilities.architecture=true`, supply a repository-relative path and a unique anchor or one-based line. Pin the source hash when continuing a prior edit. CLI `kritic ungrep --base-dir /absolute/project continuity --path README.md --line 12`. |
| `kritic pipeline` | CLI only. Run `kritic pipeline schema` and `kritic pipeline validate --request /absolute/request.json`. Submission needs verified companions, the operator's `$KRITIC_HOME/pipeline-policy.json` and current applied Ungrep context. Execution also needs a pinned plan, typed project memory, an allowlist and real applicable gates. See `docs/pipeline.md` and `docs/pipeline-execution.md`. |
| `feature_metrics` | Inspect `telemetry.level`, `dropped`, and `write_errors` before interpreting retained content-free telemetry. Measured bytes do not establish token savings. |
| `cli_run` | Supply `program`, `args`, and a workspace `cwd` for a structured shell-free invocation. Check the resolved invocation with `dry_run=true` if needed. Git writes still require a declared repository scope. |
| `workflow_discover`, `workflow_run` | Set `capabilities.git_ci=true` and reconnect the MCP client. Install Git for checkout evidence. Install and authenticate `gh` for live GitHub PR and check evidence. Discover `git_ci_snapshot` for its exact input schema, then pass the target `cwd` in `arguments`. |
| `framing_critic` | `capabilities.framing=true`; author `.kritic/debug-case.json` using `kritic framing --schema`, actual observations and matching hashes/context. The example case is synthetic, not project evidence. |
| `review_history` | `capabilities.history=true`; explicitly select a full saved report, current input hashes, declared context and private storage. No model/indexing. Historical records never approve current work. |
| `technical_debt_critic` | `capabilities.debt=true`; real dependency manifests/locks. `.kritic/debt.toml` is optional for extra declarations/evidence. Default offline; registry requests need authorized `online=true`. |
| `critic_score`, `decide` | Optional authorized `kev.backend`/provider. Check configuration and health first. Local Kev needs a compatible running service; a separate cloud API needs existing credentials and disclosure authorization. A coding-client subscription does not imply an API key. |
| `cloud_critique` | Set `review.follow_up_target="cloud"` and configure an authorized provider and model. Supply a bounded evidence packet. Use a separate host review session if the provider is unavailable. |
| `visual_critic` | Optional `vision.backend` with an authorized image-capable provider, plus current image or reachable app/browser. Without usable configured vision, follow the independent review policy. A separate vision-capable host session can submit project-rubric evidence with original image hashes. Never fabricate visual approval. |
| `ui_test` | `capabilities.web=true`; Chromium browser and reachable local app with real routes/flows/persistence assertions. Configure `ui.browser` if discovery fails. Remote/destructive operations require explicit opt-ins. |
| `ux_critic` | `capabilities.ux=true`; `.kritic/ux.toml` from the matching web/Unity example, customized to real routes/selectors/tasks. A running supported app is required. Set `novice="off"` without a model. |
| `security_critic` | `capabilities.security=true`; install/configure gitleaks, osv-scanner, Semgrep and Bandit, plus cargo-audit for Rust. Inspect `scan.tools_bin`/`scan.cargo_tools_bin`; use `triage=false` without Kev. Missing scanners are gaps. |
| `code_quality_critic` | `capabilities.quality=true`; the project's lint/typecheck toolchain and real source paths, optional repository rules. Kritic does not supply the project toolchain. Use `use_kev=false` without a reviewer. |
| `desktop_test` | `capabilities.desktop=true`; Windows interactive desktop, Python 3.11+/uv and packaged harness. Set `desktop.uv`/`desktop.harness_py` as needed and supply the real executable/flows. Custom drawing can limit automation. |
| `unity_tests` | Only for Unity: desktop capability, matching installed Editor and real Test Framework tests. Resolve `ProjectSettings/ProjectVersion.txt`; set `unity.editor` if needed. Never install Unity for a non-Unity project. |
| `resource_critic` | `capabilities.resources=true`; authorized command or explicit PID attachment, workload, duration and measured budgets. No model needed for budget checks. Preserve shared processes and resources. |
| `hygiene_critic` | Resources capability, exact project roots and owned run identity. Start with `clean=false`; do not kill shared/unrelated processes to clear results. |
| `plugin_list`, `plugin_run` | `capabilities.plugins=true`; optional `.kritic/plugins/*.toml`, declared evaluator dependencies and actual selected plugin ID. Empty plugin lists are valid. Inspect execution before running. |
| `policy_schema` | Supply the actual game schema file or inline schema. Validate the state layout, action ranges and protocol version before running a client. |
| `policy_run` | Validate the schema first. Supply a trusted local executable or loopback client and bounded episodes/ticks. Defer and scripted policies work without a model. See `docs/policy-runner.md`. |
| `trajectory_diagnose` | Supply the matching schema and recorded trajectories or inline state arrays. Verify reported patterns against representative runs and the game's success criteria. |
| `spec_lint` | Matching bundled specs. Fix genuine schema/spec defects with regressions; do not relax gates or invent calibration. |
| `token_metrics` | A supported session/transcript if available. Missing accounting is unavailable, not zero or precise billing. Keep private transcripts private. |
| `job_run` | Explicit execution.json program/cwd enrollment; discover request={action:"schema"}. Submit only authorized child commands, retain stable IDs and use bounded waits; unknown outcomes must never trigger replay. See docs/contained-execution.md. |
| `agent_mailbox` | Explicit local pull mailbox; discover request={action:"schema"}. Valid agent-message JSON string, stable message ID, separate room/recipient cursor. Consume deltas and retain raw history. No native-session injection; urgent control still uses the host. |
| `token_critic` | Discover `request={"schema":true}`, then provide the actual `base_dir`, optional session/transcript paths and time window. No model, GPU or project manifest is required. Missing native accounting stays unknown. Periodic reviews require explicit user enrollment and a host scheduler; inspect coverage and conditional savings before acting. See `docs/token-critic.md`. |
| `route`, `context_trim`, `locate` | Optional `capabilities.context=true`, selected reviewer and explicit text/query. Preserve agent-routing policy; never silently index a workspace. |
| `map_eval` | Optional `capabilities.domain_maps=true`; supported Beat Saber map content/path and metadata. Not a general game-map checker. Skip for unrelated formats. |

After a setup repair, rerun only the affected preflight/critic and the project's relevant real
validators. Report what was configured, what ran, what remains unverified and any exact blocker.
Do not stop at “review unavailable” when a missing project file or known dependency can be repaired
within the existing task. Do not turn setup recovery into permission to download models, change
providers, run arbitrary contract/plugin commands, or publish the user's project.

## Apple Silicon native reviewer

Consult `docs/mac-mlx.md` in the matching Kritic checkout and
`examples/profiles/mac-mlx-0.8b.toml`. Native MLX is externally managed and uses
`/v1/models` plus `/v1/systemone`, not laya `/health` or `/v1/decide`. Inspect RAM, disk,
memory pressure and startup peak before loading. Download only the selected 0.8B/base
weights on an 8 GiB M1. Preserve model-off defaults and unrelated services; do not
install laya/GGUF or switch to cloud/CPU to repair a native profile. All MLX scores
remain advisory, including 4B; checkpoint/precision/backend changes require fresh
quality checks and calibration. Use native `local_ready` status, not `laya_up`.
