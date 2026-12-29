# Cavetto UI Kit — Component Catalog and Adaptation Queue

- **Status:** Adaptation inventory and behavior guidance. Actual component registry and FTR-UIK-* catalog entries own current coverage and evidence.
- **Upstream:** shadcn/ui v4 reference set (`docs/ui-kit/baseline-pin.json`)
- **Authority:** Feature status and dependencies are owned by `docs/product/catalog.json`.

## 1. Catalog Rules

The following is an initial migration inventory, not a claim that all upstream components or registry blocks are already covered. Reconcile names and source paths against the pinned upstream commit before importing source.

Each component is implemented for the supported framework, with shared design tokens, contracts, primitives and behavior tests. A component must not create a private host primitive when an existing shared primitive can satisfy it.

## 2. Base and Visual Components

The official [shadcn/ui Components page](https://ui.shadcn.com/docs/components) is the current discovery index. It currently lists core components including Code Block and Trace; exact component names and source availability must be reconciled against the immutable upstream commit selected in U0.

| Component | Adaptation focus | Initial group |
|---|---|---|
| Accordion | state, keyboard, height/opacity animation | Composite |
| Alert | semantic status and variants | Base |
| Aspect Ratio | intrinsic sizing | Base |
| Avatar | image loading and fallback | Base |
| Badge | variants and sizes | Base |
| Bubble | message/bubble composition and content layout; verify upstream behavior | Content |
| Breadcrumb | semantic navigation and separators | Base |
| Button | variants, loading/disabled, keyboard | First vertical slice |
| Button Group | grouping and shared borders | Base |
| Card | slots and composition | Base |
| Checkbox | checked/indeterminate state, label association and keyboard behavior | Input |
| Code Block | code content, syntax highlighting and copy behavior; inspect exact upstream API | Content |
| Empty | composition and typography | Base |
| Field | labels, descriptions and validation links | Form |
| Input | text editing, controlled value, focus and validation state | First vertical slice |
| Input Group | prefix/suffix and focus styling | Form |
| Item | list item composition | Base |
| Kbd | typography and platform key labels | Base |
| Label | control association | Form |
| Marker | compact state/status marker | Base |
| Native Select | explicit platform-native control behavior | Input |
| Progress | determinate/indeterminate progress | Input |
| Radio Group | selection and roving focus | Input |
| Scroll Area | scroll controller and clipping | Navigation |
| Separator | orientation and semantics | Base |
| Skeleton | theme and native animation | Base |
| Slider | pointer capture and keyboard | Input |
| Spinner | native animation | Base |
| Switch | controlled checked state | Input |
| Table | semantic table and layout | Data |
| Trace | structured trace presentation; inspect exact upstream data/API contract | Content |
| Tabs | selected tab and keyboard behavior | Composite |
| Textarea | text input, IME and selection | First vertical slice |
| Toggle | pressed state | Input |
| Toggle Group | grouped selection | Input |
| Typography | typography tokens and text layout | Base |

## 3. Overlay and Navigation Components

| Component | Adaptation focus | Required primitive family |
|---|---|---|
| Alert Dialog | modal confirmation and focus restoration | Overlay / Focus |
| Context Menu | pointer anchor, keyboard navigation, nested menu | Overlay / Collection |
| Dialog | modal scope, dismissal, exit lifecycle | Overlay / Focus / Animation |
| Drawer | edge presentation, drag and dismissal | Overlay / Pointer / Animation |
| Dropdown Menu | collection, nested menu and dismissal | Overlay / Collection |
| Hover Card | delayed pointer intent and anchor placement | Overlay / Anchor |
| Menubar | roving focus and submenus | Collection / Keyboard |
| Navigation Menu | controlled open state and anchored panel | Overlay / Anchor |
| Popover | anchor, collision and dismissal | Overlay / Anchor |
| Sheet | modal/non-modal panel and exit lifecycle | Overlay / Focus / Animation |
| Tooltip | delayed open, anchor, pointer/focus triggers | Overlay / Anchor |
| Collapsible | controlled disclosure and exit lifecycle | State / Animation |

## 4. Data, Date and Advanced Components

| Component | Adaptation focus | Required primitive family |
|---|---|---|
| Calendar | locale, date grid, keyboard navigation | Collection / Date |
| Carousel | scroll, snap, gesture and index | Scroll / Pointer |
| Chart | data-to-geometry and custom painting | Paint |
| Combobox | text input, collection, filtering and selection | Input / Collection / Overlay |
| Command | search, typeahead and active item | Input / Collection / Overlay |
| Data Table | row model, sorting/filtering integration and virtualization | Collection / Virtual List |
| Date Picker | calendar plus anchored/modal presentation | Date / Overlay |
| Pagination | page state and navigation semantics | State |
| Resizable | pointer capture and constraint solving | Pointer / Layout |
| Select | collection, selection and anchored popup behavior | Input / Collection / Overlay |
| Sidebar | responsive state, navigation and scroll | Layout / Scroll |
| Toast | notification queue, timeout and announcement | Overlay / Animation |
| Input OTP | segmented input, paste, cursor and IME | Input / Focus |
| Message | content blocks, streaming and actions | Text / Content |
| Message Scroller | follow-tail and scroll anchoring | Scroll |
| Attachment | file selection, drag/drop and preview | File / Image |
| Direction | directionality and RTL layout/text behavior | Layout / Text |
| Questionnaire | form state and validation composition | Input / Form |

This inventory must be checked against the exact pinned upstream registry. Components that are upstream-specific, deprecated, or external recipes should be added/removed with provenance rather than silently treated as official core components.

## 5. Migration Order

1. **U1 — Base:** Button, Badge, Card, Separator, Typography, Avatar, Alert, Skeleton, Spinner.
2. **U2 — Input:** Input, Textarea, Label, Checkbox, Switch, Radio Group, Toggle, Slider, Input Group, Input OTP.
3. **U3 — Overlay:** Dialog, Alert Dialog, Popover, Tooltip, Dropdown Menu, Context Menu, Sheet, Drawer.
4. **U4 — Collections:** Select, Combobox, Command, Tabs, Accordion, Collapsible, Menubar, Navigation Menu.
5. **U5 — Data/date:** Calendar, Date Picker, Table, Data Table, Pagination, Progress.
6. **U6 — Layout/content:** Scroll Area, Sidebar, Carousel, Resizable, Chart, Message, Attachment and related content components.

The first vertical validation set remains Button → Input → Dialog because it tests three materially different Host paths.

## 6. Component Readiness States

Track each component separately as:

- `reference_pending`: upstream source and behavior not yet pinned.
- `contract_ready`: API, state, behavior, primitive dependencies and tests specified.
- `implemented`: framework implementation exists.
- `host_verified` requires input and drawing evidence from the actual target with the current Rune backend.
- `cross_framework_verified`: all currently supported framework adapters pass conformance.

A component is not complete merely because its source compiles.

### Input OTP length boundary

`InputOTP` limits input candidates to `maxLength` Unicode code points (default
six), preserving complete surrogate pairs. The application owns the controlled
`value`; `onChange` returns the limited candidate for the application to echo.
This counts code points, not grapheme clusters: combining marks and joined emoji
can occupy multiple positions. The component does not add a digits-only filter.

Run `node tools/tests/test_uik_input_otp.mjs` for the compiled Solid/Scene
regression covering an emoji across the sixth position, controlled value echo,
and subsequent insertion/deletion candidates. This implementation check does
not verify physical paste, caret movement, Backspace/Delete routing, IME or
rendered selection; those still require real Host acceptance.
