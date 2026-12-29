// Spec: docs/product/features/FTR-ECO-005-independent-apps.md
// This disposable view owns only Rune's page-local draw state. No worker,
// install authority, package source or workspace access. Trial views are inert.
import init, {
  cavetto_web_commit_batch, cavetto_web_snapshot, cavetto_web_start, cavetto_web_validate_batches,
} from "./pkg/cavetto_rune_web_host.js";

function content(node, control, inputs) {
  const a = node.attrs ?? {};
  const ink = value => typeof value === "string" && value.trim().length > 0;
  if (node.type === "text") return ink(node.text);
  if (node.type !== "element") return false;
  const name = node.name.toLowerCase();
  switch (name) {
    case "button": case "btn": case "label": case "text": case "span": case "paragraph": case "p": {
      // Rune joins plain fragments. Mixed children use their own bounds,
      // and even a comment suppresses the parent's fallback text.
      if (node.children?.length) {
        return node.children.every(c => c.type === "text" || c.type === "comment") &&
          node.children.some(c => c.type === "text" && ink(c.text));
      }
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

// Accessibility roles and names are application-defined. Pair the actual
// Scene kinds with only the bounds from this completed Rune draw.
function visible(node, control, box, inputs) {
  if (!node || !control || control.states?.visible === false || node.attrs?.opacity === 0) return false;
  if (control.bounds && content(node, control, inputs)) {
    const {x, y, width, height} = control.bounds;
    const left = Math.max(0, x), right = Math.min(innerWidth, x + width);
    const top = Math.max(0, y), bottom = Math.min(innerHeight, y + height);
    if ([x,y,width,height].every(Number.isFinite) && right > left && bottom > top &&
        parent.document.elementFromPoint(box.left + (left + right) / 2,
          box.top + (top + bottom) / 2) === frameElement) return true;
  }
  const children = (node.children ?? []).filter(c => c.type !== "comment");
  return children.some((child, index) => visible(child, control.children?.[index], box, inputs));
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
  addEventListener("runepanic", fail, {once:true, signal:session.signal});
  addEventListener("pagehide", fail, {once:true, signal:session.signal});
  // A discarded iframe may never run the queued promise continuations.
  session.signal.addEventListener("abort", () => pending.forEach(release), {once:true});
  window.__cavettoWebHostOnEvents = (_, input) => {
    if (session.signal.aborted || pending.size >= 32) {
      input.free();
      if (!session.signal.aborted) fail();
      return;
    }
    pending.add(input);
    queue = queue.then(async () => {
      if (session.signal.aborted) return;
      let events;
      try { events = JSON.parse(input.resolve()); }
      catch { return; } // the input's painted origin was retired
      if (!events.length || events.some(event => event.scene_revision !== revision)) return;
      const turn = await session.dispatch(events);
      if (session.signal.aborted || !frameElement) return;
      if (turn.batches.length) revision = commitBatches(turn.batches, false).sceneRevision;
      if (revision !== turn.revision) fail();
    }).catch(fail).finally(() => release(input));
  };
  document.body.inert = false;
  document.body.style.pointerEvents = "auto";
}

function paint(module, epoch, batches, revision, session, signal) {
  let fail, settled = false;
  return new Promise((resolve, reject) => {
    fail = () => {
      settled = true;
      reject(Error("No current trial frame"));
    };
    if (signal?.aborted) return fail();
    signal?.addEventListener("abort", fail, {once:true});
    addEventListener("runepanic", fail, {once:true});
    addEventListener("pagehide", fail, {once:true});
    draw(resolve).catch(reject);
  }).finally(() => {
    settled = true;
    signal?.removeEventListener("abort", fail);
    removeEventListener("runepanic", fail);
    removeEventListener("pagehide", fail);
    window.__cavettoWebHostOnFrame = () => {};
  });

  async function draw(resolve) {
    await init({module_or_path:module});
    if (settled) return;
    if (!frameElement || !document.body || !innerWidth || !innerHeight) throw Error("Missing view");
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
    window.__cavettoWebHostOnEvents = (_, input) => input.free();
    window.__cavettoWebHostOnFrame = (seq, rev, hasBounds) => {
      if (Number(seq) <= lastFrame) return;
      lastFrame = Number(seq);
      if (!hasBounds || Number(rev) !== revision) return;
      requestAnimationFrame(() => {
        if (settled) return;
        try {
          if (!frameElement || document.visibilityState !== "visible") return fail();
          const snap = JSON.parse(cavetto_web_snapshot(true));
          if (snap.generation !== epoch || snap.sceneRevision !== revision ||
              snap.frameSeq !== Number(seq) || !document.querySelector("canvas[data-rune-canvas]")) return;
          if (visible(snap.sceneSnapshot, snap.gcp?.root, frameElement.getBoundingClientRect(), inputs)) {
            if (session && !session.signal.aborted) interactive(session, revision);
            resolve(snap.frameSeq);
          }
        } catch { fail(); }
      });
    };
    cavetto_web_start(innerWidth, innerHeight, BigInt(epoch));
    lastFrame = JSON.parse(cavetto_web_snapshot(false)).frameSeq;
    const receipt = commitBatches(batches, true);
    if (!receipt?.nodeCount || !revision || receipt.sceneRevision !== revision) fail();
  }
}

if (frameElement) frameElement.paintTrial = paint;
