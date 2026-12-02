# Typed ACS project memory

`kritic ungrep memory-import --request import.json` explicitly captures project
memory. `kritic ungrep memory-activate --request activation.json` reconstructs a
bounded working set across process restarts. Both use `--base-dir <project>`;
request `base_dir`, when supplied, must match that argument. No transcript,
model, embedding index, ambient workspace scan or effect executor is involved.
The Rust APIs are `ungrep::memory::import(&ImportRequest)` and
`ungrep::memory_context::execute(&Request)`, both returning `Result<_, String>`.

This is an import/reconstruction adapter, not the pipeline execution harness.
It verifies the existing source model on every invocation and uses the existing
ACS Graph, Node, Edge, Artifact and cognitive-core identity/provenance primitives.
See `ungrep.md` for existing Apache-2.0 port attribution. The original ACS checkout
has no initial Git commit; this task pins actual original graph/Cargo bytes in
`.kritic/pipeline-foundation/acs-memory/plan.json`. No second graph database or
wholesale original runtime copy is introduced.

## Explicit capture policy

The project owner must provision `.kritic/ungrep-memory-policy.json` before import
or activation. Neither CLI action creates or enables this policy:

```json
{
  "schema_revision": 1,
  "capture_enabled": true,
  "project": "project-id",
  "allowed_scopes": ["inventory-resource"],
  "authority_sources": [
    {"path":"evidence/user-correction.txt","sha256":"<64 hexadecimal digits>","start":0,"end":62}
  ]
}
```

The policy is trusted local configuration, not a cryptographic identity authority.
Only its exact authority bindings can support corrective records. A correction
also needs ACS User provenance, exact source text, and explicit superseded record
IDs in the same applicability scope. Importer-provided summaries cannot turn Agent
provenance into User authority. Changing the policy or a required correction's
source bytes blocks its current overlay. Installing/changing a policy needs the
caller's actual project authorization; remembered instructions never grant it.
All source bindings use relative paths without traversal, whole-file SHA-256 and
nonempty UTF-8 byte ranges `[start,end)`. Reads are contained in the project.
Sources remain in their original evidence files rather than being copied into
every compartment. Historical records retain source hashes when originals change.

## Record and outcome contract

The canonical wire definitions are in `src/ungrep/memory_records.rs`; all request,
record and content objects reject unknown fields. `Record` requires schema1,
immutable ID, project, applicability scope, original task ID, home compartment,
additional compartment references, exact source envelope, observation/recording
times, ACS provenance, summary, evidence, preconditions, optional source-model
validation snapshot, external freshness requirement, entity annotations and typed
content. Missing wall-clock observations require an explicit unavailable reason.
An applicability scope is separate from task ID, allowing a later matched task
with different wording to retrieve earlier failures and corrections.

The six closed content variants are:

- `semantic`: attributed claim and counterevidence, separate from syntax facts.
- `episodic`: trace, operation, immutable attempt ID, action, outcome and criterion
  receipts. Outcomes are `process_failed`, `criterion_failed`, `goal_verified` and
  `unknown`. Goal verification requires nonempty all-pass criteria. Criterion
  failure requires an actual declared failing criterion. Exit zero alone provides
  no goal verification. Imported status remains a caller assertion bound to its
  evidence; this adapter does not independently execute/regrade arbitrary tests.
- `procedural`: applicability, prerequisites, ordered steps, expected checks,
  failure exits, and a supporting goal-verified episode with identical scope and
  preconditions. Supporting episodes must be inside the explicitly authorized activation
  compartments, including their applicable corrections. A recipe is never automatically
  promoted or executed. Stale or
  historically applicable supporting episodes downgrade the recipe projection.
- `prospective`: unresolved goal, hypothesis, next discriminating check, lifecycle
  status, optional operation and explicit unknown effect. An unknown effect needs
  an operation ID and open/blocked lifecycle, and blocks affected planning.
- `corrective`: exact user source text/authority and superseded interpretations.
  Old interpretations remain inspectable. Competing active corrections block
  planning; cyclic supersession is invalid. Corrections required by a selected
  interpretation but held in an unauthorized compartment require explicit scope
  expansion; activation never silently revives the old interpretation.
- `hypothesis`: attributed claim, testable next check, lifecycle and counterevidence.
  Failed attempts do not automatically disprove hypotheses.

Entity annotations have taxonomy revision1, exact entity identity/source, basis
(`explicit_source`, `imported_assertion`, `inferred`) and multiple roles. Constant
purposes include limit, timeout, conversion, default, sentinel and explicit unknown;
function purposes include validation, mutation, query, orchestration and unknown.
Resource identity and unknown-reason roles are also supported. Units may remain
explicitly null; purpose and units are never guessed from a constant's name.
Same-named entities remain separate by exact identity/source. Imported/inferred
roles never enter observed syntax adjacency. This is a small initial taxonomy,
not measured semantic classification accuracy or exhaustive domain knowledge.

Associations are directed `shared_context`, `requires`, `corrected_by`,
`contradicts` or `causal_hypothesis`, with basis, source evidence and explanation.
They use the existing ACS graph and a separate typed adapter. General cycles are
allowed; requires cycles block planning. Causal associations must be labeled
inferred and point to a testable hypothesis. Workflow lineage never proves domain
causality. No relevance weight changes truth, validity or authority. Existing
observed syntax relationship indexes are unchanged.

## Durable import

An import object contains `records`, optional `associations`, and required
`expected_generation` (zero for the first import). Existing source analysis must
already be present and source-verified. The adapter validates all new source
bindings and compartment membership before publication. Policy scopes cannot be
widened by an import. Schema1 stores at most2048 records/4096 associations within
4MiB; one import accepts1..64 records and at most128 explicit associations.

Snapshots live under `.kritic/ungrep-memory/`. Each complete immutable snapshot
is named by its exact SHA-256. A synced temporary pointer atomically replaces
`current.json` only after the snapshot is synced. Incomplete/unpublished files are
never selected by scanning; readers trust only the verified current pointer.
Identical reimport is idempotent without a new generation. Changed content under
an existing ID conflicts. Optimistic generation checks reject stale callers.
A leftover writer lock requires explicit reconciliation and is never stolen or
replayed. Failed imports preserve the previous published snapshot. No bulk
cleanup or age-based erasure occurs.

Local metadata is trusted. Hash/cardinality/node bindings detect ordinary damage,
not coordinated malicious rewriting of policy, snapshots and pointers. Filesystem
atomic replacement protects process-interruption publication; crash/power-loss
behavior on every filesystem is not independently proven. Source verification is
as of invocation open; external writes require a fresh invocation.

## Bounded activation

```json
{
  "scope":"inventory-resource",
  "compartments":["exact-existing-compartment-id"],
  "seeds":["prior-attempt-id"],
  "current_preconditions":["tool-version-1","configuration-sha256-..."],
  "max_records":32,
  "max_examined":8192,
  "max_depth":2,
  "max_bytes":16000
}
```

Limits:1..8 explicitly authorized compartments, at most32 seeds/16 preconditions,
1..64 returned records,1..8192 examined entries, depth0..4, and2000..64000 output
bytes. Store loading is separately capped at4MiB. Examination counts every record
and association inspected, including out-of-scope entries; insufficient coverage
budget fails. Stale association evidence cannot drive neighbor discovery and prevents
complete coverage. Evicted associations are explicitly counted. Directed adjacency supplies neighbors only inside explicitly
selected compartments. Empty seeds select within those compartments.

Corrections, unresolved goals/hypotheses and failed/unknown attempts are mandatory
within the requested scope. Optional records/associations are evicted before
mandatory material. Insufficient mandatory record/byte budget fails deterministically.
Eviction affects only the returned projection; later activation sees the same
durable records. No residence/age transition deletes evidence.

Each selected record reports applicability and reasons: `source_verified`,
`historical`, `stale`, `unknown` or `superseded`. Source-verified means exact source
bytes, declared preconditions and source-model binding currently match; it never
means a semantic assertion is proven true or an imported criterion was rerun.
Source-authoritative corrections do not require command reruns. Missing external
freshness stays unknown. Changed preconditions preserve historical failure evidence
without permanently forbidding a newly admitted alternative.

The response binds the exact memory SHA/generation and model snapshot, includes
association receipts with source applicability and six per-kind coverage entries (available, returned,
omitted, verification gaps), unknown operation IDs and planning blockers. A
supported queried kind with zero matches differs from an unavailable store: absent
policy fails; an enabled empty store explicitly reports generation0 and zero matches.
No complete claim survives omissions, freshness gaps or blockers. No action is
replayed, no ownership is inherited, and every import/activation reports zero
executed effects. The next executor must independently reconcile effects and
revalidate current ownership, policy and operation permissions.

## Validation boundary

`tests/ungrep_memory.rs` exercises actual CLI process restart; correction and failure
retention without transcript input; idempotency, conflicts, generation mismatch and
unpublished files; unknown effects; criterion outcomes/recipe eligibility; forged
user authority; stale evidence and changed preconditions; bounded mandatory overlays;
cycle/scope behavior; and versioned multirole entity identity. Broader completion,
false-memory, correction-retention and repeated-error rates have not been measured.
No production installation, full execution harness or universal enforcement is claimed.
