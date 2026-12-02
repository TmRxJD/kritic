# Critic request runtime

`critic_score` starts one request clock before metadata hashing. Its absolute deadline covers
executable identification, backend selection, in-process GPU queueing, cross-process
lease acquisition, GPU preparation, Git/file loading, unit scoring and completeness.
The scoring functions receive that context; they do not restart the request budget.
Individual HTTP and GPU resource limits may fail earlier, but cannot extend it.

Progress events, `result.request` and the retained audit request snapshot carry the same request ID, measured phase,
elapsed milliseconds, completed unit count and optional total. The total is null
until units have been prepared. A truncated unit split increases the total. The
completeness phase retains the final N/N unit count, rather than implying that no
units ran. Preparation errors keep their actual phase and unknown total.

Incomplete results retain diagnostic `completed_units` and `chunks_scored`. Their
aggregate scores and approval remain null and `kev_ok` remains false. Partial
verdicts are not a completed review. Normal results still use the existing
calibration and aggregation rules.

Request metadata records the selected input branch, path count, length-prefixed
path-list hash, optional base-directory hash and input byte lengths. It does not
retain the task, diff, artifact or original paths. Progress events omit unit paths.
Diagnostic verdict locations still identify the reviewed code as in normal critic
results. Executable identification records the package version and SHA-256 of the
observed executable file, cached per process. Source revision is explicitly unknown:
the current repository HEAD does not prove what source built the running binary.
This is diagnostic identity, not an attestation of loaded-image bytes or deployment.

The critic refuses a failed GPU lease before unloading or inference. CPU and cloud
work do not unload the vision GPU. Other tools' admission contracts are unchanged.
An explicit supplied diff bypasses both Git commands. When Git is needed, the same
path list constrains `diff HEAD` and `ls-files --others --exclude-standard`.

Owned Git children are hidden, use kill-on-drop as a fallback, and are explicitly
killed on deadline. The request attempts to reap the direct child for up to 250ms
after the work deadline and reports whether exit was confirmed. That cleanup grace
does not allow more scoring. Descendant cancellation remains unknown; no shared
service or unrelated process is killed. Dropping HTTP work likewise does not prove
that a remote inference stopped.

Metadata hashing, filesystem path resolution, reads, executable hashing and in-memory preparation
remain synchronous. Each guarded loader checks the same deadline before and after
the operation. If it returns late, the result reports a measured blocking overrun
and explicitly says it was not cancelled. Such a call may return after its budget;
the implementation does not promise preemptive filesystem cancellation.

Offline regressions in `tests/critic_request.rs` exercise metadata and completeness
synchronous overruns, audit redaction/retention, preparation stalls,
0/N and 1/N scoring stalls, N/N completeness stalls in both modes, clock sharing,
metadata redaction, executable provenance gaps, supplied-diff bypass, both Git
path scopes, direct-child kill/reap and blocking-loader overrun. The server unit
regression forces a lease filesystem error before any model work. These tests use
mock decisions and task-owned local fixtures; they establish neither deployed
source parity nor resolution of a live model's timeout.
