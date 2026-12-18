# FTR-UIK-006 — Data, Date, Visualization and Content Components

- **Catalog Record (SSOT):** [`catalog.json`](../catalog.json) (`FTR-UIK-006`)
- **Domain:** [`Cavetto UI Kit & Components`](../domains/ui-kit.md) ([UI Kit](../../ui-kit/README.md))

> Status, dependencies, component paths, and verification evidence are maintained only in catalog.json.

## 1. Purpose

Define the adapted implementations for components whose behavior extends beyond basic styling and control composition: Calendar, Date Picker, Table, [`DataTable`](../../../packages/ui-kit/solid/data_content.tsx#DataTable), Chart, Carousel, Resizable, Attachment, Message, and related content components.

## 2. Ownership

- Framework/application owns business data, filtering, sorting policy, pagination state, form validation and network operations.
- Shared component contracts define expected user interaction and state shape.
- [GPUI](../../specs/gpui-backend.md) Host provides actual input, scroll, pointer capture, rendering, resource and geometry capabilities.
- Specialized data engines (for example, a table model) may be reused from the JS ecosystem where they do not require browser DOM. They are not moved into Rust without a measured need.

## 3. Special Requirements

- Data Table: row identity, sorting/filtering integration, selection, keyboard interaction, virtualization and scroll-to-row.
- Calendar/Date Picker: date model, locale, month navigation, range selection, disabled dates, keyboard navigation and overlay presentation.
- Chart: explicit chart data model, scale/coordinate transforms, axes, labels, series, legend, hit testing and custom paint. CSS alone cannot implement the chart renderer.
- Carousel: pointer/gesture handling, scroll snapping, active index and accessibility.
- Resizable: pointer capture, constraints, panel measurements and keyboard alternatives.
- Attachment: host file selection/drag-drop capabilities and preview lifecycle.
- Message/Message Scroller: content blocks, streaming updates, follow-tail and scroll anchoring.

## 4. Acceptance Criteria

- Data and business state remain framework/application-owned.
- Each specialized component has a bounded data contract and independent tests.
- Virtualized components demonstrate stable identity through insert, remove and reorder.
- Custom paint is used only where native GPUI elements are insufficient.
- Missing platform capabilities are exposed explicitly rather than silently simulated.
