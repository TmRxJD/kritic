# Configuration critic

`kritic config-critic` reviews how a project defines, overrides and consumes configuration. It uses the project’s loader as the authority for effective settings. The repository policy records ownership, type, unit, source locations and explicit override precedence without duplicating the default value.

The CLI works offline with Kritic’s [required local companions](configuration.md#required-standalone-companions) installed. Enable `[capabilities] config = true` or `KRITIC_CAP_CONFIG=true` and reconnect to expose `config_critic` in MCP. No hook, model or project command runs as part of an audit.

## Source audit

1. Run `kritic config-critic schema` for the request, policy and producer evidence schemas.
2. Add a `[configuration]` section to `.kritic/repository.toml`. Start with one canonical file, a bounded list of reviewed source files and one key from the actual loader. The [scheduler example](../examples/config-critic/.kritic/repository.toml) shows the policy.
3. For each key, record a stable semantic ID, owner, meaning, type and unit. Use `unitless` for values without units. A `definition` signal must capture one typed JSON scalar named `value` on the `default_anchor` line. The critic reads that scalar from the canonical file. A computed default whose value cannot be captured this way stays uncovered.
4. List supported override routes in low-to-high precedence after the implicit `default`. Each route names its selector and a unique resolver anchor in the canonical file. A `direct_read` signal must locate that route. Review all unexpected matches in the declared source files. Add a narrowly anchored exclusion with a reason for runtime state, derived values, fixed constants, test fixtures, a different meaning or private configuration.
5. Declare each required consumer by semantic stage and give its actual observation location for each role. The paths are repository-relative. Anchors match a unique, single-line source substring. Use `identity` for unchanged values or `multiply_integer` with an explicit positive factor and output unit for an exact signed integer conversion. Other transforms stay uncovered pending an explicit contract.
6. Provide `{"base_dir":"/absolute/project"}` to `kritic config-critic review --request /absolute/request.json` or via `--request -`. Source-only review returns its own status and a `source_snapshot_sha256` for producer binding. Parity remains `unknown` until both artifacts are supplied.

Signals match individual source lines. They expose candidates for review, with coverage limited to the named files and patterns. For example, an independently named variable with the number `0` has its own meaning. Do not scan bare values or exclude a site based on a value alone. For broad projects, review the coverage before using the resulting parity for a decision. Policies with missing or ambiguous source locations, uncovered defaults/overrides, or unclassified signals cannot produce a parity match.

## Producer evidence and paired review

Provide a comparison envelope alongside `base_dir`. The envelope has `id`, `context_sha256`, and `left` and `right` run pins. Record the expected run ID, full immutable source revision and executable SHA-256 for each role from the launcher. Bind the shared context digest to the real fixture and dataset hashes, mode, phase, time window, seeds and other relevant inputs. Keep the comparison request separate from the producer files, and compute each producer file’s SHA-256 after the run. A run pin supplies that `artifact.path` and `artifact.sha256` together with the independent expected identity.

Emit each artifact from the actual typed loader and consumer boundary. Include the comparison ID, role, context digest, source snapshot digest, run/build/revision identity and version. Record each effective value, the sources considered in precedence order (begin with `default`, then present overrides), selected source, resolved location and any error fallback. At each declared boundary record the value actually received, its semantic ID and unit, and its source location. Bind the observations to the same invocation. Preserve the immutable artifact locally and rerun the producers if any pinned inputs change.

The critic rejects hash and identity drift, missing declarations, malformed data, error fallbacks, disallowed precedence and uncovered consumers. A known unit, semantic, value or consumption mismatch yields `mismatch`; incomplete evidence yields `unknown` unless a mismatch is already known. An audited `match` applies to the declared keys and consumers. The critic checks the supplied identities and binds the observations to the audited source snapshot. It relies on trusted launcher and producer instrumentation to establish how those observations were collected. `approval` remains `null`.

Keep secrets out of policy metadata, anchors and producer artifacts. The report omits the reported configuration values. The MCP tool returns ten findings at most and the `full_result` path to a complete local report. The CLI prints the complete report and exits nonzero for an unresolved source audit or an incomplete or different requested pair.

For MCP, pass `{"schema":true}` to inspect the schemas or pass `{"request":{...}}` with the same review request as the CLI.

`kritic config-critic native` shows allowlisted Kritic startup fields captured by `Config::load`, including their selected source and any rejected override. It covers `kev.laya_port` and `vision.externally_managed` and does not assert downstream consumption or comparator parity.
