# Product Feature Specification System

This directory organizes product capabilities above the technical specifications in [`docs/`](../README.md) so Coding Agents and developers can trace features across requirements, contracts, code, tests, and CI evidence.

## 1. Entity Model

The system tracks four formal entity types in [`catalog.json`](catalog.json):

| Entity | ID Format | Purpose |
|---|---|---|
| **Domain** | `DOM-XXX` | Long-lived responsibility boundary (`docs/product/domains/*.md`). `Capability` is a logical subsection inside each Domain doc rather than a separate tracked ID. |
| **Feature** | `FTR-XXX-NNN` | Independently specifiable, implementable, and verifiable product behavior. Complex features also have a behavioral spec under `docs/product/features/`. |
| **Component** | `CMP-*` | Concrete code/runtime/tooling unit (`crates/*`, `apps/*`, `renderers/*`, `platforms/*`, `tools/*`, or planned modules). |
| **Contract** | `CTR-*` | Authoritative JSON Schema (`schemas/*`) or normative specification document (`docs/*`). |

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

## 4. UI Kit Domain

The `DOM-UIK` domain tracks the in-repository GPUI-native component system adapted from shadcn/ui. The upstream reference is kept separate from project-owned implementations. Component status and dependencies live only in `catalog.json`.

- [UI Kit architecture](../ui-kit/README.md)
- [Upstream baseline](../ui-kit/UPSTREAM_BASELINE.md)
- [Adaptation contract](../ui-kit/ADAPTATION_CONTRACT.md)
- [Native primitive requirements](../ui-kit/NATIVE_PRIMITIVES.md)
- [Component catalog](../ui-kit/COMPONENT_CATALOG.md)
- [Implementation plan](../ui-kit/IMPLEMENTATION_PLAN.md)


## 5. Application Ecosystem Domain

The proposed in-program Application Ecosystem is tracked under [DOM-ECO](domains/application-ecosystem.md). Its consolidated technical proposal is [Application Ecosystem Architecture](../APPLICATION_ECOSYSTEM_ARCHITECTURE.md).

The architecture is documentation-only at this stage. Do not assign implemented status to its logical services or create one catalog Feature for each terminology item. Promote independently testable behaviors from the Feature Inbox when their contracts and acceptance criteria are ready.
