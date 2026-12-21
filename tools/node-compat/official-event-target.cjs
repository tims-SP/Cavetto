// Spec: docs/specs/node-compat.md
// Expose the actual guest constructors and live listener counts to upstream probes.
'use strict';

const { getEventListeners } = process.getBuiltinModule('events');

class NodeEventTarget extends globalThis.EventTarget {
  listenerCount(type) {
    return getEventListeners(this, type).length;
  }
}
module.exports = {NodeEventTarget, Event, EventTarget, CustomEvent};
