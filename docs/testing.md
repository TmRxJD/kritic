# Test fixture placement

Retained companions, Ungrep continuity and Ungrep trace unit fixtures use the
single test-only `crate::test_support::fixture_root(suite)` API. Set
`KRITIC_TEST_ROOT` to an admitted absolute directory before launching Cargo.
Each suite retains its existing directory name and unique `case-` directories.
Without an override the helper uses `std::env::temp_dir()` on every platform;
empty or relative explicit roots fail instead of silently selecting a fallback.
No test helper grants storage admission or cleanup authority.

For a complete workspace run, choose one admitted root and map the process
workspace to it before launch. In Git Bash, with `root` set to the approved
absolute Windows path (for example `D:/.../admitted-test-fixtures`):

```bash
export KRITIC_TEST_ROOT="$root"
export TMP="$root" TEMP="$root" TMPDIR="$root"
export KRITIC_TEST_SCRATCH="$root"
export KRITIC_CONTINUITY_TEST_ROOT="$root"
export KEV_TOOLS_TEST_ROOT="$root"
cargo test --offline --workspace
```

The last three variables preserve existing suite overrides; they introduce no
new per-suite selectors. Generic `tempfile` fixtures use the process temporary
root. An explicit suite override can still intentionally select another admitted
root. Choose a nonignored root **outside any ancestor Git repository**. Manifest
walk fixtures assert this prerequisite: `git -C "$root" rev-parse --show-toplevel`
must fail. Otherwise Git discovery can silently replace non-Git recursive
discovery. Pipeline cases now also use `KRITIC_TEST_ROOT` (or system temp), with
unique retained directories. A phase2 test still creates a temporary fixture
inside the checkout; include it in the run's allocation. Python
companion tests accept the existing `KRITIC_TEST_PYTHON` interpreter selection.

Inspect free space, shared Cargo target configuration and memory reserve before
running; record retained paths and raw results. Existing legacy B-drive fixtures
remain protected. This contract neither migrates nor deletes them and does not
weaken existing test oracles or change production placement behavior. It adds
explicit fixture boundary checks.

`tests/support/mod.rs` is the shared test-only protocol builder, included by
integration harnesses and `src/test_support.rs` under `cfg(test)`. It copies the
actual standalone companion, validator and schema, pins their exact bytes, and
labels synthetic WSNH/Researcher authority explicitly. It resolves an actual
Python executable; set `KRITIC_TEST_PYTHON` when needed. Research plans pin the
current config and complete declared source inventory and pass the real validator.
Negative tests start from this healthy fixture and deliberately invalidate only
the precondition they assert. Trace provenance rejection and stale analysis
rejection use separate fixtures; refreshing research does not regenerate the
intentionally stale model. CLI and MCP feature fixtures initialize this home
before exercising downstream feature diagnostics.
