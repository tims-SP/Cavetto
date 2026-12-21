# Product Feature Specification System

This directory organizes product capabilities above the technical specifications in [`docs/`](../README.md) so Coding Agents and developers can trace features across requirements, contracts, code, tests, and CI evidence.

## 1. Entity Model

The system tracks four formal entity types in [`catalog.json`](catalog.json):

| Entity | ID Format | Purpose |
|---|---|---|
| **Domain** | `DOM-XXX` | Long-lived responsibility boundary (`docs/product/domains/*.md`). `Capability` is a logical subsection inside each Domain doc rather than a separate tracked ID. |
| **Feature** | `FTR-XXX-NNN` | Independently specifiable, implementable, and verifiable product behavior. Complex features also have a behavioral spec under `docs/product/features/`. |
| **Component** | `CMP-*` | Concrete code/runtime/tooling unit (`crates/*`, `apps/*`, `renderers/*`, `platforms/*`, `tools/*`, or planned modules). |
| **Contract** | `CTR-*` | Authoritative JSON Schema (`schemas/*`) or scoped specification (`docs/*`), with one `owner_domain` and direct `depends_on` contract edges. |

## 2. Three Independent Status Dimensions

Every Feature tracks three separate status axes so design approval, code completion, and verification evidence are never conflated:

- **`decision`**: `proposed` | `accepted` | `rejected` | `deprecated`
- **`development`**: `not_started` | `in_progress` | `implemented` | `blocked`
- **`verification`**: `not_verified` | `partial` | `verified` | `regressed`

Validation invariants enforced by [`tools/docs_catalog.py`](../../tools/docs_catalog.py):
- `development == "implemented"` requires at least one `existing` Component in `implemented_by`.
- `verification == "verified"` requires `development == "implemented"`, non-empty `verified_by` paths, and non-empty `evidence`.
- `depends_on` must form an acyclic DAG and all referenced paths/IDs must resolve to real files/entities.

## 3. Single Source of Truth Rules

1. **Metadata lives only in [`catalog.json`](catalog.json).** Do not duplicate status badges, dependency graphs, or code-path tables inside Markdown specs.
2. **[`feature-catalog.md`](feature-catalog.md) is read-only.** Regenerate it via `python3 tools/docs_catalog.py --generate`.
3. **Behavioral specs (`features/FTR-*.md`) describe behavior and acceptance criteria.** Simple features remain catalog-only until they require detailed behavioral or failure semantics.
4. **Intake candidates start in [`feature-inbox.md`](feature-inbox.md)** before being promoted with a permanent `FTR-*` ID.

### Delivery work

Each task links to the relevant `delivery.decisions` in the same queue. A decision owns the shared contract and six platform routes. For each target, record the implementation path, host adapter and outstanding checks. Add `verification` only after an actual run, with its scope, level, result and repository evidence. A Linux run belongs to Linux. Browser preview runs use the scope `Web Preview` under Web. Keep outstanding checks visible until that product has passed production acceptance on its own target. See the generated [platform table](feature-catalog.md#六端选型与验收).

Use `python3 tools/docs_catalog.py --queue` from the repository root to resume the Linux-first delivery effort. The output comes from [the catalog](catalog.json#/delivery). Each work item has an M0–M9 milestone ID, user value, scope, source (including related GitHub numbers), owning feature, dependencies, acceptance criteria, evidence, limitations and next check. The queue shows work with satisfied prerequisites first, ordered by priority. `waiting_for` lists unmet dependencies. Blocked items remain visible.

Record observations against the exact build, platform and test method. An item can close only with evidence for that scope. Keep untested targets open. A verified change to one workflow does not update a feature's overall decision, development or verification automatically. On resumption, compare the checkout with the recorded baseline and revisit new upstream changes and failed checks before using older evidence.

## 4. Ownership and on-demand change scope

The project direction lives in [AGENTS.md](../../AGENTS.md). A domain owns its internal decisions and its registered public contracts. Consumers refer to the owning definition rather than copying its choices, versions, constraints or status. The scope of a constraint is the behavior it governs, not every later task.

Use the relevant Domain, Feature, Component or Contract ID:
- `python3 tools/docs_catalog.py --context ID` returns the owning domain, registered direct dependencies, and relevant feature/source/test entries.
- `python3 tools/docs_catalog.py --impact ID` returns direct registered consumers. Review the actual interface and implementation; propagate only when a consumer's own public contract changes. Queries are navigation aids, not exhaustive semantic dependency proofs or mandatory reading lists.

Keep requirements, current architecture, public contracts, candidates/plans, runbooks and evidence distinct. A proposed design cannot impose accepted requirements; an execution plan cannot permanently prohibit a later feature. A historical record may describe obsolete behavior accurately without governing current work. Update current definitions in place, remove obsolete instructions and redundant plans, and retain valuable evidence with its revision/context. Git preserves ordinary revision history. Remove retired contracts from active catalog references; keep historical evidence as evidence, not as a normative contract.

When adding a contract, register its actual owner and only its direct design dependencies. Avoid duplicating an existing contract under a new ID; multiple contracts in one file are legitimate when they govern distinct behavior. Do not duplicate the current implementation/verification status in prose. Resolve contradictions at their owning definitions instead of creating new global precedence rules. Where a user changes a design, update the owner and affected consumers together.

## 5. UI Kit Domain

The `DOM-UIK` domain tracks the in-repository GPUI-native component system adapted from shadcn/ui. The upstream reference is kept separate from project-owned implementations. Component status and dependencies live only in `catalog.json`.

- [UI Kit architecture](../ui-kit/README.md)
- [Upstream baseline](../ui-kit/UPSTREAM_BASELINE.md)
- [Adaptation contract](../ui-kit/ADAPTATION_CONTRACT.md)
- [Native primitive requirements](../ui-kit/NATIVE_PRIMITIVES.md)
- [Component catalog](../ui-kit/COMPONENT_CATALOG.md)
- [Implementation plan](../ui-kit/IMPLEMENTATION_PLAN.md)


## 6. Application Ecosystem Domain

The proposed in-program Application Ecosystem is tracked under [DOM-ECO](domains/application-ecosystem.md). Its consolidated technical proposal is [Application Ecosystem Architecture](../rfcs/APPLICATION_ECOSYSTEM_ARCHITECTURE.md).

See the owning architecture for scope and catalog for implementation evidence. Do not assign implemented status to its logical services or create one catalog Feature for each terminology item. Promote independently testable behaviors from the Feature Inbox when their contracts and acceptance criteria are ready.
