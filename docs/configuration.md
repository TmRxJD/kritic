# Configuration

Test.14 prompt intake: enable `capabilities.prompts`, then select
`prompt.backend=off|local|cloud|codex`, `prompt.model`, `prompt.codex_exe` and
`prompt.timeout_s` (1..120). Optional `prompt.cloud_format=prompt|json_object|json_schema`
requests structured output only for supporting OpenAI-compatible/OpenAI endpoints;
the default is prompt-only compatibility. Capability and model default off. Selecting a provider
does not enroll a hook. See [prompt pipeline](prompt-pipeline.md) and `[prompt]`
in the canonical example.

Test.14 session/handoff review is off by default: `capabilities.sessions=false`.
Opt in with `true` or `KRITIC_CAP_SESSIONS=true`; lifecycle hooks/controller enrollment
are separately explicit. [Schemas and setup](session-continuity.md).

The standalone test.10 CLI filter uses command-line flags and `KEV_LOG_DIR`, independently
of `kritic.toml`. No capability toggle or MCP restart is needed. `--kev` opts into
an existing local ranker per invocation; it never starts/downloads a model. The server
configuration owns 0.8B/4B weight selection. [Flags, defaults and limits](cli-filter.md).

Read `$KRITIC_CONFIG`, otherwise `$KRITIC_HOME/kritic.toml`, otherwise `~/.kritic/kritic.toml`.
Precedence is environment variable → TOML → built-in default. Use an absolute KRITIC_HOME
for models, reports, logs, keys and caches. All accepted keys and environment aliases are in
[the annotated config](../examples/kritic.toml); tests keep that list synchronized.

## Deterministic baseline

```toml
[review]
backend = "off"
[vision]
backend = "off"
[capabilities]
web = true
ux = true
security = true
quality = true
desktop = true
resources = true
contracts = true
repository = true
history = false
debt = false
framing = false
staleness = false
invariants = false
plugins = true
context = false
domain_maps = false
[tools]
disabled = []
```

No GPU, inference downloads or reviewer API calls are needed for this profile. Optional tool
dependencies can still be missing; status/doctor expose configuration and availability, while
each result reports what actually ran. Capability toggles hide tools from MCP discovery and
execution. Explicit `tools.disabled` exclusions take precedence. Restart the server/client.

`capabilities.repository` (built-in default true) exposes `repository_critic` and enables
explicit repository CLI checks. The minimal profile sets it false. Set it true deliberately for
[repository-owned policies and hooks](repository-policy.md); installing Kritic does not install a
Git hook. These repository features require `v0.5.0-test.4` or later; the older
`v0.5.0-test.3` binary predates them. Repository rules live in `.kritic/repository.toml`, separately from this
user/server configuration; unknown repository-policy keys fail rather than being ignored.

`capabilities.history=false` is the built-in and minimal-profile default. Opt in with `history=true`
or `KRITIC_CAP_HISTORY=true` for `review_history` / `kritic history`; no model or embedding is
needed. It retains selected reports privately in `runs_dir/history`, hashes explicitly supplied
inputs/context, and exports a separate low-trust jcode-format file. It never reuses a historical
pass as current verification. [Commands, privacy, bounds and limitations](memory-adapter.md).

`capabilities.debt=false` is the built-in and minimal-profile default. Set `debt=true` or
`KRITIC_CAP_DEBT=true` for `technical_debt_critic` / `kritic debt` in `v0.5.0-test.4` or later. It needs no
model and defaults to no HTTP. Registry lookups require explicit per-call `online=true` /
`--online`; `refresh` additionally requires that online opt-in. Repository declarations live
in `.kritic/debt.toml`. [Coverage, privacy, cache, ratings and upgrade workflow](technical-debt.md).

`capabilities.framing=false` / `KRITIC_CAP_FRAMING=false` is the default in test.5+ for
`framing_critic` / `kritic framing`. Enable deliberately and restart MCP. It needs no model
or GPU and reads only the explicit debugging case/evidence; no commands, HTTP or workspace
indexing run. The default case is `.kritic/debug-case.json`; `kritic framing --schema` prints
the schema. [Case construction, privacy and mid-debugging exception](framing.md).

`capabilities.staleness=false` and `capabilities.invariants=false` are the built-in/minimal
profile defaults in test.5+. Enable either group deliberately and restart MCP. Both use
`.kritic/test-contracts.toml` for declared ownership, source/test hashes, fixture projections
and invariant evidence. Run `kritic staleness --schema` before creating the manifest; do not
invent a passing contract. Checks are read-only. Fixture synchronization is a separate,
explicit operation and never establishes test freshness or semantic correctness.
[Setup and evidence limits](staleness.md).

`capabilities.config` defaults to false. Enable it or set `KRITIC_CAP_CONFIG=true` and
reconnect to expose `config_critic`. The standalone CLI audits project policy and producer
evidence without enabling MCP. See the [configuration critic](config-critic.md).

`review.backend`: off, local, cloud, or explicitly selected auto (discover local installation
only; never fall back to cloud). `kev.backend` is a legacy alias; conflicting values disable
inference and produce a config diagnostic. Fresh installs default to off. Invalid backend and
capability values fail closed. Inference refuses configuration errors rather than silently
sending data through another backend.

The independent review policy is shared across critiques:

- `review.follow_up = "always"` (default) requests a second review even after a successful local critique.
- `"fallback"` requests a second review when the primary model is unavailable, the response is invalid, or the evidence is incomplete. `"off"` disables the policy.
- `review.follow_up_target = "session"` (default) directs the host agent to open a separate session with an available model. Use an image-capable model for visual work.
- `"codex"` runs a fresh, ephemeral Codex CLI session for visual reviews using the CLI's existing login. Install `codex` on PATH and sign in with `codex login`. Choosing this target authorizes attaching the original images to that session. The result appears under `codex_follow_up` alongside the primary review. If the CLI or its review is unavailable, Kritic asks the host to start a separate review. For other critiques, the host manages that session.
- `"cloud"` uses the configured provider and model. Selecting it authorizes sending the supplied review inputs to that provider. Visual review automatically keeps the cloud report alongside the local report. For other critiques, the host sends a bounded evidence packet through `cloud_critique`. A cloud failure still requires a separate host session when one is available.

The host opens its own independent sessions. Kritic exposes the policy through `status` and does not acquire access to a coding client's model subscription. Keep the primary result, second opinion, and deterministic findings distinct.

`vision.backend` is independently off/local/cloud. Local uses Ollama. Cloud uses the selected
cloud transport and `vision.cloud_model` (defaults to cloud.model). The model must accept images;
JEV is a text decision backend, not a cloud vision backend. Cloud vision scores are advisory.

## Externally managed local models

In `v0.5.0-test.4` or later, set `kev.externally_managed=true` and/or
`vision.externally_managed=true` when a shared router or service manager owns those endpoints.
Their environment overrides are `KRITIC_KEV_EXTERNALLY_MANAGED` and
`KRITIC_VISION_EXTERNALLY_MANAGED`; both default false and require real booleans.
The selected backend still controls whether Kritic uses the local endpoint.

Kritic can connect and send authorized inference requests, but will not start, restart, stop,
provision or explicitly evict the externally managed service/model. An unavailable endpoint
returns an ownership-specific error. External vision requests omit the `keep_alive` override;
the provider owns loading/residency and may load the requested model for ordinary inference.
No `/api/ps` residency endpoint is required. Existing GPU leases remain in force; this setting
does not assert GPU separation, sufficient VRAM or shared-router scheduling compatibility.

GPU device selection/pinning belongs in the external owner's configuration. Keys such as
`device`, `gpu_uuid`, `max_batch` and `vulkan_visible_devices` are not Kritic configuration;
unsupported keys produce diagnostics rather than silently configuring hardware. Preserve
external-owner details as comments/provenance, not unsupported active TOML settings.

## Credentials and network

Explicit cloud configuration selects provider, full API endpoint, model and `key_env`/`key_file`.
Only the named environment variable or key file is read; keys are never stored in TOML or
printed in Debug output. Default saved credentials are bound to provider and endpoint origin;
a change requires a new save. Explicit key_file paths are an intentional credential selection. `kritic key` prompts for the configured credential. Keep API keys
out of contract commands, test artifacts and source-control commits.

HTTPS is required except loopback HTTP mocks/services. Endpoint userinfo, query strings and
fragments are rejected; authenticated redirects are disabled. Requests have a timeout, a
1 MiB input limit, a 2 MiB response limit and an output-token cap. There are no automatic retries
or model/provider fallbacks. API failures/invalid output remain unscored. Providers using
nonstandard authentication or query parameters require an appropriate compatible gateway.

`status` makes no paid call and does not start inference unless you explicitly request
`start=true` for a selected local backend. `doctor --online` is an explicit reviewer probe.
Local models are loaded on demand/background warmup only after opting into local review.
Scanner feeds/rules, installers and tested websites can use networks independently of inference.

Cloud provider examples: [cloud.md](cloud.md). Contract execution is a separate per-call opt-in:
`run_commands=true` / CLI `--run-commands`, after reviewing the manifest's commands.

For Apple Silicon, see [native MLX setup and profiles](mac-mlx.md). `kev.local_runtime`
selects `laya` (default) or `mlx`; native endpoint/checkpoint/base/dtype are explicit,
loopback-only, externally managed and never inherit laya Q8 calibration.


## Required standalone companions

Operational CLI commands and MCP startup require WSNH contract v1 and Researcher
contract v1. Researcher covers bounded local repositories, logs, supplied files,
artifacts and authoritative external sources; it does not require internet search.
Both skills remain usable independently of Kritic. Kritic uses the existing
standalone WSNH Python validator; no model runs during dependency checks.

Place a reviewed `companions.json` in the Kritic home (`KRITIC_HOME`, normally
`~/.kritic`). The manifest has exactly these fields:

```json
{
  "version": 1,
  "wsnh_contract": 1,
  "researcher_contract": 1,
  "python": "/absolute/path/to/python",
  "wsnh": {
    "skill": { "path": "/absolute/wsnh/SKILL.md", "sha256": "actual lowercase SHA-256" },
    "companion": { "path": "/absolute/wsnh/companion.py", "sha256": "actual lowercase SHA-256" },
    "validator": { "path": "/absolute/wsnh/validator.py", "sha256": "actual lowercase SHA-256" },
    "schema": { "path": "/absolute/wsnh/plan.schema.json", "sha256": "actual lowercase SHA-256" }
  },
  "researcher": {
    "skill": { "path": "/absolute/researcher/SKILL.md", "sha256": "actual lowercase SHA-256" }
  }
}
```

The example is a shape, not an installable manifest. Use existing absolute local
paths and the actual SHA-256 of each reviewed file. Companion and validator must
be the matching standalone pair in one directory. The runtime `--schema` response
must equal the pinned schema and expose the v1 Researcher evidence contract.
Pins establish byte identity and reviewed configuration, not skill quality,
research truth, host attestation or task admission. Do not blindly rehash a
changed dependency to suppress a mismatch; review and install the compatible
source first. Existing coordinator installation does not create this core manifest.
The required dependency manifest also does not register an evaluator plugin.
For supported project discovery, copy the reviewed installer-generated WSNH
manifest (with the exact installed companion entrypoint) to
`.kritic/plugins/wsnh.toml` within authorized scope, then check `plugin_list`.
The repository source manifest uses a relative command and is suitable only for
that checkout. Packaged, core-verified and discoverable are separate observations.

`kritic doctor` reports missing, incompatible and tampered dependencies with
repair details. `--help`, `--version`, setup, registration, uninstall, key management
and telemetry diagnostics remain available for recovery. Operational CLI work
stops before dispatch or model warmup when verification fails. MCP startup fails
with the same repair; already connected MCP sessions recheck pins before each
operational tool call. The existing `status` diagnostic remains available in an
already connected session. Each observation reads actual manifest and source
pins; only successful standalone protocol probes are cached by those identities.
Changing or deleting a dependency invalidates reuse; failed probes are never cached.

### Researcher provenance before Ungrep

Ungrep's manifest accepts `research_plan = ".kritic/research.json"` (the default).
This file is a full existing WSNH v1 evidence document, validated by the same
standalone companion used by coordinator admission. A receipt wrapper alone is
insufficient: reference the full plan artifact. This standalone validation does
not grant worker admission. Reuse an existing current plan; Kritic does not invent
research or automatically regenerate its provenance.

The plan must contain `research.disposition = "applied"` and authority pins matching
the required Researcher and WSNH skills. `not_applicable` cannot authorize discovery.
Its `research.corpus` must reference a pinned JSON corpus snapshot with:

```json
{
  "root": "/canonical/absolute/project",
  "config_sha256": "actual SHA-256 of the consumed Ungrep manifest",
  "source_inventory": {
    "src/lib.rs": "actual SHA-256 of this current source"
  }
}
```

The snapshot is ordinary WSNH corpus evidence, not another research receipt.
Its canonical root, consumed configuration and exact complete source inventory
must match the current bounded Ungrep corpus, including added and deleted files.
This content identity covers dirty working-tree revisions as well as committed
ones. The full validator also checks every plan pin. Failure occurs before the
Ungrep writer directory, model, classifications or snapshots are created.

Models retain the validated plan pin and required companion identity. Activation
and tracing reject missing or stale provenance and changed source inventories.
Earlier persisted observations are explicitly unverified/migration-needed; retain
their snapshots, supply current research and rerun analysis. No legacy observations
are silently granted provenance. A valid hash and schema do not prove that a
researcher's prose or substantive claims are true.
