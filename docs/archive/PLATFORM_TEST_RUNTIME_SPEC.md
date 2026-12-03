# Platform Test Runtime — Historical Design

> **Status:** Superseded as an architecture document by [Agent-Native GUI Runtime Architecture](../AGENT_GUI_RUNTIME_ARCHITECTURE.md). Retained for source material. Do not implement the older per-platform GUI Driver hierarchy.

- **Current authority:** AGENT_GUI_RUNTIME_ARCHITECTURE.md
- **Current plan:** AGENT_GUI_RUNTIME_PLAN.md
- **Key correction:** There is one Rust runtime integrated with the GPUI App/Window abstraction. GPUI owns platform-specific event, layout, focus and rendering behavior. Transport glue may vary for execution environments, but GUI action/observation logic must not be duplicated per platform.
- **Implementation status:** Design only.
