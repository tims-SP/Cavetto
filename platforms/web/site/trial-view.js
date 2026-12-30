// Spec: docs/product/features/FTR-ECO-005-independent-apps.md
// This disposable view owns only Rune's page-local draw state. No worker,
// install authority, package source or workspace access. Trial views are inert.
import init, {
  cavetto_web_commit_batch, cavetto_web_snapshot, cavetto_web_start, cavetto_web_validate_batches,
} from "./pkg/cavetto_rune_web_host.js";

function content(node, control, inputs, plainTextRuns) {
  const a = node.attrs ?? {};
  const ink = value => typeof value === "string" && value.trim().length > 0;
  if (node.type === "text") return ink(node.text);
  if (node.type !== "element") return false;
  const name = node.name.toLowerCase();
  switch (name) {
    case "button": case "btn": case "label": case "text": case "span": case "paragraph": case "p": {
      // Only the Scene can tell anonymous fragments from independently
      // rendered children. The diagnostic tree omits text attributes.
      if (node.children?.length) return plainTextRuns?.has(control.instanceId);
      const label = typeof a.label === "string" || Number.isFinite(a.label) ? String(a.label) : undefined;
      const text = typeof a.text === "string" ? a.text : undefined;
      return ink(name === "button" || name === "btn" ? label ?? text : text ?? label);
    }
    case "image": case "img": return ink(a.src) || ink(a.alt);
    case "input": case "textarea":
      return ink(a.value) || ink(a.placeholder) || inputs.has(control.instanceId);
    case "switch": case "checkbox": return true;
    default: return false;
  }
}

// Pair actual Scene kinds with this Rune draw's bounds. Rune omits fully
// transparent nodes after sampling Motion, which can override attrs.opacity.
function visible(node, control, box, inputs, plainTextRuns) {
  if (!node || !control || control.states?.visible === false) return false;
  if (control.bounds && content(node, control, inputs, plainTextRuns)) {
    const {x, y, width, height} = control.bounds;
    const left = Math.max(0, x), right = Math.min(innerWidth, x + width);
    const top = Math.max(0, y), bottom = Math.min(innerHeight, y + height);
    if ([x,y,width,height].every(Number.isFinite) && right > left && bottom > top &&
        parent.document.elementFromPoint(box.left + (left + right) / 2,
          box.top + (top + bottom) / 2) === frameElement) return true;
  }
  const children = (node.children ?? []).filter(c => c.type !== "comment");
  return children.some((child, index) => visible(child, control.children?.[index], box, inputs, plainTextRuns));
}

function commitBatches(batches, reset) {
  cavetto_web_validate_batches(JSON.stringify(batches), reset);
  let receipt;
  for (const batch of batches) {
    receipt = JSON.parse(cavetto_web_commit_batch(JSON.stringify(batch)));
    if (receipt?.ok !== true) throw Error("Scene commit failed");
  }
  return receipt;
}

// Rune can still deliver callbacks while a view is being removed.
function discardInput(_, input) { input.free(); }
function discardFrame() {}

// WindowProxy can survive a document swap. A queued draw or input belongs
// to the same attached iframe and document that started the presentation.
function ownsDocument(owner) {
  return owner?.isConnected && frameElement === owner && owner.contentWindow === window &&
    owner.contentDocument === document;
}

// Use the same revision-bound LocalInput handles as the main Web page.
// Queue resolution with the matching Worker turn so rapid editor input is
// rebased against the most recently committed scene, never another instance.
function interactive(session, revision) {
  let queue = Promise.resolve();
  const pending = new Set();
  const release = input => {
    if (pending.delete(input)) input.free();
  };
  const fail = () => session.stop();
  // Removal can detach the frame before the queued pagehide callback runs.
  const owner = frameElement;
  function current() {
    if (session.signal.aborted) return false;
    if (ownsDocument(owner)) return true;
    fail();
    return false;
  }
  if (!current()) throw Error("Retired view");
  addEventListener("runepanic", fail, {once:true, signal:session.signal});
  addEventListener("pagehide", fail, {once:true, signal:session.signal});
  function commit(turn) {
    if (!current() || !turn) return;
    if (turn.batches.length) revision = commitBatches(turn.batches, false).sceneRevision;
    if (revision !== turn.revision) fail();
  }
  // Claim the *current* physical gesture synchronously. Its activation
  // still needs the exact LocalInput and the Worker's direct button check.
  const capture = session.bindPicker?.(owner, () => {
    queue = queue.then(async () => {
      if (current()) commit(await session.poll());
    }).catch(fail);
  });
  function receive(json, input) {
    if (!current() || pending.size >= 32) {
      input.free();
      if (!session.signal.aborted) fail();
      return;
    }
    let gesture;
    try { gesture = capture?.(JSON.parse(json)); }
    catch { input.free(); fail(); return; }
    if (!current()) return input.free();
    pending.add(input);
    queue = queue.then(async () => {
      if (!current()) return;
      let events;
      try { events = JSON.parse(input.resolve()); }
      catch { return; } // the input's painted origin was retired
      if (!events.length || events.some(event => event.scene_revision !== revision)) return;
      if (current()) commit(await session.dispatch(events, gesture));
    }).catch(fail).finally(() => release(input));
  }
  if (!current()) throw Error("Retired view");
  window.__cavettoWebHostOnEvents = receive;
  // A discarded iframe may never run the queued promise continuations.
  session.signal.addEventListener("abort", () => {
    if (window.__cavettoWebHostOnEvents === receive) {
      window.__cavettoWebHostOnEvents = discardInput;
      if (document.body) {
        document.body.inert = true;
        document.body.style.pointerEvents = "none";
      }
    }
    pending.forEach(release);
  }, {once:true});
  document.body.inert = false;
  document.body.style.pointerEvents = "auto";
}

function paint(module, epoch, batches, revision, session, signal) {
  const owner = frameElement;
  const current = () => !signal?.aborted && !session?.signal.aborted && ownsDocument(owner);
  let fail, settled = false;
  let frameCheck, onFrame;
  function cancelCheck() {
    if (frameCheck !== undefined) cancelAnimationFrame(frameCheck);
    frameCheck = undefined;
  }
  // The parent removes the iframe in the same turn as abort.
  function finish(complete, value) {
    if (settled) return;
    settled = true;
    cancelCheck();
    signal?.removeEventListener("abort", fail);
    removeEventListener("runepanic", fail);
    removeEventListener("pagehide", fail);
    if (onFrame && window.__cavettoWebHostOnFrame === onFrame) window.__cavettoWebHostOnFrame = discardFrame;
    complete(value);
  }
  return new Promise((resolve, reject) => {
    fail = () => finish(reject, Error("No current trial frame"));
    if (!current()) return fail();
    signal?.addEventListener("abort", fail, {once:true});
    addEventListener("runepanic", fail, {once:true});
    addEventListener("pagehide", fail, {once:true});
    draw(frame => finish(resolve, frame)).catch(error => finish(reject, error));
  });

  async function draw(resolve) {
    await init({module_or_path:module});
    if (settled) return;
    if (!current() || !document.body || !innerWidth || !innerHeight) throw Error("Missing view");
    document.body.style.cssText = "margin:0;overflow:hidden;pointer-events:none";
    document.body.inert = true;
    const inputs = new Set();
    // GCP lists input as a possible action even on unbound fields. Only a
    // real input binding makes an otherwise empty editor usable.
    for (const batch of batches) {
      for (const [op, id, event, enabled] of batch) {
        if (op !== "event" || event !== "input") continue;
        const instance = "scene:" + id + ":rev:" + revision;
        if (enabled === true) inputs.add(instance);
        else inputs.delete(instance);
      }
    }
    let lastFrame = 0;
    window.__cavettoWebHostOnEvents = discardInput;
    onFrame = (seq, rev, hasBounds) => {
      if (settled || Number(seq) <= lastFrame) return;
      lastFrame = Number(seq);
      if (!hasBounds || Number(rev) !== revision) return cancelCheck();
      // Rune can draw again before this callback on every animation tick.
      // Check the newest matching frame without postponing the check.
      if (frameCheck !== undefined) return;
      frameCheck = requestAnimationFrame(() => {
        frameCheck = undefined;
        if (settled) return;
        try {
          if (!current() || document.visibilityState !== "visible") return fail();
          const snap = JSON.parse(cavetto_web_snapshot(true));
          if (snap.generation !== epoch || snap.sceneRevision !== revision ||
              snap.frameSeq !== lastFrame || !document.querySelector("canvas[data-rune-canvas]")) return;
          const runs = new Set(snap.plainTextRuns);
          if (visible(snap.sceneSnapshot, snap.gcp?.root, owner.getBoundingClientRect(), inputs, runs)) {
            if (!current()) return fail();
            if (session) interactive(session, revision);
            if (!current()) return fail();
            resolve(snap.frameSeq);
          }
        } catch { fail(); }
      });
    };
    window.__cavettoWebHostOnFrame = onFrame;
    cavetto_web_start(innerWidth, innerHeight, BigInt(epoch));
    lastFrame = JSON.parse(cavetto_web_snapshot(false)).frameSeq;
    const receipt = commitBatches(batches, true);
    if (!receipt?.nodeCount || !revision || receipt.sceneRevision !== revision) fail();
  }
}

if (frameElement) frameElement.paintTrial = paint;
