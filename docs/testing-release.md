# Test.15 release protocol

Evaluate Kritic and its skill on scoped real work. Independently verify findings
with current source, raw execution evidence and the user's acceptance criteria.
Record false positives, false negatives and cases where the tools could only
report a gap. Reproduce a confirmed Kritic defect before a focused upstream fix.

## Fresh installation acceptance

1. Match the tag, `kritic --version`, `SOURCE-REVISION.txt`, `RELEASE-MANIFEST.json`
   and archive hash from `SHA256SUMS`. Run from a freshly extracted Windows package
   with optional models disabled.
2. Follow the [quickstart](../README.md#quickstart-install-the-minimum-then-choose-extras).
   Verify Python, genuine WSNH and Researcher skills, the standalone runtime and
   reviewed hashes in `$KRITIC_HOME/companions.json`. Check `kritic doctor` and
   perform real MCP initialization and tool discovery. CI fixtures exercise
   bootstrap with synthetic authority. End-user smoke tests use genuine companions.
3. Run a small actual validator through `artifact_validate(use_model=false)` and
   inspect command evidence. Report missing configuration and skipped checks
   alongside the result.
4. Exercise relevant [Focus](focus-critic.md), [Builder](builder-critic.md) or
   [Config](config-critic.md) routes with scoped real observations. For
   [Ungrep/ACS](ungrep.md), verify the applied Researcher plan and full declared
   inventory, then check activation, exact-symbol trace or source continuity.
   For the [CLI pipeline](pipeline.md), retain intake, stage receipts and final
   evidence. A successful validation or inspection call can still describe a
   refused or incomplete job.

## Archived Tower Simulator canary

The earlier test.15 canary used an isolated, four-file archived Tower Simulator
projection with local companions and model annotation disabled. It exercised
archive bindings, request validation, retained intake and refusal controls. It
reached a terminal context refusal before normalization and execution. Ungrep
reported `Relationship index refuses duplicate observation IDs`. Requalify
positive results on the exact build being distributed and retain the failed
case. Live Tower deployment, executable pipeline admission, paired Config
producer parity and native Focus acknowledgement each require separate evidence.
Record which observations apply to which binary and source revision.

Test.13 adds the `kev-tools` companion MCP executable, opt-in version/provenance
selection and shared Codex/Claude/Hermes worktree scope coordination. Both Windows
and Apple Silicon archives contain `bin/kev-tools` (with `.exe` on Windows) and
`bin/coordination/`. Python 3.11+ and Git are required for coordination; the
deterministic tools need no model or GPU. Hook enrollment is explicit: follow the
[coordination guide](../integrations/coordination/README.md). Existing client sessions
must reconnect after registration. Opaque shell effects remain cooperative and no
review plan authorizes an automatic merge or deletion.

Test.6 adds the standalone `kev` / `kev-filter` command-output filter and optional native
MLX reviewer profiles. The Windows ZIP contains Kritic and both filter aliases. The
Apple Silicon CLI archive contains the two filter aliases plus matching source/docs,
**not a prebuilt Kritic MCP server**. See [filter setup and limits](cli-filter.md) and
[Mac model setup](mac-mlx.md). Filtering itself needs no model, GPU or MCP connection.

For CLI tests, execute actual failed children, compare both raw streams byte-for-byte,
exercise literal arguments, timeout/cancellation, bounded log/excerpt limits and raw
retrieval. For model-enabled tests require nonzero successful ranking calls, distinguish
protocol/fallback checks from calibrated quality, and verify protected diagnostics and
child failures survive. Measure the full emitted output, including metadata. Synthetic
byte reduction is not general token savings. Test defaults with inference disabled too.

Use matching binary/configuration versions: repository policies/hooks, expanded organization
review, history and technical-debt tools require `v0.5.0-test.4` or later.
Framing, staleness, invariants, compact discovery and project-aware setup recovery require
`v0.5.0-test.5` or later. Published packages contain matching source, docs, skill, configuration
examples, a source revision and a binary SHA-256 manifest. Verify release asset checksums and
`kritic --version` before testing; CI development artifacts below are a separate distribution.

For repository tests, record `broad`/`focused`/`atomic`, explicit overrides, staged-tree identity,
inventory/exclusions and unresolved import coverage. Exercise stale plans, out-of-scope paths,
oversized changes, malformed policy and hook failure/bypass cases. A green static gate cannot
establish semantic cohesion or sufficient explanations. [Repository policy](repository-policy.md).

Optional history tests must preserve its boundary: historical reports never approve
current work. Check disabled-tool behavior, malformed/tampered records, corpus/path/size limits,
context mismatch, paginated metadata and truncated comparisons. Inspect exports for raw source,
report/context strings and local paths; a format fixture alone does not validate live jcode
import or memory savings. [Commands and limitations](memory-adapter.md).

Technical-debt tests must distinguish a declared requirement, a resolved lockfile version and
an observed registry default. Exercise offline misses, stale caches, private sources, failed
lookups, newer installed versions, qualifiers and the online batch deadline. Upgrade effort is
an estimate: validate exact-version migration notes, environment-variable names and actual
upgrade/test results before treating the estimate as demonstrated work. [Debt guide](technical-debt.md).

Test staleness/invariants with both consistent and changed authorities, unknown test coverage,
malformed graphs, tampered evidence and dry-run/write fixture projection. Synchronizing a fixture
must not clear a changed-authority review signal. Run the packaged CLI/MCP with models disabled
from a fresh extracted directory, not just from a source checkout.

## Development CI binaries

A CI run stages `kritic-windows-test` after its Rust checks pass. It contains `kritic.exe`,
`kev.exe`, `kev-filter.exe` and
`manifest.json`, with the PR head, tested checkout, run ID and per-executable SHA-256. Artifacts are
retained for three days. Choose the run for the source revision you intend to test and confirm
its checks passed; compare the executable hash with that manifest before using it.

This is a standalone Windows test executable, not the published release ZIP or a complete
optional-harness package. Use configuration/examples from the matching source revision and
the [quickstart](../README.md#quickstart-install-the-minimum-then-choose-extras). The core
requires verified local companions. Rust, a model and a GPU are optional for the prebuilt binary.
For example, the hash can be checked with `Get-FileHash .\kritic.exe -Algorithm SHA256`.
Keep an existing working executable/configuration until the replacement has passed `doctor`
and an actual MCP initialization/tool-discovery test in your client.

The objective is to evaluate the viability of Kritic's skill, tools, configuration and findings.
Do not inherently trust a critic, including a deterministic checker. Validate its inputs, scope,
test discovery, assertions, execution evidence and applicability. A correct parser check cannot
establish correct business logic; a model's opinion cannot establish a test was executed.

For each finding, record the reproducer, independent evidence, expected/actual result, Kritic
version, enabled capabilities, platform, provider/model (if any) and whether it helped the task.
Record false positives, false negatives, latency and workflow cost. Missing dependencies,
uncalibrated models and untested environments remain explicitly unverified.

## Vacuous checks to reject

- No tests discovered, zero required checks, all criteria skipped, or a requirement with no assertions.
- Existence/substring checks presented as proof behavior works; regexes that match everything.
- Stale reports, mismatched input hashes, fabricated screenshots/scores, unexecuted command claims.
- Thresholds borrowed from another provider/model/quantization or generated “confidence” treated
  as measured reliability.
- Assertions that merely repeat implementation constants, optional-only coverage presented as
  full task acceptance, or “CI configured” presented as “CI ran/branch protected”.

## Fix Kritic defects and contribute

Agents using this test-release skill should fix reproducible problems in Kritic directly:
locate/clone the Kritic checkout, create a focused branch, add a regression reproducer, fix the
underlying implementation, run meaningful checks, and open a PR to https://github.com/TmRxJD/kritic.
Do not bypass checks or weaken an expectation to obtain green output. Keep the user's target
project changes separate from Kritic fixes. A target-project bug is not automatically a Kritic bug.
Include sanitized evidence and explicit limits in the PR; no credentials/private user code.
Do not send unrelated messages or publish the target project. If repository access or credentials
prevent a PR, retain the verified patch/reproducer and report the precise blocker without claiming
the issue was fixed upstream.

Use [CONTRIBUTING.md](../CONTRIBUTING.md) for checks and the bug report/PR templates. A live API
or GPU test is optional and requires configured access; offline mocks are the baseline.
