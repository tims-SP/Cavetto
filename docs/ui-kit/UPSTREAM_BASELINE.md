# shadcn/ui Upstream Baseline

- **Status:** Planned reference baseline
- **Owner:** `DOM-UIK`
- **Purpose:** Make upstream comparison reproducible without coupling Cavetto components to upstream runtime dependencies.

## 1. Reference Selection

Initial reference selection:

| Dimension | Selection | Role |
|---|---|---|
| Repository | [shadcn-ui/ui](https://github.com/shadcn-ui/ui) | Upstream component source and registry |
| Component behavior reference | Base UI variant | Behavior and composition reference |
| Visual reference | base-nova | Initial visual comparison source |
| Radix | Secondary comparison only | Cross-check behavior where upstream Base UI differs |
| Source authority | Immutable commit snapshot | Reproducibility |

This is a design/reference selection, not a dependency decision. Base UI is not installed as a runtime dependency in a Cavetto application. The Cavetto components owns its actual behavior.



## 1.1 Current Official Source Map

Use the [official component index](https://ui.shadcn.com/docs/components) to discover the current component catalog. For the v4 registry, the upstream repository documents these authored sources:

- `apps/v4/registry/bases/base/`: authored Base UI implementation registry.
- `apps/v4/registry/bases/radix/`: authored Radix implementation registry.
- `apps/v4/registry/styles/style-*.css`: authored design-token/style definitions.
- `apps/v4/scripts/build-registry.mts`: registry build and transformation pipeline.

The `base-nova` identifier is a generated combination of the `base` component base and the `nova` style tokens; it is not a separate authored source directory. Therefore, source provenance must record the Base UI component file path and the Nova style source separately.

These paths describe the upstream layout observed during planning. The U0 pinning gate must re-check them at the selected immutable commit before source snapshots are created.

## 2. Exact Pinning Gate

Before importing or snapshotting any component source, record:

- upstream repository URL;
- immutable commit SHA;
- upstream release/tag if one exists;
- exact source path;
- source file SHA-256;
- license and attribution obligations;
- date captured;
- Cavetto adaptation commit;
- intentionally changed behavior/API.

Do not use a moving `main` branch as the source identity. Do not invent a commit SHA or claim a baseline is pinned until it is verified.

The initial plan selects Base UI + base-nova as the reference target. The exact commit and file manifest are a required U0 deliverable.

## 3. What to Read from Upstream

For each component, inspect only the material needed to define its adaptation:

1. component source and subcomponents;
2. public props and controlled/uncontrolled state;
3. slots and composition patterns;
4. user-visible interaction behavior;
5. keyboard and focus behavior;
6. accessibility roles, names, and state attributes;
7. visual variants, sizes, tokens, and responsive behavior;
8. animation and open/close lifecycle;
9. required third-party dependencies;
10. upstream tests and examples that clarify expected behavior.

Do not mirror the upstream website, documentation application, framework build system, Tailwind configuration, or entire registry.

## 4. Snapshot and Provenance Policy

The repository may retain small, selective source snapshots for comparison, but only after license review. Each snapshot must include provenance metadata and must be clearly marked as upstream reference code, not Cavetto components.

Recommended per-component provenance fields:

```json
{
  "component": "Dialog",
  "repository": "https://github.com/shadcn-ui/ui",
  "commit": "<verified immutable SHA>",
  "base": "base",
  "style": "base-nova",
  "source_paths": ["<verified upstream paths>"],
  "source_hashes": {},
  "license_review": "pending",
  "adaptation_spec": "docs/ui-kit/components/dialog.md"
}
```

The placeholder values must be replaced with verified data before a source snapshot is checked in.

## 5. Upstream Update Policy

- Upstream is read-only from the Cavetto project's perspective.
- Update comparison happens intentionally, not automatically.
- An upstream update does not imply an API or behavior change should be adopted.
- Every adopted change is recorded in the component adaptation record.
- Cavetto’s public component and Host contracts define behavior.
- Never overwrite the adapted implementation with upstream files.

## 6. Licensing and Attribution

Before copying source files, verify the current license at the exact upstream revision and preserve required notices. Prefer recording links and concise behavior notes over copying large amounts of source. The project must not assume that all related icons, examples, third-party dependencies, or registry entries share identical licensing terms.
