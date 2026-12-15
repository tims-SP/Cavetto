# Cavetto — Agent Guide

## Project direction

Cavetto is a lightweight, extensible application environment spanning Windows, Linux, macOS, Android, iOS and Web. It aims to lower the cost of creating, delivering and evolving Cavetto applications, including reusable application surfaces and user-customizable shells. Its value is what users and developers can accomplish with it: applications that are economical to run, easy to develop and distribute, composable, and able to use meaningful native platform capabilities.

- **Runtime and portability:** share the parts that genuinely share semantics across platforms, without reducing native capabilities to the lowest common denominator or paying unnecessary runtime costs. The current stack is a means to this goal, not the goal itself. GPUI is the current UI backend; [UI backend architecture](docs/UI_BACKEND_ARCHITECTURE.md) defines the long-term extension boundary, not a mandate to implement another backend.
- **Graphics and UI backend evolution:** follow unified drawing semantics, shared computation, native rendering, backend autonomy and pluggable evolution. Let each backend reuse its own mature computation, rendering, caching and resource management rather than forcing identical internal algorithms/data structures or treating GPUI as the sole computation provider or rendering standard. Allow bidirectional on-demand exchange of computation results and resource references between shared computation and backends only where official public APIs allow and yield real benefit. Strictly forbid modifying, forking or maintaining forks of third-party engines, relying on private APIs or introducing intrusive patches—build all adaptation and optimization on official public APIs within Cavetto's own boundary, favoring public API composition, non-intrusive extension and graceful degradation over patching engines. Decide by real functionality, performance, stability, cross-platform compatibility and long-term maintenance cost (Open–Closed + minimal sufficient implementation), not theoretical zero-copy or local micro-optimizations.
- **Application ecosystem:** enable users to choose, organize, personalize and combine applications and reusable resources, services and surfaces. Separate host capabilities from application-owned behavior; the default visual style is not a limit on the rendering engine or third-party creativity.
- **Agent-first development:** make application behavior, state, interaction, errors and performance observable, controllable and verifiable. The development tools are both a product and the tools we use to build Cavetto.
- **Engineering economics:** favor a correct, useful result, short feedback loops, low runtime and maintenance cost, and meaningful future evolution. Choose trade-offs appropriate to the problem, not a fixed global ranking.

For JavaScript engine work, use the accepted [SpiderMonkey target architecture](docs/SPIDERMONKEY_RUNTIME_DESIGN.md) and [migration gates](docs/SPIDERMONKEY_RUNTIME_MIGRATION_PLAN.md). Existing Hermes evidence applies only to the current implementation; it does not verify the target.

## Engineering intent

Treat code, tools, interfaces, architecture, documentation and workflows as changeable means. Use the best available method, including external tools, experiments and temporary diagnostics. When a method is slow, repetitive, blind or insufficient, investigate the cause and consider a better method rather than repeating it mechanically. If a reusable improvement to a tool or workflow materially helps the task, make and verify it in scope, then use it to solve the original problem. A one-off script may be cheaper; do not build infrastructure or abstractions merely to demonstrate initiative.

Cavetto is in active development. When replacing an internal design, prefer one correct current implementation and update its actual consumers, tests and contracts; remove obsolete paths instead of maintaining speculative legacy compatibility. Preserve required external contracts, user data and valuable historical evidence. Current explicit user direction can change accepted design; research alone does not authorize unrelated implementation or a changed public/security contract.

**Architectural evolvability:** Apply the Open–Closed Principle strategically. Design code, dependencies, libraries, modules, and architectural subsystems to be extensible, removable, replaceable, and refactorable with minimal impact on unrelated parts of the system. Contain implementation-specific assumptions within their owning boundaries. No internal implementation or architectural decision is permanent. Achieve replaceability without speculative abstractions, unnecessary compatibility layers, or unjustified performance and maintenance costs.

**Architecture documentation:** Maintain [Architecture Map](docs/ARCHITECTURE_MAP.zh-CN.md) as the unified, living overview of Cavetto's architecture. When a change materially affects architectural responsibilities, dependencies, execution flows, ownership, platform boundaries, or extension and replacement boundaries, update the affected architecture descriptions as part of the change. Ground diagrams and descriptions in current implementation and authoritative contracts; distinguish implemented architecture, accepted direction, and exploratory proposals. Remove obsolete descriptions rather than accumulating competing architecture narratives.

Architecture documentation explains the system and supports its evolution; it must not freeze implementation choices, duplicate owning contracts, or impose unnecessary documentation work on local changes.

## Where to work

| Area | Entry point |
|---|---|
| Runtime, Scene, Host, motion, capabilities, DevTools | [crates/](crates/) |
| Application framework and examples | [apps/](apps/), [renderers/](renderers/), [shared/](shared/) |
| UI Kit and SDK | [packages/](packages/) |
| Build, platform preparation and verification | [tools/](tools/), [CI workflows](.github/workflows/) |
| Tests and evidence | [tests/](tests/), [benchmarks/](benchmarks/) |
| Product requirements and current design | [product guide](docs/product/README.md), [documentation map](docs/README.md) |

For feature or contract work, locate the relevant ID in [catalog.json](docs/product/catalog.json). Use `python3 tools/docs_catalog.py --context ID` for its owner, direct dependencies, source and tests. For a changed public contract, use `--impact ID` to identify direct consumers and follow further only when their contract actually changes. A local bug or research task need not traverse unrelated documentation. The owning domain and current contract define behavior; plans and evidence explain sequencing and history, not new constraints.

## Develop, diagnose and verify

Choose the shortest reliable feedback loop. The [development workflows guide](docs/DEVELOPMENT_WORKFLOWS.md) maps real problems to available tools and detailed runbooks.

| Situation | Starting point |
|---|---|
| Platform-specific failure, missing local target, slow CI trial-and-error | [Interactive CI runner SSH](docs/SSH_DEBUG_GUIDE.md), `.github/workflows/ssh-debug.yml`. Reuse the environment for incremental builds and focused diagnostics; clean CI is independent acceptance. |
| GUI/state/input failure, long fragile flow | [DevTools iteration guide](docs/ITERATIVE_TESTING_AND_DEBUGGING.md); inspect the live target, preserve the first failing step and use the most informative control path. |
| Need live JS/state/hook/mock or fault exploration | [Live development](docs/LIVE_DEVELOPMENT_AND_RUNTIME_INTERVENTION_DESIGN.md) and [coverage/testing](docs/TEST_COVERAGE_AND_GENERATIVE_TESTING_DESIGN.md). Trusted development and ordinary production permissions are different. |
| Native GUI or visual evidence | [Testing standard](docs/DEBUG_FIRST_TESTING_STANDARD.md), [visual testing](docs/product/features/FTR-TST-009-visual-regression-testing.md). Use actual Host input/render when claiming it. |
| Benchmark or cross-platform result | [Acceptance](docs/ACCEPTANCE.md); distinguish measured stages, runtime integration and physical presentation. |

Fast checks (select those that prove the changed boundary):
- `npm run test:protocol` — Scene protocol.
- `npm run test:ts` — TS contracts, Redux and SDK tests.
- `cargo test --manifest-path crates/cavetto-scene-mutation/Cargo.toml` — mutation engine.
- `python3 -m unittest discover -s tools/tests -v` — Python tooling.
- `python3 tools/docs_catalog.py --generate` then `--check` — after catalog changes; `--check` alone for docs-only edits.

Use the current source and target capabilities to select actual commands. Distinguish implementation, verification and unsupported paths; a successful mock or benchmark does not establish native product behavior. Keep durable regressions in the owning test suite. Report what passed, what remains unverified and why.

## Repository conventions

- Use Cavetto-owned vocabulary from the [naming standard](docs/PROJECT_NAMING_AND_REBRANDING_PLAN.md); upstream technology names remain intact.
- Keep feature metadata in `catalog.json`; the generated feature catalog is read-only. Update only the metadata or behavioral contracts actually affected by a change.
- Follow the owning contract for security, protocol and platform semantics. Do not resolve conflicting designs by adding a global exception to this file.
- Improve this guide when a stable, broadly useful navigation gap is demonstrated. Fix tool limitations in tools, ambiguous contracts in their owner, recurring failures in tests, and detailed operational knowledge in runbooks.
