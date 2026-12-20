// Spec: docs/specs/node-compat.md
// Shared by the native socket, HTTP pool and outgoing message adapter.
export const idle=Symbol("idle listeners");
export const kOutHeaders=Symbol.for("cavetto.node.outHeaders");
