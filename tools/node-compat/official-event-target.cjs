// Spec: docs/specs/node-compat.md
// The timer probes need an EventTarget with live listener counts.
'use strict';

const { getEventListeners } = process.getBuiltinModule('events');

class NodeEventTarget extends globalThis.EventTarget {
  listenerCount(type) {
    return getEventListeners(this, type).length;
  }
}
module.exports = {NodeEventTarget};
