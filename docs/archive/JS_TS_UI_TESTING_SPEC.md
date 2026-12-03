# JavaScript / TypeScript UI Testing Framework — Not Adopted

> **Status:** Out of scope for the Agent GUI runtime. Retained only as a record of a previously explored direction.

This proposal described building a Flutter-style component/widget testing framework whose tests are authored in JS/TS and run inside Hermes. That is not the product goal.

Vue, React, Solid and Svelte retain their own testing ecosystems. GPUI Runtime Lab instead provides an external Agent with live observation and interaction against the actual running GPUI application, using a unified Rust runtime and CLI/MCP interface.

Do not implement this document as the core architecture. The Flutter reference is limited to platform-independent API design ideas such as observation, input, waiting and deterministic evidence—not a component-test framework.

Current design: [Agent-Native GUI Runtime Architecture](../AGENT_GUI_RUNTIME_ARCHITECTURE.md).

For the repository's actual testing layers, interactive GPUI E2E boundary, debugging, Test Control, Trace and Scenario workflow, see [Iterative Testing and Debugging Guide](../ITERATIVE_TESTING_AND_DEBUGGING.md).
