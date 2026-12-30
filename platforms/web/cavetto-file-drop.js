// Spec: docs/product/features/FTR-UIK-006-data-content-components.md (FTR-UIK-006)
// Host boundary. The recipient comes from the currently authorized rendered
// target, and its generation must advance on revocation or replacement.
const claimedDrops = new WeakSet();

export function bindFileDrop({zone, recipient, deliver, maxBytes, timeoutMs = 120000}) {
  const document = zone.ownerDocument;
  const view = document.defaultView;
  if (!view || view !== view.top || typeof view.FileReader !== "function" ||
      !Number.isSafeInteger(maxBytes) || maxBytes < 1 ||
      !Number.isSafeInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 0x7fffffff) {
    throw new Error("Unavailable file drop");
  }

  const listeners = new AbortController();
  let hovered;
  let pending;
  let cancellation = 0;

  function active({scope, deadline}) {
    if (document.visibilityState !== "visible" || view.performance.now() >= deadline) return false;
    const current = recipient();
    return current?.appId === scope.appId && current.instance === scope.instance &&
      current.generation === scope.generation;
  }

  function finish(selection) {
    if (pending !== selection) return;
    pending = undefined;
    view.clearTimeout(selection.timer);
    if (selection.dialog.open) selection.dialog.close();
    selection.dialog.remove();
    if (selection.reader && selection.reader.readyState === view.FileReader.LOADING) selection.reader.abort();
  }

  function cancel() {
    cancellation++;
    hovered = undefined;
    if (pending) finish(pending);
  }

  function fileEvent(event) {
    if (!event.isTrusted || !event.dataTransfer?.types.includes("Files")) return false;
    event.preventDefault();
    return true;
  }

  function enter(event) {
    if (!fileEvent(event) || pending || hovered || document.visibilityState !== "visible") return;
    const current = recipient();
    if (typeof current?.appId !== "string" || !current.appId ||
        typeof current.instance !== "string" || !current.instance ||
        !Number.isSafeInteger(current.generation) || current.generation < 1) return;
    const {appId, instance, generation} = current;
    hovered = {scope: {appId, instance, generation}, deadline: view.performance.now() + timeoutMs};
  }

  function over(event) {
    if (!fileEvent(event)) return;
    const items = event.dataTransfer.items;
    // Some browsers expose only item kinds until drop. Never open a
    // File or enumerate the protected FileList to style the cursor.
    let count = 0;
    for (let i = 0; items && i < items.length; i++) {
      if (items[i].kind === "file" && ++count === 2) break;
    }
    event.dataTransfer.dropEffect = count < 2 && hovered && active(hovered) ? "copy" : "none";
  }

  function leave(event) {
    if (event.isTrusted &&
        !(event.relatedTarget instanceof view.Node && zone.contains(event.relatedTarget))) {
      hovered = undefined;
    }
  }

  function approve(event, selection, file, button) {
    if (!event.isTrusted || event.button !== 0 || pending !== selection ||
        !selection.dialog.open || selection.reader) return;
    if (!active(selection)) {
      finish(selection);
      return;
    }
    let reader;
    try {
      reader = new view.FileReader();
    } catch {
      return finish(selection);
    }
    selection.reader = reader;
    button.disabled = true;
    // Disabling the focused control may synchronously retire its recipient.
    if (pending !== selection || !selection.dialog.open || !active(selection)) return finish(selection);
    reader.onload = () => {
      if (pending !== selection) return;
      // close() clears open before the queued close event reaches us.
      if (!selection.dialog.open) return finish(selection);
      const bytes = reader.result;
      const beforeClose = cancellation;
      finish(selection);
      // Closing the dialog can synchronously restore focus and retire the target.
      if (cancellation === beforeClose && !pending && active(selection) &&
          bytes instanceof ArrayBuffer && bytes.byteLength === file.size) {
        deliver(selection.scope, {name: file.name, bytes});
      }
    };
    reader.onerror = reader.onabort = () => finish(selection);
    try {
      reader.readAsArrayBuffer(file);
    } catch {
      finish(selection);
    }
  }

  function drop(event) {
    if (!fileEvent(event)) return;
    const entry = hovered;
    hovered = undefined;
    if (!entry || pending || claimedDrops.has(event) || !active(entry)) return;
    // One physical drop can reach multiple bindings and ancestor zones.
    claimedDrops.add(event);
    const files = event.dataTransfer.files;
    if (files?.length !== 1) return;
    const file = files[0];
    if (!(file instanceof view.File) || file.size < 1 || file.size > maxBytes ||
        !file.name || file.name.length > 255 || file.name === "." || file.name === ".." ||
        /[\/\\:\p{Cc}\p{Cf}]/u.test(file.name)) return;

    const dialog = document.createElement("dialog");
    if (typeof dialog.showModal !== "function") return;
    dialog.setAttribute("aria-label", "Allow file attachment");
    const description = document.createElement("p");
    // Isolate each direction independently, including a right-to-left
    // filename in a left-to-right prompt. Preserve repeated spaces.
    description.setAttribute("style", "white-space: pre-wrap; overflow-wrap: anywhere");
    description.textContent = "Allow \u2068" + entry.scope.appId + "\u2069 to read “\u2068" + file.name + "\u2069”?";
    const accept = document.createElement("button");
    accept.textContent = "Allow attachment";
    const decline = document.createElement("button");
    decline.textContent = "Cancel";
    decline.autofocus = true;
    dialog.append(description, accept, decline);

    const selection = {...entry, dialog};
    pending = selection;
    selection.timer = view.setTimeout(() => finish(selection), entry.deadline - view.performance.now());
    accept.addEventListener("click", event => approve(event, selection, file, accept));
    decline.addEventListener("click", () => finish(selection));
    dialog.addEventListener("cancel", event => {
      event.preventDefault();
      finish(selection);
    });
    dialog.addEventListener("close", () => finish(selection));
    document.body.append(dialog);
    try {
      dialog.showModal();
    } catch {
      finish(selection);
    }
  }

  const options = {signal: listeners.signal};
  zone.addEventListener("dragenter", enter, options);
  zone.addEventListener("dragover", over, options);
  zone.addEventListener("dragleave", leave, options);
  zone.addEventListener("drop", drop, options);
  view.addEventListener("pagehide", cancel, options);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") cancel();
  }, options);
  return {
    cancel,
    dispose() {
      listeners.abort();
      cancel();
    },
  };
}
