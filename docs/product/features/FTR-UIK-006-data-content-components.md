# FTR-UIK-006 — Data, Date, Visualization and Content Components

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-UIK-006`)
- **Domain:** [`Cavetto UI Kit & Components`](../domains/ui-kit.md) ([UI Kit](../../ui-kit/README.md))

> Status, dependencies, component paths, and verification evidence are maintained only in catalog.json.

## 1. Purpose

Define the adapted implementations for components whose behavior extends beyond basic styling and control composition: Calendar, Date Picker, Table, [`DataTable`](../../../packages/ui-kit/solid/data_content.tsx#DataTable), Chart, Carousel, Resizable, Attachment, Message, and related content components.

## 2. Ownership

- Framework/application owns business data, filtering, sorting policy, pagination state, form validation and network operations.
- Shared component contracts define expected user interaction and state shape.
- [Rune](../../specs/rune-backend.md) Host provides actual input, scroll, pointer capture, rendering, resource and geometry capabilities.
- Specialized data engines (for example, a table model) may be reused from the JS ecosystem where they do not require browser DOM. They are not moved into Rust without a measured need.

## 3. Special Requirements

- Data Table: row identity, sorting/filtering integration, selection, keyboard interaction, virtualization and scroll-to-row.
- Calendar/Date Picker: date model, locale, month navigation, range selection, disabled dates, keyboard navigation and overlay presentation.
- Chart: explicit chart data model, scale/coordinate transforms, axes, labels, series, legend, hit testing and custom paint. CSS alone cannot implement the chart renderer.
- Carousel: pointer/gesture handling, scroll snapping, active index and accessibility.
- Resizable: pointer capture, constraints, panel measurements and keyboard alternatives.
- Attachment: host file selection/drag-drop capabilities and preview lifecycle.
- Message/Message Scroller: content blocks, streaming updates, follow-tail and scroll anchoring.

### Streaming message viewport

[MessageScroller](../../../packages/ui-kit/solid/data_content.tsx#MessageScroller) opens at the latest message. Appending messages or growing the latest message follows the bottom while the reader is there. Scrolling up pauses following. While the reader is above the bottom, appends below the viewport keep its position and reflow above a surviving visible message keeps its window position. At the very top, changes above the first visible message remain visible. Scrolling back to the bottom resumes following on the next update.

The app owns the transcript and keeps message nodes stable between updates. The message viewport opts into Rune's native bottom following and layout anchoring through the existing scroll element. Rune resolves both against current layout and gives precedence to user scrolling.

In [UI Kit Showcase → Data](../../../apps/uikit-showcase/App.tsx#MessageStreamExample), use **Append message** and **Add to latest** at the bottom. Scroll up within the transcript, repeat both actions, then use **Add to first** while the first message is above the viewport. Check that the same visible message stays in place. Scroll back down and append once more. The focused renderer regression runs with `cargo test --locked -p cavetto-rune-host-renderer --lib message_scroll_tests`. Window and browser runs must independently verify scroll input and painted geometry.

## 4. Acceptance Criteria

- Data and business state remain framework/application-owned.
- Each specialized component has a bounded data contract and independent tests.
- Virtualized components demonstrate stable identity through insert, remove and reorder.
- Custom paint is used only where native Rune elements are insufficient.
- Missing platform capabilities are exposed explicitly rather than silently simulated.

## 5. DataTable consumers and identity

`DataTable` consumes application-owned rows; it does not sort or page them. The
[Foundation](../../../apps/foundation/app.tsx) Settings **Runtime & resources** app list uses live host state, owns
its sort order and page size, and preserves each app's existing Open checks.
The six-row view can switch to three rows to inspect either page. The separate
Settings Console remains a demonstration, not product-integration evidence.

Use a stable `row.id` or `rowKey(row, index)` for data that can reorder. Numeric
zero is a valid key; duplicate string representations are rejected. A table
prefix scopes row and sort-control IDs. Without an explicit key, the legacy
index fallback is suitable only for a fixed-order list. Optional
`selectedRowId` / `onRowSelect(id, row)` make selection controlled by the caller;
selectable rows are native buttons. Real keyboard and virtual-scroll behavior
must still be verified on the selected Host. The column `render(rowAccessor)`
callback runs in a component owner; read the accessor in its JSX to observe row
replacement. Do not nest action buttons inside selectable rows.

## 6. Resizable consumers and constraints

Foundation Settings **Runtime & resources** keeps its stacked layout by default.
**Resize runtime panels** exposes the live runtime summary and app list in two
panels; the application owns their percentage and preserves app-list sort and
page state when changing layouts. **Stack runtime panels** restores the default.

`Resizable` uses the existing native Slider capture and keyboard control for
its explicitly named panel-width control. Pointer changes commit on release.
`percent` / `onPercentChange` form a controlled pair; `defaultPercent` provides
an uncontrolled initial value. Finite percentage bounds default to 20–80.
Invalid bounds expose an error instead of an active control. Legacy `split`
remains a left:right weight; controlled values without a callback are read-only.
The panels consume the remaining width in that ratio with zero minimum width.
Actual drag cancellation, keyboard input and measured panel bounds still need
verification on each selected Host; compiled [Scene](../../specs/scene-and-host.md) tests alone do not prove them.

## 7. Calendar and DatePicker ranges

Calendar and DatePicker default to selecting a single civil date. Set
`mode="range"` to select an inclusive pair of Gregorian dates. The first
activation sets the start of a draft. The second may be before, on or after
the first date. The callback receives the dates in ascending order. An
unavailable day cannot be an endpoint or be included in a new range.

Supply `range` and `onRangeChange` to let the application own the committed
selection, with `null` for an empty range. Omit `range` to use local state and
optionally supply `defaultRange`. A change to the committed range retires a
pending start. Paging preserves the draft. In DatePicker, picking a valid end
date commits the range and closes the dialog. Cancel and dialog dismissal
discard the draft, and the trigger continues to display the committed range.

The calendar Scene suite covers inclusive ranges, disabled dates, cancellation
and live controlled updates. Window focus, keyboard and touch on the target
require separate Host evidence.
