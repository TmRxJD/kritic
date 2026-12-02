---
name: wsnh
description: Reduce wasted implementation work by resolving uncertainty, narrowing scope, reusing existing capabilities, and validating assumptions before edits. Use when planning or carrying out changes, especially across files, with disputed tests, or when a chosen method is blocked. Scale the process to the task; ordinary Q&A does not need it.
---

# WSNH

Reduce uncertainty before reducing errors. Reduce scope before adding code. Reuse before implementing. Validate assumptions before fixing failures. Solve for capability rather than tooling. Optimize for future work eliminated.

## Frame the outcome

Identify the user's observable outcome, constraints, and material uncertainties. Preserve the original request as authority; supplementary plans retain its corrections and limits.

For a small, clear edit, use brief gates in the working plan. For uncertain, multi-file, or blocked work, write three distinct framings: the user's outcome, the likely underlying contract or cause, and a narrower or alternative way to supply the capability. Compare their evidence before choosing. Keep a written local dependency graph in permanent project storage: candidate or changed files, direct dependencies, and impacted tests, configuration, and documentation. Include source locations and unresolved edges. Expand only for a named question the current evidence cannot answer; avoid indiscriminate repository-wide search or indexing.

## Decide before editing

Establish the requirement, existing ownership pattern, dependency contracts, and measurable validation. Before editing, identify the likely affected behaviors and contracts and their required checks as the regression impact set, even for a small task. Treat tests, fixtures, mocks, snapshots, seed data, and documentation examples as hypotheses about intended behavior. Check disputed assumptions against current requirements and authoritative evidence; neither production code nor a test wins automatically.

Search for reuse in this order: internal implementation, existing library, fork, port, adaptation, then a new implementation. Stop at the first satisfactory option. Assess compatibility, security, maintenance, license, and performance as relevant. Record why passed-over options fail the requirement.

Write a brief commit plan before coding, even for a small task. Aim for independently understandable, valid commits; separate implementation, tests, refactoring, and cleanup when each forms a coherent valid change. Keep a failing regression with its fix when splitting would leave an invalid commit. A plan grants no commit permission; honor session authorization and no-commit constraints.

## Interaction-first audits

For audits or parity work across many inputs or mechanics that share a scene or runtime, qualify their interactions before tuning isolated cases. Freeze an identifiable source/input/environment snapshot, including relevant dirty state, effective configuration, seeds and clocks. Build a grouped structural coverage ledger from deterministic extraction first: input families, shared producers/consumers and dependencies, source locators, observed coverage, unknowns and unsupported cases. A per-input checklist alone is insufficient.

Map and verify shared initialization, scene lifecycle, RNG consumption, clocks, cache refresh/invalidation, state ownership and update order before interpreting individual discrepancies as tuning errors. Prioritize cross-input patterns that implicate one of these contracts; several individually decoded mechanics do not establish that the scene composes them correctly. Use bounded batched Kev classification when available and applicable to prioritize extracted evidence; keep evidence-linked confidence separate from extraction completeness and empirical correctness. Model scores establish none of these and never replace interaction tests.

After a shared-contract edit, invalidate only dependent ledger entries and observations. Reuse unchanged evidence instead of restarting the census. Run fresh paired end-to-end regression with matched effective inputs and environment against the reference and changed implementation; retain results and failing cases, including affected input groups and previously passing interactions. Preserve unresolved cross-input patterns, dependencies, snapshot identity and next discriminating check in permanent project evidence across task/session boundaries. If the reference or checks are unavailable, leave qualification explicitly incomplete.

## Execute against evidence

For each investigation batch, name the next decision and the evidence needed. Reassess the framing after repeated attempts produce no useful evidence; repeat a failed method only with a changed premise.

If a method is blocked, identify the required capability, diagnose the cause, and compare feasible authorized providers. A missing executable does not establish an impossible objective. An alternative must satisfy the relevant contracts and validation; never bypass a permission boundary. Report unresolved user outcomes as incomplete.

Use the impact set to select likely behavior checks. Prefer existing test infrastructure and reproducible seeded builders for new generated cases. Record failing seeds. Preserve exact real-world, regression, and protocol fixtures when their exact content matters. Justify new fixed fixtures and make their ownership clear.

## Close the task

Check that requirements and selected checks are satisfied; resolve blockers or explicitly document unmet work as incomplete. Review reuse choices and the impact set, reconcile the commit plan with the actual diff, and justify broad changes, new complexity, and new fixtures. Update affected documentation when needed. Keep useful graphs and evidence in permanent project storage. Harvest only reusable patterns supported by the work; do not write assistant memory without an explicit user request.

Report results, actual checks, exact failures, skipped work, and next steps concisely. Distinguish deterministic validation from advisory judgment. Never invent token savings or usage figures.

Read [decision cases](references/decision-cases.md) for optional scoring or a concrete application check. Scoring is advisory and unnecessary for ordinary tasks.
