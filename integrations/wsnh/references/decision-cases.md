# Decision cases and optional scoring

Read when calibrating a WSNH plan or resolving a disputed choice. These cases illustrate decisions, not additional mandatory stages.

## Optional score

Compare feasible approaches to the same task against the same unchanged baseline. Record the concrete change behind each applicable term; do not double-count the same benefit or count unchanged infrastructure as new reuse.

| Change from baseline | Weight |
| --- | ---: |
| Reuse an existing library | +8 |
| Reuse internal code | +6 |
| Delete unnecessary code | +5 |
| Reduce scope while satisfying the outcome | +4 |
| Reuse test infrastructure | +3 |
| Introduce a dependency | -2 |
| Introduce an abstraction | -3 |
| Introduce a subsystem | -4 |
| Build from scratch | -5 |

Correctness, user scope, authorization, and validation override every score. A library can earn reuse credit and incur dependency cost, but compatibility and maintenance still require judgment. These weights are an optional comparison aid, not measured productivity, token estimates, or acceptance criteria.

## Eight application checks

1. **Proportional small edit.** A label correction has an identified string owner and one rendered surface. State the intended label, inspect its direct caller and affected documentation, plan one valid change, and inspect the result. Three written framings and a graph add little unless uncertainty emerges.
2. **Helper reuse.** Two call sites need normalization already handled by an internal helper. Inspect its behavior and contracts, reuse it if satisfactory, and run impacted cases. Stop the reuse search there; a new package or generic framework needs an unmet requirement.
3. **Stale test.** A test conflicts with a documented current requirement. Verify its authority and the production contract before editing either side. Update the stale expectation if warranted, retaining coverage for required behavior; do not merely make the failure disappear.
4. **Missing executable.** A preferred command is unavailable. Identify the capability and diagnose installation, configuration, or host restrictions. Compare an existing equivalent API, another installed provider, or a justified installation within authorization. Validate against the original outcome; tool availability alone proves little.
5. **Permission stop.** A provider requires crossing a denied boundary. Preserve evidence, complete independent authorized work, and report the unmet outcome and needed authorization. Another transport or credential cannot turn denial into permission.
6. **Reproducible cases and exact fixtures.** Extend an existing seeded builder for generated edge cases and record a failing seed. Keep captured protocol payloads or exact historical regressions unchanged where their bytes matter. Add a fixed fixture only with a concrete reason and clear ownership; neither generation nor literal fixtures are universal rules.
7. **Justified graph expansion.** A serializer edit unexpectedly affects a consumer. Name the question: which consumer relies on the changed field contract? Add its direct usage, related configuration, and relevant test to the local graph. Expand again only for a remaining contract question; unknown edges do not justify indiscriminate indexing.
8. **Correctness beats score.** A library scores better but fails a required protocol invariant or license constraint. Reject it with evidence. A narrow new implementation can be correct despite a lower score; record the invariant, bounded impact, and validating check rather than tuning the score to favor it.
