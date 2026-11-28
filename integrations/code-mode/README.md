# Native execution funnels

This integration is opt-in. Keep existing permission, coordination, update and
message hooks installed. A Code Mode envelope does not approve its child calls.

## Hermes

Requires native `execute_code`, request middleware and
`tools.file_tools_read_tracking.is_programmatic_read`. Install `hermes_plugin.py`
as `plugins/kritic-code-mode/__init__.py`, add the supplied manifest and an explicit
`policy.json` containing `{"enabled":true}`. Add the plugin name to the existing
`plugins.enabled` list. Enable the executor **additively** with
`hermes tools enable code_execution --platform cli`.

The middleware exposes `execute_code` and explicit control-plane tools to the
frontier model while retaining the internal registry for the native Python
`hermes_tools` bridge. The pre-tool hook rejects direct data-plane calls. Inner
calls are recognized from the runtime's native programmatic-dispatch context,
not a model-supplied argument. Their ordinary hooks still run under the original
session/turn identity. Both local and remote native dispatch set this marker.
This is an execution-policy adapter, not a security sandbox for arbitrary Python.

Discovery, user questions and restricted coordination recovery remain reachable.
If the executor is missing, no data-plane schemas are re-exposed. Setup is the
operator's responsibility; do not disable permission hooks to recover it.

## Codex

Use supported native host Code Mode. In the locally tested bundled client
`0.171.0-alpha.13.2`, `[features] code_mode=true` plus `code_mode_only=true`
and `code_mode_only_strict_3p_tools=true`
reduced the offline mock-provider tool surface from direct command tools plus
`exec`/`wait` to `exec`/`wait` and native control tools. These switches are
reported by that client as **under development**; verify your own client before
enabling them. Stable host execution flags alone do not force batching.

This test inspected a real client request without calling a cloud model. It does
not prove a running desktop conversation hot-reloaded new configuration. Native
control/provider tools may remain outside the wrapper. Kritic cannot rewrite the
host's implementation or guarantee interception of unsupported native events.

## Claude and other clients

The router's PreToolUse matcher covers all native events (`.*`), including built-in
tools, rather than only MCP/Bash names. It logs compact tool identities and keeps
existing routing checks. Hosts still control which events they emit. Use native
programmatic tool calling where the actual client supports it, or Kritic's
portable command batch for local commands. Do not confuse Anthropic's server-side
API code-execution tool with a verified switch in a particular Claude Code build.
An arbitrary third-party MCP call cannot be magically executed by `cli_run`.

No adapter promises that every individual call must contain several operations.
Dependent operations loop inside execution; an irreducible single operation and
control-plane actions remain valid. Do not add unrelated calls merely to meet a
batch count. Compare real task evidence and model turns after adoption.
