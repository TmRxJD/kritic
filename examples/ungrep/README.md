# Ungrep example

## Installation

### Installing with Cargo

Run `cargo test --manifest-path examples/ungrep/Cargo.toml` from the Kritic root.

### Inspecting the baseline

Run `kritic ungrep --base-dir examples/ungrep --full` to form source-backed beliefs.

### Challenging ownership

In a separate persistent copy, replace `src/inventory_ui.rs` with
`changes/inventory_ui.rs`, rerun tests, then rerun Ungrep. The tests still pass;
new UI writes, persistence calls and domain calculation challenge the baseline.

### Reviewing continuity

Run `kritic ungrep --base-dir examples/ungrep continuity --path README.md --line 9 --before 0 --after 100 --proposal '## Another option'`.
The supplied insertion conflicts with repeated nearby H3 conventions.

### Activating a compartment

Run `kritic ungrep --base-dir examples/ungrep activate --compartment inventory`.
This reconstructs repository knowledge without conversation history.
