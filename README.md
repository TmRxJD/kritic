# Kritic — Kev Meets Critic

A passing test only proves the assertions ran against the inputs they received. Kritic helps teams record what a change must demonstrate, verify its evidence, and choose which rules to enforce in hooks or CI.

Kritic includes a skill, a Rust MCP server, standalone CLI checks, and project configuration. Start with deterministic checks and the agent you already use. A dedicated GPU, local model, and extra LLM account are optional.

[Get started](#quickstart-install-the-minimum-then-choose-extras) ·
[Choose capabilities](#choose-your-capabilities) · [Hardware](#what-your-hardware-can-run) ·
[Agent skill install](#install-the-skill-for-your-agent) · [Client setup](docs/clients.md) · [Test release](https://github.com/TmRxJD/kritic/releases/tag/v0.5.0-test.14)

> Verify findings independently during this test release.
>
> Reproduce Kritic defects, fix them with regression coverage, and submit a PR.
>
> The people responsible for the work decide what to accept and ship.

## What Kritic governs

A current fixture can still test the wrong outcome.

Expand the table to see what each check can establish.

<details>
<summary>Checks and their evidence boundaries</summary>

| Concern | What it checks or supports | Boundary of the claim |
|---|---|---|
| **Requirements and acceptance** | Work contracts, current input/evidence hashes, declared assertions and enforcement wiring. | Uncovered prose and unrun checks stay unverified. A weak assertion cannot establish the whole requirement. |
| **Repository discipline** | Broad/focused/atomic commit budgets, staged-tree scope plans, file size, naming, layers, imports and organization rules. Explicit local hooks can reject noncompliant commits. | Size and pattern compliance do not prove semantic cohesion, modularity or good comments. Hooks can be bypassed. |
| **Opt-in worktree coordination** | Shared Codex, Claude Code and Hermes task/scope declarations, editing-worktree reservations, reviewed integration plans, and acknowledged same-worktree succession that preserves dirty work and fences previous writers. See [setup and coverage](integrations/coordination/README.md). | Enrolled sessions and supported structured writes are checked. Opaque commands remain cooperative, and model advice does not approve a merge. Fresh-session launching requires a separate controller. |
| **Tests and canonical sources** | One graph of canonical owners, test dependencies, reviewed hashes and generated JSON fixtures. Staleness checks flag drift; invariant checks inspect declared boundaries, guards and negative-test bindings. | Consistent hashes or matching guard text do not prove tests are correct, execute, or cover every important boundary. |
| **Implementation and behavior** | Project validators, security scanners, linters, browser interactions, accessibility/workflow rules, Windows desktop tests and resource/process measurements. | Evidence covers the checks and states actually exercised. Missing dependencies and unobserved effects remain gaps. |
| **Problem framing and product quality** | Debugging-case consistency, competing explanations and causal evidence; optional screenshot/novice review against explicit visual and workflow goals. | A consistent frame is not a proven root cause. Functional success does not establish professional or AAA quality. |
| **Maintenance and continuity** | Dependency inventory, opt-in registry lookups, estimated urgency/upgrade effort, private review history and comparison of explicit snapshots. | No automatic dependency upgrades, compatibility guarantee, cached acceptance or demonstrated cross-task learning. |
| **Opt-in session evidence** | [Session and handoff critics](docs/session-continuity.md) check pinned original context, user corrections, solutions, current fixtures and dirty work before a successor acknowledges ownership. Deterministic checks require no GPU. | Coverage depends on the supplied original capture and declared facts. No universal degradation threshold or automatic fresh-session controller is claimed. Requires test.14 or later. |
| **Command output** | Portable `kev run` / `kev show`, raw stdout/stderr archives, bounded deterministic excerpts and optional local relevance ranking. No GPU or MCP required. | Finite noninteractive commands only; excerpts can clip diagnostics. Model rankings never establish success. [Guide](docs/cli-filter.md). |
| **Agent context and project extensions** | Compact MCP discovery, optional context helpers, a separately enabled Hermes archive/recall engine, repository plugins and a Beat Saber evaluator. | No autonomous agent orchestration, implicit context takeover or general proof of domain quality. |

</details>

## How it fits your workflow


1. **Name the behavior you need.**

   Write acceptance assertions from the repository’s rules and record any unknowns.

   [Work contracts](docs/contracts.md) · [Repository policies](docs/repository-policy.md)

2. **Check what the assertions exercised.**

   Collect the inputs, the validator result, and the evidence it produced.

   Use the setup guide to resolve configuration gaps.

   [Agent setup](docs/agent-setup.md)

3. **Investigate a disagreement.**

   Read the source and reproduce the finding.

   If debugging stalls, weigh a stale expectation, a regression, and other explanations the evidence supports.

   [Framing review](docs/framing.md)

4. **Install the enforcement you need.**

   Choose scoped commit hooks or CI checks.

   Test and invariant contracts share a graph with work-contract checks.

   [Test and invariant contracts](docs/staleness.md)

5. **Recheck after the edit.**

   Run fresh validators.

   Save review history if you want to compare findings over time.

   [Review history](docs/memory-adapter.md)

<details>
<summary>Where evidence and enforcement meet</summary>

```mermaid
flowchart LR
    R[Repository rules and contracts] --> K[Kritic checks and evidence]
    T[Tests, scanners, interactions and measurements] --> K
    K --> A[Your agent independently reviews findings]
    A --> V[Changes and fresh verification]
    V --> K
    R --> G[Explicit hooks and CI gates]
```

</details>

### Give a governance decision better evidence

When today’s source and yesterday’s fixture disagree, start by asking who owns the rule.

Find out what changed and what evidence would settle the disagreement.

These companions can help you answer those questions.

| Decision | What to bring to Kritic |
| --- | --- |
| **Which source defines the rule?** | Use [Researcher](https://github.com/TmRxJD/researcher) to verify the original decision or specification and record any conflicting evidence before setting an acceptance assertion. |
| **What should this change touch?** | Use [WSNH](https://github.com/TmRxJD/wsnh) to identify the affected behavior, search for an existing implementation, and select meaningful regression checks for the work contract. |
| **Where does the implementation put the responsibility?** | Use [Ungrep](https://github.com/TmRxJD/ungrep) to find source-linked Rust observations and trace a disputed boundary. Bring the relevant sites into review and verify behavior separately. |
| **What could explain this failure?** | Use [2MP](https://github.com/TmRxJD/2mp) to keep competing hypotheses visible and rank a discriminating experiment before the next change. |
| **What action would unblock the review?** | Use [Jiminy](https://github.com/TmRxJD/jiminy) at a checkpoint with changed evidence to choose one next action, such as checking the canonical fixture before editing a baseline. |
| **Can the next session reproduce the decision?** | Use [Session Discipline](https://github.com/TmRxJD/session-discipline) to retain the original request, corrections, current evidence, and dirty work for a handoff. Kritic’s optional session checks can review declared handoff evidence. |

Kritic’s deterministic checks work independently.

## Quickstart: install the minimum, then choose extras

**Windows x86-64 is the full tested distribution.**

The Apple Silicon archive includes the CLI filter and Kev Tools for provenance and worktree coordination.

Build from source for the full MCP server on Mac.


1. Download [v0.5.0-test.14](https://github.com/TmRxJD/kritic/releases/tag/v0.5.0-test.14) for Windows.

   Verify it against `SHA256SUMS` and extract it to a folder you’ll keep.

   The ZIP includes `kritic.exe`, `kev.exe`, `kev-filter.exe`, the skill, examples, and docs.

   It also includes an optional desktop harness.

   Install the [Visual C++ x64 runtime](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist?view=msvc-170) if needed.

2. Open PowerShell in the extracted folder.

   Use the commands below for a fresh install.

   If you already have Kritic, back up your settings and merge the options you need.

   The minimum setup runs without Rust, Python, Node, Ollama, a model, or a separate API key.

3. [Install the skill](#install-the-skill-for-your-agent) and [connect the MCP executable](#connect-the-mcp-executable).

   Reconnect MCP after changing its executable or global configuration.

4. Call `status(start=false, base_dir=<actual repository>)` and follow its setup guidance.

   Run `artifact_validate(use_model=false)` on a small real change.

   Use a project validator to exercise the changed behavior.

```powershell
$env:KRITIC_HOME = (Resolve-Path .).Path
# Fresh install only. Preserve an existing kritic.toml instead of replacing it.
if (Test-Path .\kritic.toml) { throw "Existing config: preserve it and merge selected settings." }
Copy-Item .\examples\profiles\minimal.toml .\kritic.toml
.\bin\kritic.exe setup --yes --backend off --no-vision --no-harness --no-scanners --no-register
.\bin\kritic.exe doctor
```

The minimal profile includes artifact, work-contract, resource, and hygiene checks plus utilities.

Enable each extra capability group and install its listed dependencies.

If a check cannot collect evidence, run `doctor --base-dir <repo> --json` or project-scoped status.

Write any missing contracts from the repository’s actual rules.

[Agent setup and recovery](docs/agent-setup.md)

### Install the skill for your agent

Copy the whole [`examples/claude/skills/kritic`](examples/claude/skills/kritic) folder from the extracted package or matching source revision. Keep `references/setup.md` with `SKILL.md`. The folder works on all three hosts.

| Host | Copy the folder into | Check in a new local session |
| --- | --- | --- |
| Codex | `~/.agents/skills/` | Invoke `$kritic`. [Skill discovery](https://learn.chatgpt.com/docs/build-skills) |
| Claude Code | `~/.claude/skills/` | Invoke `/kritic`. [Skill discovery](https://code.claude.com/docs/en/skills) |
| Hermes | `skills/` under the active profile directory | Open `/skills`, then invoke `/kritic`. [Skill discovery](https://hermesagent.com/docs/user-guide/features/skills) |

On native Windows, `~` means your user profile (PowerShell `$env:USERPROFILE`). For Hermes use the active profile's own directory. The default is `$env:LOCALAPPDATA\hermes` on native Windows and `~/.hermes` on Linux, macOS and WSL. Use the effective `HERMES_HOME` if set. Install one copy per host or profile.

### Connect the MCP executable

Complete the runtime setup above, then connect the MCP executable so the host can run checks.

| Host | Setup |
| --- | --- |
| Codex | Merge the [stdio example](examples/codex/config.toml) into `~/.codex/config.toml` or a trusted project's `.codex/config.toml`. Use absolute paths for the executable and `KRITIC_HOME`. See [Codex MCP setup](docs/clients.md#codex-desktop-cli-ide-and-local-work). |
| Claude Code | Run `kritic register --claude` to register the MCP server and install its bundled skill. The command writes the Kritic skill and `ux-critic` agent. To preserve existing customizations, copy the skill manually and use the MCP-only command below. [Claude Code MCP setup](https://code.claude.com/docs/en/mcp) |
| Hermes | For MCP only, merge the stdio entry below into the active profile's `config.yaml` under `mcp_servers`. `kritic register --hermes` also installs and enables Kritic's Hermes plugin. Using it as the context engine requires a separate opt-in. [Registration details](docs/hermes.md#what-registration-changes) |

For Claude Code MCP-only setup, run

```sh
claude mcp add --scope user --env KRITIC_HOME="/absolute/path/to/kritic-home" --transport stdio kritic -- "/absolute/path/to/bin/kritic" serve
```

For Hermes MCP-only setup, merge

```yaml
mcp_servers:
  kritic:
    command: "/absolute/path/to/bin/kritic"
    args: ["serve"]
    env:
      KRITIC_HOME: "/absolute/path/to/kritic-home"
```

Use the actual executable path (`kritic.exe` on Windows) and the directory containing your `kritic.toml`. Forward slashes work in the YAML paths on Windows. Preserve other MCP entries. If `kritic` is outside PATH, use its full path when running registration.

In a new local session, invoke the skill and ask it to run `status(start=false, base_dir=<actual repository>)`. Confirm the server and intended capability are available, then validate a real change with `artifact_validate(use_model=false)` and your project's check.

To update, stage the next release or source build, keep your existing `kritic.toml`, and refresh the skill folder from the matching build. Preserve local skill edits before copying. Update the host's executable path if it moved, reconnect MCP, and repeat the status check.

## Filter noisy command output

A filtered excerpt can miss the cause of a failure.

Kev saves the complete streams and exit status so you can retrieve the original evidence.

```sh
kev run --goal "Find test failures and their causes" -- cargo test
kev show /path/to/runs/run-ID --stream stderr --from 1 --lines 30
# Optional: an already configured Mac Kev-0.8B / MLX endpoint.
kev run --kev --kev-url http://127.0.0.1:8009/v1/systemone --kev-model kev-latest -- cargo test
```

Use `bin/kev.exe` on Windows or `bin/kev` from the Apple Silicon CLI archive.

`kev-filter` is an equivalent alias.

Deterministic filtering needs no model, GPU, or MCP.

Optional Kev ranking applies to ordinary stdout.

Bounded excerpts can clip useful text, so check the raw evidence before drawing a conclusion.

Private logs have no automatic redaction or retention.

[Setup, limits, exit codes, and source builds](docs/cli-filter.md)

On an 8 GB M1, deterministic filtering cut output by about **97.7%** for one noisy synthetic command.

The filtered output preserved failure evidence.

The optional Kev-0.8B model ran and kept every scored candidate.

The measurement covers output bytes on that fixture.

[M1 validation](docs/mac-kev-filter-validation.md)

## Choose your capabilities

Enable the groups you need under `[capabilities]` in `$KRITIC_HOME/kritic.toml`, then reconnect MCP.

For deterministic use, leave `[review].backend` and `[vision].backend` at `"off"`.

[Example configuration and environment overrides](examples/kritic.toml)

<details>
<summary>Capability toggles, prerequisites, and tools</summary>

| Add | Toggle / prerequisite | Result and setup |
|---|---|---|
| **Commit and architecture policy** | `repository=true`; Git and `.kritic/repository.toml` | `repository_critic`, CLI scope plans and an explicitly installed hook. Choose `broad`, `focused` (default) or `atomic`. [Policy setup](docs/repository-policy.md). |
| **Read-only Git/CI inspection** | `git_ci=true`; Git, plus signed-in `gh` for PR checks | Discover a workflow schema on demand and get checkout state, CI status, and the first failing check's available evidence in one run. [Tool call efficiency](docs/tool-efficiency.md). |
| **Test currency and canonical sources** | `staleness=true`; `.kritic/test-contracts.toml` | `staleness_critic`; CLI `kritic staleness check`. `sync` previews fixture changes; only `sync --write` writes declared JSON projections. Review pins and assertions are never auto-blessed. [Guide](docs/staleness.md). |
| **Boundary invariants** | `invariants=true`; the same test-contract manifest | `invariant_critic`; CLI `kritic staleness invariants`. Checks required guards, release/debug mismatches, failure policies and mapped negative cases. Review whether the conditions are sensible and actually enforced. [Guide](docs/staleness.md#invariants-at-key-boundaries). |
| **Debugging framing** | `framing=true`; `.kritic/debug-case.json` and real evidence | `framing_critic`; CLI `kritic framing --schema`. This opt-in critic alone may be consulted at a stalled-debugging checkpoint. No experiments or commands run automatically. [Guide](docs/framing.md). |
| **Browser and UX checks** | `web=true`, `ux=true`; Chrome/Edge/Chromium and a useful target/workflow | `ui_test`, deterministic `ux_critic(novice="off")`. Native CDP needs no Node/Playwright. Provision enabled harness groups with setup; see below. [Tools](docs/tools.md). |
| **Security scanning** | `security=true`; gitleaks, OSV, Semgrep/Bandit and relevant scanners | `security_critic`. Setup provisions scanner tools; uv is needed for Python scanner installation. Missing scanners remain gaps; cargo-audit is an optional cross-check. [Setup](docs/agent-setup.md). |
| **Code quality** | `quality=true`; the project's linters/typechecker and dependencies | `code_quality_critic`, metrics and declared organization rules. Kritic does not install the project's toolchain. [Tools](docs/tools.md). |
| **Windows desktop / Unity** | `desktop=true`, optionally `ux=true`; Python 3.11+, uv, pywinauto, interactive desktop; matching Unity editor if used | Desktop interactions, workflow evidence and Unity tests. The app under test may need its own GPU. [Desktop](docs/tools.md), [Unity](docs/unity.md). |
| **Technical debt** | `debt=true`; real manifests/lockfiles | Offline inventory and maintenance review. Separately opt in to `online=true` for public registry evidence. Urgency and migration effort are estimates, not an upgrade promise. [Guide](docs/technical-debt.md). |
| **Review history** | `history=true`; explicit reports, inputs and private storage | Record/list/compare snapshots and export a separate low-trust jcode-format file. No automatic indexing or live jcode integration. [Guide](docs/memory-adapter.md). |
| **Project plugins / maps** | `plugins=true` / `domain_maps=true`; relevant project evaluator and dependencies | Explicit repository checks or Beat Saber structural/heuristic evaluation. [Plugins](docs/plugins.md), [maps](docs/tools.md). |
| **Additional model opinions** | Explicit text/vision backend and compatible provider/model | Text criticism, screenshot review, model novice or context helpers. Separate installation/credentials are optional. [Reviewers](#optional-cloud-or-local-review). |

</details>

For fresh deterministic optional setup, use `--yes --backend off --no-vision --no-register`.

Add `--no-scanners` to provision harness groups alone.

Add `--no-harness` to provision scanners without browser and desktop tooling.

Review `setup --help` and existing settings first, especially if you already configured reviewers.

Setup can download dependencies.

The skill itself requires no new model or API account.

`KRITIC_CONFIG` and other environment overrides take precedence over the file.

Use status to check the effective settings.

`doctor --online` explicitly calls a reviewer.

[Source builds](docs/getting-started.md#install-from-source-and-configure)

## What your hardware can run

You can run the core checks on a CPU.

Enable heavier tools for the evidence you need and budget separately for builds, browsers, and scanners.

**16 GB system RAM** is a practical recommendation for ordinary IDE and browser use.

Kritic has no measured minimum for that workload.

<details>
<summary>CPU, cloud, and local GPU configurations</summary>

| Machine / reviewer | What you can use | Limits |
|---|---|---|
| **CPU, no dedicated GPU, no extra API key** | Governance/contracts, repository/test/invariant/framing checks, history/debt, and other deterministic tools after enabling relevant groups and installing dependencies. Your current agent interprets the evidence. | No separate Kritic model scores or image-model opinions with backends off. No blanket offline guarantee: setup, scanners and browsers may access networks. |
| **CPU + direct cloud API** | Deterministic tools plus optional text review; vision/novice with a compatible image-capable API and explicit vision configuration. | Separate API access is required; selected review inputs go to that provider. Assistant subscriptions and host OAuth tokens are not reused. |
| **8 GB GPU** | Deterministic tools and a local Kev Q8 testing target: about 5 GB recorded usage, with roughly 1.5–2 GB reserved for display/system/apps plus slack. | Available VRAM varies. Vision on 8 GB is tight and unverified. Mixed-Q4 Kev is about 4.21 GB on disk, not a 2 GB model. |
| **12 GB+ GPU** | Recommended sequential local Kev/vision testing, alongside deterministic tools. | No promise of concurrent fit or accurate judgments; unrelated applications still use VRAM. |
| **CPU-only local Kev** | Optional slower text review with `kev.cpu_only=true` and a CPU service. | Model RAM/runtime overhead are additional; no measured minimum RAM/latency or CPU-vision guarantee. |

</details>

Windows desktop automation requires an interactive Windows desktop.

Local Work, Codex, and Cursor can use a local installation.

Remote workers need their own installation and access to the tools.

Kritic uses stdio MCP.

Linux and macOS core and browser paths still need field validation.

The Apple Silicon package covers the CLI filter and Kev Tools companion.

## Optional cloud or local review

Let the agent you already use interpret deterministic checks.

Add a Kritic reviewer if you want a separate advisory opinion.

Cloud review supports OpenAI, OpenAI-compatible chat endpoints, Anthropic, Gemini, and JEV.

Choose an exact model ID and credential environment variable, then verify protocol support.

Local calibration does not carry over to self-reported cloud confidence.

Screenshots go to a cloud reviewer only if you enable cloud vision.

[Cloud setup](docs/cloud.md) · [Local models](docs/getting-started.md#optional-local-models)

<details>
<summary>Cloud example, local memory controls, and context options</summary>

```toml
[review]
backend = "cloud"          # default: off
[cloud]
provider = "openai-compatible"
url = "https://openrouter.ai/api/v1/chat/completions"
model = "your-provider/model-id"
key_env = "OPENROUTER_API_KEY"
max_output_tokens = 4096
```

Compatible native Kev servers default to adaptive `auto` memory mode.

Choose `low-commit` for streamed GPU weights or `high-commit` for resident weights.

Kritic can request a temporary, acknowledged memory yield for local vision or `ui_test`.

It releases the yield before Kev triage.

This memory feature needs a compatible native server.

Older servers and off/cloud backends need no changes.

Check available resources and OS pagefile settings separately.

[Memory profiles and reservations](docs/model-memory.md)

Model context helpers require `context=true` and a text backend.

Hermes archive/recall is a separate opt-in.

Its absolute caps account for the model’s actual context length and supplied whole-request overhead.

On Apple Silicon, opt into [native Kev-0.8B MLX testing](docs/mac-mlx.md) without laya.

The pinned M1 profile uses short, bounded requests and produces advisory probabilities.

The separate 4B template needs a larger Mac and fresh quality checks.

</details>

## Why Kritic: Kev + critic

Kev triages real tool results by assigning categories to bounded inputs.

It can offer an advisory judgment about relevance, issue type, or evidence sufficiency.

Your agent verifies the finding.

Typed output alone cannot establish calibration or correctness.

A model can flag correct code or miss subtle bugs.

The Rust core owns process, browser, and file lifetimes and coordinates optional model resources.

The compiled core runs without Python, Node, or a garbage collector.

Optional tools carry their own dependencies.

External commands run with your privileges.

[Architecture](docs/architecture.md)

## Evidence from real use

Tracker’s intentional JavaScript NUL separator looked binary to the governance check.

An independent syntax check showed the source was valid.

Kritic now reports this UTF-8 warning separately from coverage failures.

[Tracker audit](docs/repository-policy.md#first-tracker-audit)

<details>
<summary>Other reproduced results and what they cover</summary>

- **GPU-free validation.**

  On 2026-10-10, a focused independent/Kritic rerun of Towerium controller tests with Kev off recorded **78 passed, no failures or skips**.

  The result covers the assertions that ran.

  [Public record](https://github.com/TmRxJD/towerium/blob/778febf06ef81a606829997fea8be59a2b52cbe2/VALIDATION.md)
- **Contract drift.**

  The change-and-sync example uses independent control-ID vectors, derived fixtures, and two mapped test files.

  Regenerating the fixture retained `authority_changed`.

  The run checked three declared invariant bindings.

  [Workflow](docs/staleness.md)
- **Project checks.**

  Beat Agent’s `map-score` plugin rejected a synthetic overlapping-note map.

  The run verified the detector on that map.

- **Browser observations.**

  Independent reproduction exposed focus-only and scroll-only effects in native and legacy testers.

  Both were corrected.

  Missing scanners, stale hashes, and empty or optional-only contracts leave gaps.

[Field evidence and reproducers](docs/field-evidence.md) records input scope, observed results, and limitations.

</details>

## Known limitations and experiments

<details>
<summary>Open dependencies, observation gaps, and experimental capabilities</summary>

- **Command evidence.**

  Filtering can clip diagnostics or add more metadata than a short command emits.

  Kev ranking remains uncalibrated.

  Check the raw logs.

  [CLI limits](docs/cli-filter.md)
- **Browser dependency.**

  The browser stack resolves `block-buffer 0.10.4` through chromiumoxide’s WebSocket dependencies.

  The published fix for [GHSA-qwgh-2vcv-g2f7](https://github.com/advisories/GHSA-qwgh-2vcv-g2f7) requires a semver-major dependency change.

  Kritic exploitability is unknown.

  The standalone filter runs independently of the browser stack.

  [Issue #24](https://github.com/TmRxJD/kritic/issues/24)
- **Browser and desktop coverage.**

  Tests can miss canvas, audio, and app-state effects.

  Windows desktop fixtures have intermittently emitted empty output.

  Focused reruns passed, and the original full-suite failure remains recorded.

  [Canvas issue #1](https://github.com/TmRxJD/kritic/issues/1)
- **Visual review.**

  Judgments are uncalibrated and return `approval=null`.

  Use rubrics and reference screenshots to review specific visual goals.

  [Visual guidance](docs/visual-quality.md)
- **Static evidence.**

  Hashes and regex bindings cover declared source and guard patterns.

  Verify semantics, reachability, CI execution, branch protection, and overall coverage with their own evidence.

- **History.**

  Reports are explicit snapshots, with a separate low-trust jcode-format export.

  The CPU semantic-map experiment missed its retrieval-quality gates and remains off by default.

  [Measurements](docs/semantic-map.md) · [History and export limits](docs/memory-adapter.md)
- **Platform and efficiency measurements.**

  Local GPU, provider, and OS combinations need field validation.

  Reference-token reductions measure MCP discovery.

  Billing savings remain unmeasured.

  [Schema budget](docs/schema-budget.md)

</details>

## Review a work contract

Write `.kritic/contract.toml` from your project’s real requirements.

The [example](examples/contract.toml) shows the syntax.

```sh
kritic contract --base-dir .
# Only after reviewing the declared shell commands:
kritic contract --base-dir . --run-commands
```

Review the declared commands before using `--run-commands`, since they run with your privileges.

Project commands remain unverified until run.

| Exit code | Meaning |
| --- | --- |
| `0` | Declared required checks verified. |
| `1` | Violations found. |
| `2` | Results remain unverified. |

Pair static `test_freshness` and `invariants` checks with validators that exercise real behavior.

[Format and enforcement](docs/contracts.md)

## Testing and contributing

If a finding seems wrong, keep the original evidence and reproduce the disagreement independently.

Fix confirmed defects with regression coverage.

[Tester guide](docs/testing-release.md) · [Contributing](CONTRIBUTING.md) · [Security policy](SECURITY.md)

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
# Hermes tests require the matching real Hermes ABC and this binary's absolute path.
python -m pip install pytest==9.1.1 PyYAML==6.0.3 ruamel.yaml==0.18.16
python -m pytest integrations/hermes/tests
python scripts/test_calibration_policy.py
```

Live models and APIs are opt-in.

Offline mocks cover the configured cases.

Report actual false positives, false negatives, setup gaps, and useful findings.

Keep private code, credentials, and reports out of public issues.

[Agent setup](docs/agent-setup.md)

## Documentation

**Test.14 prompt intake.**

For advisory briefs, opt into small local Qwen, a direct cloud API, or the official Codex CLI with an existing login.

Native hooks add advisory context and preserve the user’s original authority.

Enable only the stages and providers you need.

Direct OAuth and a full task manager are separate capabilities.

[Prompt intake pipeline](docs/prompt-pipeline.md)

[Getting started](docs/getting-started.md) · [Configuration](docs/configuration.md) ·
[Client setup](docs/clients.md) · [All tools](docs/tools.md) ·
[Contracts](docs/contracts.md) · [Repository policy](docs/repository-policy.md) ·
[Test/invariant contracts](docs/staleness.md) · [Debugging framing](docs/framing.md) ·
[Technical debt](docs/technical-debt.md) · [Review history](docs/memory-adapter.md) ·
[Architecture](docs/architecture.md) · [Security audit](docs/security-audit.md) · [Policy runner](docs/policy-runner.md) · [Other Kev testing uses](docs/kev-testing-uses.md)

[Apache-2.0 license](LICENSE).

Optional models, runtimes, scanners, and other dependencies retain their own licenses.
