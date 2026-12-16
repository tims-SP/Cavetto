# Development workflows

> **Status:** Current engineering navigation guide; feature/contract status comes from the catalog.

This is a discovery map for engineering work, not a second feature catalog or a mandatory sequence. Use the current catalog, source and target capabilities to confirm support. External tools are welcome when useful; acceptance of a Cavetto feature still requires evidence from that feature.

| Problem or opportunity | Useful capability and entry point |
|---|---|
| Target OS unavailable, unknown runner environment, expensive repeated CI failures | Interactive Runner SSH: [runbook](SSH_DEBUG_GUIDE.md), [workflow](../.github/workflows/ssh-debug.yml), FTR-IFC-005. Choose the minimal prep mode; retain the live environment and run focused commands. |
| Need to build/run a particular target or inspect a failing job | [Acceptance](ACCEPTANCE.md), [runtime matrix](../.github/workflows/cavetto-cross-platform-runtime.yml), [performance workflow](../.github/workflows/cavetto-performance-suite.yml). Inspect job/step logs and actual source before rerunning. |
| UI element, layout, hit test, event or state is wrong | [Iterative testing and debugging](ITERATIVE_TESTING_AND_DEBUGGING.md), [CLI ergonomics](DEVTOOLS_CLI_ERGONOMICS_LOG.md), [Host contract](FRAMEWORK_HOST_CONTRACT.md). Use `cavetto-dev --help`, current target capabilities and live observations. FTR-IFC-002, FTR-DEV-002/003/004. |
| Need to inspect or change runtime state, dynamic code, dependencies, or update an app | [Live development](LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md), [remote debugging](REMOTE_DEBUGGING_DESIGN.md). FTR-DEV-005/009/010. |
| A long test fails, hangs, or cannot be reproduced | [Debug-first standard](DEBUG_FIRST_TESTING_STANDARD.md), [recording and replay](DETERMINISTIC_RECORDING_AND_TIME_TRAVEL_DESIGN.md), [evidence model](PERSISTENT_EVIDENCE_STORE_DESIGN.md). Preserve first failure evidence, narrow the execution, then promote a durable regression. |
| Need to discover timing, load, compound faults or coverage gaps | [Generative testing](TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md), [runtime evidence](RUNTIME_EVIDENCE_EVENT_CATALOG.md), [benchmark acceptance](ACCEPTANCE.md). Choose real versus virtual time and the correct measured layer. |
| Need reliable screenshots, geometry or animation comparison | [Visual regression contract](product/features/FTR-TST-009-visual-regression-testing.md), [Motion design](MOTION_RUNTIME_AND_DEVTOOLS_DESIGN.md). FTR-TST-009, FTR-TST-006. |
| New design or changed interface | [Product guide](product/README.md), `python3 tools/docs_catalog.py --context ID` and `--impact ID`. Review direct dependencies/consumers and actual code, not every document. |

## Short feedback loops

A normal CI run is useful for clean independent verification. When a target-specific failure is not reproducible locally, or each trial incurs substantial setup, consider the interactive runner early. Reuse the same checkout, caches and process where appropriate; check the exact revision and environment. Follow the SSH runbook for credentials and cleanup. When access is unavailable, report the blocker and use a suitable alternative; do not pretend remote execution succeeded.

For live application diagnosis, begin with the smallest observation or intervention that can distinguish plausible causes. A direct diagnostic invocation can be useful without proving real input. A persistent live session, bounded queries, selective tracing, focused tests and replay can replace repeated full journeys. Use the source-controlled regression only after the failure is understood, and independently verify the actual target boundary.

## Improve the working environment

A missing observation, expensive repetitive command, opaque error, or unreliable workflow is useful engineering feedback. Consider combining tools, adding a focused diagnostic, improving an existing command, automating a repeated step, or using a mature external tool. Prefer the change with actual benefit to the current task and reasonable maintenance cost. Prove the improvement by using it on the problem; avoid unrelated refactoring. A demonstrated reusable method belongs in its tool, test or runbook, with a discovery link here only if the existing entry does not already cover it.

Current implementation order for DevTools is in [the unified roadmap](DEVTOOLS_IMPLEMENTATION_PLAN.md); this guide does not schedule work or change feature status.
