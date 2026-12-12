// Development builds only. Publish the latest value per module at a turn boundary.
(() => {
  const updates = new Map();
  globalThis.__cavettoInspectorPublish = (module, value) => {
    updates.set(String(module), value);
  };
  globalThis.__cavettoTakeInspectorUpdates = () => {
    const result = JSON.stringify([...updates]);
    updates.clear();
    return result;
  };
})();
