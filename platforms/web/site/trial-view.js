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
  switch (node.name.toLowerCase()) {
    case "button": case "btn": case "label": case "text": case "span": case "paragraph": case "p":
      return ink(a.text) || ink(a.label) || node.children?.some(c => ink(c.text));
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

// Use the same revision-bound LocalInput handles as the main Web page.
// Queue resolution with the matching Worker turn so rapid editor input is
// rebased against the most recently committed scene, never another instance.
function interactive(session, revision) {
  let queue = Promise.resolve();
  let pending = 0;
  const fail = () => session.stop();
  addEventListener("runepanic", fail, {once:true});
  window.__cavettoWebHostOnEvents = (_, input) => {
    if (session.signal.aborted || pending >= 32) {
      input.free();
      if (!session.signal.aborted) fail();
      return;
    }
    pending++;
    queue = queue.then(async () => {
      if (session.signal.aborted) return;
      let events;
      try { events = JSON.parse(input.resolve()); }
      catch { return; } // the input's painted origin was retired
      if (!events.length || events.some(event => event.scene_revision !== revision)) return;
      const turn = await session.dispatch(events);
      if (session.signal.aborted || !frameElement) return;
      if (turn.batches.length) {
        cavetto_web_validate_batches(JSON.stringify(turn.batches), false);
        for (const batch of turn.batches) {
          const receipt = JSON.parse(cavetto_web_commit_batch(JSON.stringify(batch)));
          if (!receipt.ok) throw Error("Scene commit failed");
          revision = receipt.sceneRevision;
        }
      }
      if (revision !== turn.revision) fail();
    }).catch(fail).finally(() => {
      input.free();
      pending--;
    });
  };
  document.body.inert = false;
  document.body.style.pointerEvents = "auto";
}

async function paint(module, epoch, batches, revision, session) {
  await init({module_or_path:module});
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
  let fail, settled = false;
  return new Promise((resolve, reject) => {
    fail = () => reject(Error("No current trial frame"));
    addEventListener("runepanic", fail, {once:true});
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
    cavetto_web_validate_batches(JSON.stringify(batches), true);
    let receipt;
    for (const batch of batches) receipt = JSON.parse(cavetto_web_commit_batch(JSON.stringify(batch)));
    if (!receipt?.ok || !receipt.nodeCount || !revision || receipt.sceneRevision !== revision) fail();
  }).finally(() => {
    settled = true;
    removeEventListener("runepanic", fail);
    window.__cavettoWebHostOnFrame = () => {};
  });
}

if (frameElement) frameElement.paintTrial = paint;
