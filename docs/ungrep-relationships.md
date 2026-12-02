# Evidence-backed compartment relationships

`kritic ungrep --base-dir <repo> relationships --request <request.json>` runs one
bounded, read-only query against the current source-verified repository mind.
Run normal Ungrep analysis with its real WSNH/Researcher prerequisites first.
The CLI prints compact JSON; its request base_dir, when supplied, must match
--base-dir exactly. Unknown fields fail.

```json
{
  "operation": "neighbors",
  "seed": { "kind": "file", "path": "src/domain.rs" },
  "direction": "both",
  "kinds": ["call", "import"],
  "max_depth": 1,
  "max_fanout": 8,
  "max_nodes": 32,
  "max_edges": 64,
  "max_evidence": 64,
  "max_examined": 1024,
  "max_bytes": 8000
}
```

Seeds are exact compartment IDs (`kind: compartment, id`), unique architecture
file membership (`kind: file, path`), exact lexical symbols (`kind: symbol,
file, name`), or observation/finding IDs (`kind: evidence, id`, for explain).
Equal short names in different files never join. Names and lexical closure/local
binding identities come from canonical observations; source/target resolution is
shared with trace. Coding and documentation style memberships do not create
architecture adjacency. Ambiguous membership is reported; file/symbol selection
fails instead of choosing a compartment. No name-based resource alias inference.

- `neighbors` walks outgoing/incoming/both compartment relationships. Same
  compartment sites are retained by exact symbol queries, and excluded by
  compartment/file neighborhood queries.
- `dependents` defaults to incoming call/import sites. It describes static
  dependencies, without implying runtime execution order. Explicit kinds and
  direction override the defaults.
- `sharedstate` requires an exact resolved file/symbol and returns its matching
  state/local read/write access sites. It never creates all reader/writer pairs.
  The extractor may identify the declared owner type rather than an individual
  field; these results do not establish shared instance, field alias, concurrency
  or runtime state ownership. Accepted resource aliases are explicitly unsupported.
- `boundaryviolations` returns existing configured violations and baseline
  anomalies incident to the seed compartment, with their existing kind/category
  and evidence. An ordinary discovered boundary is not a violation. This is a
  direct seed query; it does not walk neighboring compartments.
- `explain` returns an existing site's canonical observation/hash/location,
  endpoint status, boundary ID, target hash and separate belief references, or
  an existing finding with its evidence. It generates no causal narrative.

`compartments` optionally restricts results to exact allowed IDs; cross-scope
sites are omitted with explicit truncation. Querying never activates source or
beliefs in discovered neighbors. Activation remains a separate explicit action.
Exact-symbol queries inspect that symbol's incident sites; compartment/file
queries perform bounded breadth-first compartment expansion. For sharedstate,
matching target identity controls retrieval regardless of direction.

Bounds are depth 0..4, fanout 1..32, nodes 1..64, edges/evidence 1..128,
examined 1..4096, bytes 2000..16000. Defaults appear above. Candidate examination
is bounded even at a hub, not just returned edges. Cycles use visited IDs;
ordering is deterministic. A depth boundary is conservative, not proof another
hop exists. Byte omission is explicit; an individual evidence-backed record or
finding that cannot fit fails with a budget error. Finding evidence is atomic.
Filters or limits do not prove absence outside the examined scope. Coverage
counts include unsupported, unresolved and ambiguous observations, conditional
and test sites; conditional/test observations never become dependency facts.

The Rust API is `kritic::ungrep::relationships::{execute, Request,
VerifiedSnapshot}`. `VerifiedSnapshot::open(base_dir)` verifies current source
inventory, provenance, config and model, and loads or builds the matching index
once. Call `snapshot.query(&request)` for repeated read-only steps within that
invocation. The model/index remain immutable and represent the state as of open.
Drop the handle after writes; open a new one before dependent work. This API
provides no watcher or freshness guarantee across arbitrary requests or source
mutations. Existing trace traversal behavior is unchanged.

Snapshots publish `relationship-index.json` beside model.json through the
existing staged directory and current.json pointer. The pointer binds the exact
index SHA-256; the index binds semantics revision, complete serialized model,
snapshot and mind sequence. Model bytes cover config/catalog, memberships,
source inventory and extractor/analysis revision. Corrupt, missing promised,
wrong-model or unbound present indexes fail closed. Genuine older snapshots
without any index use an ephemeral full build and remain readable without
rewriting history or introducing a second mutable pointer.

Unchanged source shards can be reused only when their source observations,
referenced target hashes, compartment membership, configuration/catalog,
resolver semantics and boundary bindings match. Deleted shards disappear;
changed targets invalidate referrers. Membership/config/boundary changes may
conservatively rebuild all shards. Full and incremental results share the same
canonical sorted adjacency. Unsupported memory associations, episodic records
and semantic subtype classification remain separate future adapters. The
index adds no model-authored facts, probability or independent knowledge store.
The corruption checks assume `current.json` and the snapshot directory are
trusted local metadata. They detect mismatched generations and bytes; they do
not authenticate against a malicious local writer that rewrites both the index
and its pointer hash. Such a coordinated rewrite can forge relationship sites
or violate internal adjacency invariants and trigger a panic. Adversarial snapshot
validation or an independently trusted integrity root is outside this feature's
contract. The derived index is not an independent source of truth.
