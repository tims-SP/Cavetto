// Spec: docs/product/features/FTR-ECO-005-independent-apps.md
// Production host only. Neither the Shell nor an app VM receives the bytes,
// public key, installation authority or trial receipt.
import { chooseLocalFile } from "./cavetto-local-file.js";
import { appStorage, validInstallation, validStorage } from "./app-storage.js";
import { reviewFont } from "./apps/releases.js";
import { loadApprovedEntry } from "./verify-app.js";

const MAX_PACKAGE = 32 * 1024 * 1024 + 64;
const hash = value => typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
const version = value => Number.isSafeInteger(value) && value > 0;

const validId = id => typeof id === "string" && id.length <= 128 &&
  /^[a-z0-9-]+(?:\.[a-z0-9-]+)+$/.test(id);

const covered = cp => reviewFont.ranges.some(([first, last]) => cp >= first && cp <= last);
let nameFace;

// Only a completed face belongs to the page. An abandoned review must not
// register a late decode or leave a rejected promise for the next selection.
async function prepareNameFace(session) {
  const signal = AbortSignal.any([session, AbortSignal.timeout(10000)]);
  const response = await fetch(reviewFont.url, {
    signal, mode:"same-origin", credentials:"omit", redirect:"error", integrity:reviewFont.integrity,
  });
  if (!response.ok) throw Error("Name font unavailable");
  const bytes = await response.arrayBuffer();
  signal.throwIfAborted();
  // FontFace.load does not accept an AbortSignal.
  const face = new FontFace("Cavetto Han", bytes);
  let stop;
  const cancelled = new Promise((_, reject) => {
    stop = () => reject(signal.reason);
    signal.addEventListener("abort", stop, {once:true});
  });
  try {
    await Promise.race([face.load(), cancelled]);
    signal.throwIfAborted();
    document.fonts.add(face);
    nameFace = face;
  } finally {
    signal.removeEventListener("abort", stop);
  }
}

// Selecting a package or publisher key never grants access to a feed.
function pickerNotice(capabilities, available, granted = false) {
  if (!capabilities.includes("file.picker")) return "";
  if (!available) return "File selection (file.picker) is unavailable to installed web apps.";
  return granted ? "Feed requests (file.picker) require a separate confirmation and choice each time."
    : "Feed requests (file.picker) are blocked. To allow them, use Settings → Privacy & security → Feed requests.";
}

function validConfirmation(release) {
  return version(release.epoch) && version(release.revision) && version(release.frame) &&
    (release.confirmedEpoch === undefined || (version(release.confirmedEpoch) && release.confirmedEpoch !== release.epoch));
}

function checkRecord(saved, id) {
  if (!validId(id) || saved?.schema !== 1 || saved.id !== id || !hash(saved.publisher) ||
      !Array.isArray(saved.publicKey) || saved.publicKey.length !== 32 ||
      !saved.publicKey.every(n => Number.isInteger(n) && n >= 0 && n <= 255) ||
      !version(saved.highest) || !hash(saved.digest)) throw Error("Invalid package record");
  const {active, state, candidate} = saved;
  if (saved.enabled !== undefined && typeof saved.enabled !== "boolean") throw Error("Invalid availability");
  const {retained, cleanup} = saved;
  if (retained !== undefined && (active !== null || !validInstallation(retained?.installation) ||
      retained.installation === saved.installation || !["a", "b"].includes(retained.slot) ||
      !version(retained.epoch) || !hash(retained.digest) || !version(retained.version) ||
      retained.version > saved.highest ||
      (retained.version === saved.highest && retained.digest !== saved.digest))) {
    throw Error("Invalid retained snapshot");
  }
  if (cleanup !== undefined) {
    const target = cleanup?.installation;
    if (candidate !== null || (target === null ? state !== "uninstalled" :
        !validInstallation(target) || target === saved.installation || target === retained?.installation)) {
      throw Error("Invalid cleanup");
    }
  }
  if (saved.installation !== undefined && !validInstallation(saved.installation)) {
    throw Error("Invalid installation");
  }
  if (active !== null && (!["a", "b"].includes(active?.slot) || !hash(active.digest) ||
      !version(active.version) || active.version > saved.highest ||
      (active.storage !== undefined && (!validStorage(active) || !validInstallation(saved.installation))) ||
      (active.picker !== undefined && (!["granted", "denied"].includes(active.picker) ||
        !validInstallation(saved.installation))) ||
      (state === "stable" && saved.installation !== undefined && !validStorage(active)) ||
      !validConfirmation(active) ||
      (active.version === saved.highest && active.digest !== saved.digest))) {
    throw Error("Invalid active release");
  }
  const previous = saved.previous;
  if (previous !== undefined && (!active || !validStorage(active) || !validInstallation(saved.installation) ||
      previous?.installation !== saved.installation || previous.slot !== (active.slot === "a" ? "b" : "a") ||
      !version(previous.version) || previous.version >= active.version ||
      !hash(previous.digest) || previous.digest === active.digest ||
      !validConfirmation(previous) || previous.epoch === active.epoch ||
      typeof previous.archived !== "boolean" || (candidate && (!previous.archived || candidate.epoch === previous.epoch)) ||
      previous.storage !== undefined || previous.picker !== undefined || previous.token !== undefined)) {
    throw Error("Invalid rollback release");
  }
  if (state === "pending" || state === "activating") {
    // Interrupted read-only trials from an older site have no private data.
    // They may be rolled back on reopen, never promoted or granted access.
    const legacy = saved.installation === undefined && candidate?.storage === undefined;
    if (candidate?.slot !== (active?.slot === "a" ? "b" : "a") ||
        candidate.digest !== saved.digest || candidate.version !== saved.highest ||
        (!legacy && (!validInstallation(saved.installation) || !validStorage(candidate))) ||
        !version(candidate.epoch) || candidate.epoch === active?.epoch ||
        typeof candidate.token !== "string" || !candidate.token) throw Error("Invalid trial");
  } else if (state !== (active ? "stable" : "uninstalled") || candidate !== null) {
    throw Error("Invalid install state");
  }
}

function checkSelection(saved, info, key) {
  if (saved == null) return;
  checkRecord(saved, info.id);
  if (saved.enabled === false || saved.cleanup || saved.publisher !== info.publisher ||
      !new Uint8Array(key).every((byte, i) => byte === saved.publicKey[i]) ||
      saved.candidate || info.version < saved.highest ||
      (info.version === saved.highest && saved.digest !== info.digest)) {
    throw Error("The selected release does not match this installation.");
  }
}

async function inspect(verify, digest, bytes, key, signal) {
  if (!(bytes instanceof ArrayBuffer) || bytes.byteLength <= 64 || bytes.byteLength > MAX_PACKAGE ||
      !(key instanceof ArrayBuffer) || key.byteLength !== 32) throw Error("Invalid package input");
  const result = await verify(new Uint8Array(bytes.slice(0)), new Uint8Array(key.slice(0)), signal);
  const info = typeof result === "string" ? JSON.parse(result) : result;
  if (!validId(info?.id) || typeof info.name !== "string" || !info.name.trim() ||
      !version(info.version) || !Array.isArray(info.capabilities) ||
      !info.capabilities.every(cap => typeof cap === "string") ||
      info.publisher !== await digest(key) || info.digest !== await digest(bytes)) {
    throw Error("Unverified package");
  }
  return info;
}

function settled(record, active = record.active) {
  const result = {...record, active, state:active ? "stable" : "uninstalled", candidate:null};
  if (!active?.storage) delete result.installation;
  if (!active) delete result.previous;
  if (active && record.retained) {
    result.cleanup = {installation:record.retained.installation};
    delete result.retained;
  }
  return result;
}

// The selection is the commit point on both backends. Until a tombstone or
// replacement is durable, no bytes of the previous installation are removed.
async function cleanupSlots(store, record) {
  const {id, cleanup, ...rest} = record;
  checkRecord(record, id);
  if (!cleanup || JSON.stringify(await store.read(id)) !== JSON.stringify(record)) {
    throw Error("Cleanup target changed");
  }
  await store.clearSlots(id, cleanup.installation, record.state === "uninstalled");
  if (JSON.stringify(await store.read(id)) !== JSON.stringify(record)) throw Error("Cleanup superseded");
  const complete = {id, ...rest};
  await store.select(id, complete);
  return complete;
}

async function reviewedInstallation(store, digest, expected, signal) {
  const {id} = expected;
  const row = await store.read(id);
  checkRecord(row, id);
  if (JSON.stringify(row) !== JSON.stringify(expected)) throw Error("Installation changed");
  const key = new Uint8Array(row.publicKey).buffer;
  if (await digest(key) !== row.publisher) throw Error("Publisher changed");
  signal.throwIfAborted();
  return {row, key};
}

async function verifiedRelease(store, digest, verify, row, release, key, signal) {
  const slot = release === row.previous && release.archived ? "previous" : release.slot;
  const bytes = await store.load(row.id, slot, MAX_PACKAGE);
  const info = await inspect(verify, digest, bytes, key, signal);
  if (info.id !== row.id || info.publisher !== row.publisher ||
      info.version !== release.version || info.digest !== release.digest) throw Error("Installed package changed");
  return {info, bytes};
}

// Called under the package selection lock both for review and again for
// confirmation. A prior slot alone is never evidence of a confirmed version.
async function reviewRollback(store, digest, verify, expected, signal) {
  const {row, key} = await reviewedInstallation(store, digest, expected, signal);
  if (!row.previous || row.state !== "stable" || row.enabled === false || row.cleanup) {
    throw Error("No rollback release");
  }
  const {info:active} = await verifiedRelease(store, digest, verify, row, row.active, key, signal);
  const {info, bytes} = await verifiedRelease(store, digest, verify, row, row.previous, key, signal);
  await requireSelection(store, row, signal);
  return {row, active, info, bytes};
}

function newEpoch() {
  const [high, low] = crypto.getRandomValues(new Uint32Array(2));
  return (high & 0xffff) * 2 ** 32 + low + 1;
}

async function rollback(store, digest, verify, expected, signal) {
  const {row, active, info, bytes} = await reviewRollback(store, digest, verify, expected, signal);
  const {id, previous} = row;
  const {slot, version, revision, frame} = previous;
  // Retain the original frame receipt separately from the new storage epoch.
  // No VM starts and no grant survives the switch.
  const restored = {slot, version, digest:info.digest, revision, frame,
    confirmedEpoch:previous.confirmedEpoch ?? previous.epoch, epoch:newEpoch(),
    storage:info.capabilities.includes("storage.app") ? "denied" : "not_requested", picker:"denied"};
  const next = {...row, active:restored};
  delete next.previous;
  checkRecord(next, id);
  const lease = await appStorage(store, row, active, signal);
  try {
    if (previous.archived) {
      await requireSelection(store, row, signal);
      if (await digest(await store.stage(id, slot, bytes)) !== info.digest) throw Error("Incomplete rollback");
    }
    await lease.stageRollback(restored);
    if (await digest(await store.load(id, slot, MAX_PACKAGE)) !== info.digest ||
        await digest(await store.load(id, row.active.slot, MAX_PACKAGE)) !== active.digest) {
      throw Error("Package changed during rollback");
    }
    await requireSelection(store, row, signal);
    // Only this pointer changes the selected release. The publisher, highest
    // version and digest of that highest version stay pinned.
    await store.select(id, next);
  } finally {
    await lease.close();
  }
}

async function changeInstallation(store, digest, verify, expected, action, signal) {
  if (action === "rollback") return rollback(store, digest, verify, expected, signal);
  const {row, key} = await reviewedInstallation(store, digest, expected, signal);
  const {id} = row;
  if (action === "retry" && row.cleanup) return cleanupSlots(store, row);
  if (row.cleanup || row.candidate) throw Error("Complete the pending operation first");
  if (row.active) {
    await verifiedRelease(store, digest, verify, row, row.active, key, signal);
  } else if (!row.retained || action !== "delete") throw Error("No installed app");
  await requireSelection(store, row, signal);
  if (action === "enable" || action === "disable") {
    return store.select(id, {...row, enabled:action === "enable"});
  }
  if (action !== "keep" && action !== "delete") throw Error("Unknown removal policy");
  const removed = settled(row, null);
  delete removed.enabled;
  delete removed.retained;
  removed.cleanup = {installation:null};
  if (action === "keep" && row.installation) {
    const {slot, epoch, digest, version} = row.active;
    removed.retained = {installation:row.installation, slot, epoch, digest, version};
  } else if (action === "delete") {
    removed.cleanup.installation = row.retained?.installation ?? row.installation ?? null;
  }
  checkRecord(removed, id);
  await store.select(id, removed);
  await cleanupSlots(store, removed);
}

async function discardTrial(store, record) {
  const {id, installation, candidate} = record;
  const restored = settled(record);
  if (!record.active) {
    // An interrupted reinstall has its own namespace. Never consume the
    // retained source or leave an untracked copy after a failed deletion.
    restored.cleanup = {installation:installation ?? null};
    checkRecord(restored, id);
    await store.select(id, restored);
    try { return await cleanupSlots(store, restored); }
    catch { return restored; }
  }
  // A crash may land after persisting the candidate copy but before selecting
  // it. Only discard that generation, never the previous confirmed slot.
  if (record.state === "activating" && validInstallation(installation)) {
    try {
      const saved = await store.readBusiness(id, installation, candidate.slot, 32 << 20);
      if (saved?.epoch === candidate.epoch && saved.digest === candidate.digest) {
        await store.dropBusiness(id, installation, candidate.slot);
      }
    } catch {
      // A stale inactive copy is unreachable. A retry replaces it in full.
    }
  }
  await store.select(id, restored);
  return restored;
}

// Reopen under the workspace single-writer lock. The previous pointer, if
// any, is the only eligible release. A crash cannot turn a trial into consent.
async function recover(store, verify, digest, id) {
  if (!validId(id)) throw Error("Invalid application directory");
  let record = await store.read(id);
  if (record == null) return null; // orphaned staging slot before first selection
  checkRecord(record, id);
  const key = new Uint8Array(record.publicKey).buffer;
  if (await digest(key) !== record.publisher) throw Error("Publisher pin mismatch");
  if (record.candidate) record = await discardTrial(store, record);
  if (!record.active) return record.cleanup || record.retained ? {record} : null;
  const {slot, version, digest:expected} = record.active;
  const bytes = await store.load(id, slot, MAX_PACKAGE);
  const info = await inspect(verify, digest, bytes, key);
  if (info.id !== id || info.version !== version || info.digest !== expected) {
    throw Error("Active release mismatch");
  }
  return {record, info};
}

// Only the trusted render adapter holds issue(). A plain object echoed from
// the VM, even with visible:true or a matching token, cannot be a receipt.
async function confirmedTrial(trial, candidate, info, signal, storage) {
  const {id} = info;
  let receipt;
  const {token, digest, epoch} = candidate;
  const issue = proof => {
    signal.throwIfAborted();
    if (receipt || proof?.token !== token || proof.id !== id || proof.digest !== digest ||
        proof.epoch !== epoch || !version(proof.revision) || !version(proof.frame)) throw Error("Wrong trial frame");
    receipt = Object.freeze({token, id, digest, epoch, revision:proof.revision, frame:proof.frame});
    return receipt;
  };
  const proof = await trial(token, signal, issue, info, epoch, storage);
  if (!receipt || proof !== receipt) throw Error("No host-confirmed first frame");
  return {epoch, revision:receipt.revision, frame:receipt.frame};
}

async function requireSelection(store, record, signal) {
  const current = await store.read(record.id);
  signal.throwIfAborted();
  if (JSON.stringify(current) !== JSON.stringify(record)) throw Error("Installation changed");
}

// A new trial reuses the inactive slot. Preserve the last confirmed rollback
// package before touching it. Private data never comes from that old slot.
async function preservePrevious(store, record, digest, signal) {
  const previous = record?.previous;
  if (!previous || previous.archived) return record;
  const {id} = record;
  let bytes;
  try { bytes = await store.load(id, previous.slot, MAX_PACKAGE); }
  catch (error) {
    if (error?.name !== "NotFoundError" && error?.code !== "OVERSIZED_PACKAGE") throw error;
  }
  const archived = {...record};
  if (bytes instanceof ArrayBuffer && bytes.byteLength > 64 && bytes.byteLength <= MAX_PACKAGE &&
      await digest(bytes) === previous.digest) {
    await requireSelection(store, record, signal);
    const copy = await store.stage(id, "previous", bytes);
    if (await digest(copy) !== previous.digest) throw Error("Incomplete rollback package");
    archived.previous = {...previous, archived:true};
  } else {
    // A missing or damaged fallback cannot authorize rollback, but must
    // not permanently prevent a newer signed release from being installed.
    delete archived.previous;
  }
  await requireSelection(store, record, signal);
  await store.select(id, archived);
  return archived;
}

async function install(store, digest, verify, trial, selection, signal, committing) {
  const {bytes, key, info} = selection;
  const {id, publisher, version} = info;
  const previous = await store.read(id);
  checkSelection(previous, info, key);
  if (JSON.stringify(previous) !== selection.snapshot) throw Error("Selection changed");
  if (previous?.active?.digest === info.digest) throw Error("Already installed");
  const slot = previous?.active?.slot === "a" ? "b" : "a";
  signal.throwIfAborted();
  const source = await preservePrevious(store, previous, digest, signal);
  if (source !== previous) await requireSelection(store, source, signal);
  signal.throwIfAborted();
  const staged = await store.stage(id, slot, bytes);
  if (await digest(staged) !== info.digest) throw Error("Incomplete package");
  const epoch = newEpoch();
  if (epoch === previous?.active?.epoch) throw Error("Repeated trial generation");
  const storage = !info.capabilities.includes("storage.app") ? "not_requested" :
    selection.allowStorage === true ? "granted" : "denied";
  const installation = previous?.active && previous.installation || crypto.randomUUID();
  const candidate = {slot, version, digest:info.digest, token:crypto.randomUUID(), epoch, storage};
  const record = {schema:1, id, publisher, installation, publicKey:Array.from(new Uint8Array(key)),
    highest:version, digest:info.digest, active:previous?.active ?? null, state:"pending", candidate};
  if (previous?.retained) record.retained = previous.retained;
  if (source?.previous) record.previous = source.previous;
  checkRecord(record, id);
  if (JSON.stringify(await store.read(id)) !== JSON.stringify(source)) throw Error("Installation changed");
  signal.throwIfAborted();
  await store.select(id, record);
  let lease;
  try {
    const checked = await inspect(verify, digest, staged, key, signal);
    if (checked.id !== id || checked.version !== version || checked.digest !== info.digest) {
      throw Error("Staged release changed");
    }
    signal.throwIfAborted();
    const activating = {...record, state:"activating"};
    await store.select(id, activating);
    signal.throwIfAborted();
    lease = await appStorage(store, activating, checked, signal);
    const painted = await confirmedTrial(trial, candidate, checked, signal, lease.invoke);
    await lease.stage();
    const current = await store.read(id);
    checkRecord(current, id);
    if (JSON.stringify(current) !== JSON.stringify(activating) ||
        current.state !== "activating" || current.candidate.token !== candidate.token ||
        current.candidate.epoch !== painted.epoch || current.candidate.storage !== storage ||
        current.installation !== installation || current.enabled === false ||
        current.publisher !== publisher || current.digest !== info.digest ||
        current.highest !== version || current.candidate.slot !== slot ||
        await digest(await store.load(id, slot, MAX_PACKAGE)) !== info.digest) {
      throw Error("Stale trial");
    }
    signal.throwIfAborted();
    committing();
    const stable = settled(record, {slot, version, digest:info.digest, storage, ...painted});
    // Only an earlier confirmed release of this installation can be restored.
    // Never save permissions, candidate tokens or an unselected package.
    if (previous?.installation === installation && validStorage(previous.active)) {
      const prior = previous.active;
      stable.previous = {installation, archived:false, slot:prior.slot, version:prior.version,
        digest:prior.digest, epoch:prior.epoch, revision:prior.revision, frame:prior.frame};
      if (prior.confirmedEpoch !== undefined) stable.previous.confirmedEpoch = prior.confirmedEpoch;
    }
    checkRecord(stable, id);
    await store.select(id, stable);
    if (stable.cleanup) {
      // A cleanup failure cannot undo a successful installation. The manager
      // retains the exact retired namespace for an explicit retry.
      try { await cleanupSlots(store, stable); }
      catch { return false; }
    }
    return true;
  } catch (error) {
    const current = await store.read(id);
    if (current?.candidate?.token === candidate.token) {
      checkRecord(current, id);
      await discardTrial(store, current);
    }
    throw error;
  } finally { await lease?.close(); }
}

// Only the host holds invoke. The WASI callback receives the scope to echo,
// never a grant handle, installation token, store or first-frame issuer.
function storageBoot(record, entry, generation, invoke, signal) {
  const {info, source_digest} = entry;
  const {id, version, publisher, digest} = info;
  const {installation, candidate, active} = record;
  const release = candidate ?? active;
  if (release.storage !== "granted") return {};
  if (!info.capabilities.includes("storage.app") || typeof invoke !== "function" ||
      !validInstallation(installation)) throw Error("Missing private storage session");
  const scope = Object.freeze({id, publisher, digest, installation, generation});
  let next = 1;
  return {
    storage:{scope, source_digest, version, granted:true},
    async installedStorage(request, worker) {
      const {sequence, scope:claimed, action, args} = request;
      if (signal.aborted || worker.aborted || request.id !== "storage.app" ||
          !Number.isSafeInteger(sequence) || sequence !== next ||
          Object.keys(scope).some(k => claimed?.[k] !== scope[k]) ||
          (action !== "get" && (candidate || action !== "set"))) return {status:"denied"};
      next++;
      const result = await invoke({id:"storage.app", action, args}, worker);
      if (signal.aborted || worker.aborted) return {status:"denied"};
      return {scope, sequence, result};
    },
  };
}

// Core rechecks the exact slot and digest under the selection lock. Each
// Worker needs a fresh generation, including a stable reopen without a token.
async function trialBundle(store, approved, token, signal, generation, invoke) {
  const entry = await loadApprovedEntry(store, {...approved, token}, signal);
  const {info} = entry;
  if (info.name !== approved.name ||
      JSON.stringify(info.capabilities) !== JSON.stringify(approved.capabilities)) {
    throw Error("Verified entry does not match the approved release");
  }
  const record = await store.read(info.id);
  signal.throwIfAborted();
  checkRecord(record, info.id);
  const trial = token !== undefined;
  const release = trial ? record.candidate : record.active;
  if (!version(generation) || record.publisher !== info.publisher || record.enabled === false ||
      record.state !== (trial ? "activating" : "stable") ||
      release?.version !== info.version || release.digest !== info.digest ||
      (trial && (release.token !== token || release.epoch !== generation))) {
    throw Error("Retired release");
  }
  return {
    ...storageBoot(record, entry, generation, invoke, signal),
    manifest:JSON.stringify({artifact_id:info.id, version:info.version, build_profile:"release",
      capabilities:info.capabilities, artifact_digest:entry.source_digest, code_revision:entry.code_revision,
      framework:"solid", artifact_format:"source_js"}),
    source:entry.source,
  };
}

// A single private, disposable draw target. The main Rune page retains
// its eight live surface namespaces. Only local mutations reach the view.
function render(view, status, module, epoch, batches, revision, signal, session) {
  return new Promise((resolve, reject) => {
    signal.throwIfAborted();
    function detach() {
      view.onload = view.onerror = null;
      signal.removeEventListener("abort", stop);
    }
    function stop() {
      detach();
      reject(Error("Trial cancelled"));
    }
    async function load() {
      // Claim this document once, before painting can yield to another load.
      if (view.onload !== load) return;
      view.onload = null;
      try {
        signal.throwIfAborted();
        const paint = view.paintTrial;
        delete view.paintTrial;
        const frame = await paint(module, epoch, batches, revision, session, signal);
        detach();
        resolve(frame);
      } catch { stop(); }
    }
    signal.addEventListener("abort", stop, {once:true});
    try {
      view.onload = load;
      view.onerror = stop;
      view.srcdoc = '<!doctype html><meta charset="utf-8"><script type="module" src="/trial-view.js"></script>';
      status.after(view);
      view.scrollIntoView({block:"nearest"});
    } catch (error) {
      detach();
      reject(error);
    }
  });
}

// The signed release has already been opened under the package lock. Recheck
// that same installation after asynchronous choices, reads and queued delivery.
// Parsing stays in the production Reader worker. No path or file name goes
// to the installed application or to a development bridge.
function feedSession(store, row, bundle, generation, signal, mounted, parseFeed) {
  const {id, publisher, installation, active} = row;
  const manifest = JSON.parse(bundle.manifest);
  if (row.state !== "stable" || row.enabled === false || !validInstallation(installation) ||
      active.picker !== "granted" || generation === active.epoch || manifest.artifact_id !== id ||
      manifest.version !== active.version || !manifest.capabilities.includes("file.picker")) {
    throw Error("Missing signed picker session");
  }
  const snapshot = JSON.stringify(row);
  const live = () => !signal.aborted && mounted();
  async function current() {
    if (!live()) return false;
    const latest = await store.read(id);
    return live() && JSON.stringify(latest) === snapshot;
  }
  let pending, notify;
  const denied = {ok:false, code:"DENIED"};
  return {
    signal, current,
    grant:{protocol:1, scope:{id, publisher, installation, digest:active.digest, generation},
      version:active.version, source_digest:manifest.artifact_digest},
    bind(wake) { notify = wake; },
    wake() { if (live()) notify?.(); },
    async request({action, requestId, kind, text}, deadline) {
      if (action === "cancel") {
        if (pending === requestId) pending = undefined;
        return {ok:true};
      }
      if (kind !== "feed" || !version(requestId) || deadline.aborted) return denied;
      if (action === "begin") {
        if (pending !== undefined) return {ok:false, code:"BUSY"};
        pending = requestId;
        if (await current() && !deadline.aborted && document.visibilityState === "visible") return {ok:true};
        pending = undefined;
        return denied;
      }
      if (action !== "finish" || pending !== requestId) return denied;
      try {
        if (!await current() || deadline.aborted) return denied;
        const records = await parseFeed(text, deadline);
        if (!Array.isArray(records) || !records.length) return {ok:false, code:"INVALID_CONTENT"};
        return await current() && !deadline.aborted ? {ok:true} : denied;
      } catch (error) {
        return {ok:false, code:deadline.aborted ? "TIMEOUT" :
          error?.code === "INVALID_FILE" ? "INVALID_CONTENT" : "IO_ERROR"};
      } finally { pending = undefined; }
    },
  };
}

export function packageReview(store, digest, {
  verify, catalog, open, hostModule, parseFeed, trackPicker, pickerProtocol, track = task => task,
}) {
  const dialog = document.querySelector("#package-review");
  if (!dialog?.showModal || self !== top) return null;
  // The next workspace recovers installations at startup. Do not hand it
  // the writer lock while a previous package or private write is draining.
  const select = (options, run) => track(navigator.locks.request("cavetto-package-selection", options, run));
  const file = dialog.querySelector("#package-file");
  const key = dialog.querySelector("#package-key");
  const approve = dialog.querySelector("#package-approve");
  const denyStorage = dialog.querySelector("#package-deny-storage");
  const close = dialog.querySelector("#package-close");
  const status = dialog.querySelector('[role="status"]');
  const details = dialog.querySelector("dl");
  const list = dialog.querySelector("#package-list");
  const browse = dialog.querySelector("#package-browse");
  const offers = dialog.querySelector("#package-catalog");
  const confirm = dialog.querySelector("#package-confirm");
  const cancelAction = dialog.querySelector("#package-cancel");
  // Keep installation IDs, retained data pointers and confirmation snapshots
  // private to the host. The Shell receives only the installed projection.
  const managed = new Map();
  let session, view;
  const trial = open && hostModule ? startTrial : null;
  const canConfirmFeed = !!(trial && globalThis.isSecureContext && navigator.userActivation &&
    typeof parseFeed === "function" && typeof trackPicker === "function" &&
    document.querySelector("#cavetto-picker-dialog")?.showModal);
  // Catalog recovery precedes the Shell's first turn. A previous Worker can
  // still open an app, but cannot receive a picker grant or advertise access.
  const feedPicker = () => canConfirmFeed && pickerProtocol?.() === 1;
  async function startTrial(token, signal, issue, info, epoch, installedStorage) {
    const bundle = await trialBundle(store, info, token, signal, epoch, installedStorage);
    signal.throwIfAborted();
    const vm = await open(bundle, {signal});
    try {
      signal.throwIfAborted();
      vm.signal.throwIfAborted();
      const {batches, revision} = vm.initial;
      if (!batches.length || !vm.fitsMailbox(batches)) throw Error("Invalid trial scene");
      view = document.createElement("iframe");
      view.title = info.name + " · first frame";
      view.tabIndex = -1;
      details.hidden = true;
      const frame = await render(view, status, hostModule, epoch, batches, revision,
        AbortSignal.any([signal, vm.signal]));
      signal.throwIfAborted();
      vm.signal.throwIfAborted();
      if (!dialog.open || !view?.isConnected || document.visibilityState !== "visible") {
        throw Error("Trial closed");
      }
      return issue({token, id:info.id, digest:info.digest, frame, epoch, revision});
    } finally {
      vm.close();
    }
  }
  function finish() {
    session?.abort();
    session = undefined;
    view?.remove();
    view = undefined;
    if (dialog.open) dialog.close();
    list.replaceChildren();
    offers?.replaceChildren();
    details.replaceChildren();
    status.textContent = "";
  }
  function show() {
    if (active || session || dialog.open) return;
    session = new AbortController();
    const {signal} = session;
    let choice, bytes, candidate, busy = false, committing = false;
    let pendingAction, listing;
    const available = browse && offers && trial && typeof catalog === "function" && typeof verify === "function";
    const on = (node, event, fn) => node.addEventListener(event, fn, {signal});
    const direct = event => event.isTrusted && event.button === 0 && dialog.open && !busy &&
      !signal.aborted && document.visibilityState === "visible" && navigator.userActivation?.isActive;
    function reset(message, complete = false) {
      if (!complete) {
        view?.remove();
        view = undefined;
      }
      bytes = candidate = pendingAction = listing = undefined;
      hideCatalog();
      if (available && !complete) {
        browse.textContent = "Browse site apps";
        browse.hidden = false;
      }
      busy = committing = close.disabled = false;
      details.replaceChildren();
      details.hidden = key.hidden = approve.hidden = denyStorage.hidden = true;
      file.hidden = complete;
      confirm.hidden = cancelAction.hidden = true;
      list.hidden = complete || !managed.size;
      list.replaceChildren();
      if (!list.hidden) {
        for (const item of managed.values()) showRow(item);
      }
      status.textContent = !complete && review.incomplete
        ? (message + " Some installed packages could not be verified.").trim() : message;
    }
    function describe(label, value) {
      const term = document.createElement("dt"), entry = document.createElement("dd");
      term.textContent = label;
      entry.textContent = value;
      details.append(term, entry);
      return entry;
    }
    function showRow({record, info}) {
      const {id, active, retained, cleanup} = record;
      const row = document.createElement("article");
      const title = document.createElement("h3");
      const subtitle = document.createElement("p");
      const controls = document.createElement("div");
      title.textContent = info?.name ?? id;
      subtitle.textContent = (active ? id + " · v" + active.version + " · " +
        (record.enabled === false ? "Disabled" : "Enabled") :
        retained ? "Uninstalled · Private data kept" : "Uninstalled") +
        (cleanup ? " · Cleanup incomplete" : "");
      row.append(title, subtitle, controls);
      list.append(row);
      function add(action, label, prompt) {
        const button = document.createElement("button");
        button.type = "button";
        button.dataset.action = action;
        button.textContent = label;
        controls.append(button);
        button.addEventListener("click", async event => {
          if (!direct(event) || !button.isConnected || list.hidden) return;
          list.hidden = file.hidden = true;
          hideCatalog();
          let target;
          if (action === "rollback") {
            busy = true;
            status.textContent = "Checking the installed and previous signed releases…";
            try {
              target = await select({ifAvailable:true}, async lock => {
                if (!lock || signal.aborted) return;
                return (await reviewRollback(store, digest, verify, record, signal)).info;
              });
              if (signal.aborted) return;
              if (!target) return reset("Close the running app and try again.");
            } catch {
              if (!signal.aborted) reset("Could not verify both releases. Reopen Manage packages to check the current version. No changes made.");
              return;
            } finally {
              busy = false;
            }
          }
          pendingAction = {record, action};
          if (info) describe("App", info.name);
          describe("App ID", id);
          describe("Version", String(active?.version ?? retained?.version ?? record.highest));
          describe("Publisher fingerprint (SHA-256)", record.publisher);
          if (target) {
            describe("Return to", target.name + " · v" + target.version);
            describe("Previous package digest (SHA-256)", target.digest);
            describe("Requested permissions", target.capabilities.join(", ") || "None");
            describe("Minimum version for future installs", String(record.highest));
            describe("Permissions after rollback", "None. Review access again in Settings.");
          }
          details.hidden = confirm.hidden = cancelAction.hidden = false;
          confirm.dataset.action = action;
          confirm.textContent = label;
          status.textContent = prompt;
          cancelAction.focus();
        });
      }
      if (cleanup) {
        add("retry", "Retry cleanup", "Finish the previous cleanup. Files in Cavetto Home stay untouched.");
        return;
      }
      if (active) {
        if (record.enabled === false) add("enable", "Enable", "Allow this app to open again with its existing permissions?");
        else add("disable", "Disable", "Prevent this app from opening? Its private data and permissions will be kept.");
        if (record.previous && record.enabled !== false) {
          add("rollback", "Return to v" + record.previous.version,
            "Switch to this release and keep the latest private data? Older versions may not understand newer data.");
        }
        add("keep", "Uninstall and keep data", "Remove the app and its permissions? Reinstall from the same publisher to use the saved data again.");
      }
      add("delete", active ? "Uninstall and delete data" : "Delete retained data",
        "Permanently delete this app’s private data" + (active ? " and uninstall it" : "") +
        "? This cannot be undone. Files in Cavetto Home will be kept.");
    }
    on(cancelAction, "click", event => {
      if (direct(event) && pendingAction) reset("No changes made.");
    });
    on(confirm, "click", async event => {
      if (!direct(event) || !pendingAction) return;
      const {record, action} = pendingAction;
      busy = committing = close.disabled = true;
      confirm.hidden = cancelAction.hidden = true;
      status.textContent = "Saving changes…";
      let message = "Close the running app and try again.";
      try {
        await select({ifAvailable:true}, async lock => {
          if (!lock || signal.aborted) return;
          try {
            await changeInstallation(store, digest, verify, record, action, signal);
            message = {enable:"App enabled.", disable:"App disabled.", keep:"Uninstalled. Private data kept.",
              delete:"Private data deleted.", retry:"Cleanup finished.",
              rollback:"Restored the previous version. Private data kept. Permissions are off."}[action];
          } catch {
            message = action === "rollback"
              ? "Could not confirm the rollback. Check the installed version and available browser storage before trying again."
              : "Could not confirm the change. Check the current app status and try again.";
          }
          await review.recover();
          if (managed.get(record.id)?.record.cleanup) message = "Cleanup incomplete. Choose Retry cleanup.";
          review.onchange?.();
        });
      } catch {
        message = "Could not open the package manager. Close this window and try again.";
      }
      if (!signal.aborted) reset(message);
    });
    function hideCatalog() {
      if (browse) browse.hidden = true;
      if (offers) {
        offers.hidden = true;
        offers.replaceChildren();
      }
    }
    function askForKey(data, entry) {
      bytes = data;
      listing = entry;
      busy = false;
      file.hidden = true;
      key.hidden = false;
      status.textContent = "Choose the publisher’s independently obtained .pub file.";
      key.focus();
    }
    if (available) on(browse, "click", async event => {
      if (!direct(event) || browse.hidden || file.hidden) return;
      if (!offers.hidden) return reset("");
      busy = true;
      list.hidden = file.hidden = browse.hidden = true;
      status.textContent = "Reading this site’s app catalog. Close to cancel.";
      try {
        const rows = await track(catalog(signal));
        if (signal.aborted) return;
        if (!rows.length) return reset("This site has no packages available.");
        const note = document.createElement("p");
        note.textContent = "These listings are unverified. Each download needs an independent publisher key before installation.";
        offers.append(note);
        for (const {info, download} of rows) {
          const row = document.createElement("article");
          const title = document.createElement("h3");
          const subtitle = document.createElement("p");
          const button = document.createElement("button");
          title.textContent = info.name;
          subtitle.textContent = info.id + " · v" + info.version;
          button.type = "button";
          button.textContent = "Download package";
          button.setAttribute("aria-label", "Download " + subtitle.textContent);
          button.addEventListener("click", async click => {
            if (!direct(click) || offers.hidden || !button.isConnected || !offers.contains(button)) return;
            busy = true;
            hideCatalog();
            file.hidden = true;
            status.textContent = "Downloading the selected package. Close to cancel.";
            try {
              const data = await track(download());
              // Download consent ends here. The independent key and trial
              // still have to match the exact selection before installation.
              if (!signal.aborted) askForKey(data, info);
            } catch {
              if (!signal.aborted) reset("Could not download the selected release. Try again or choose a package file.");
            }
          });
          row.append(title, subtitle, button);
          offers.append(row);
        }
        busy = offers.hidden = file.hidden = browse.hidden = false;
        browse.textContent = "Back to packages";
        status.textContent = "";
        offers.scrollTop = 0;
        browse.focus();
      } catch {
        if (!signal.aborted) reset("This site’s catalog is unavailable. Try again or choose a package file.");
      }
    });
    async function pick(event, isKey) {
      if (!direct(event) || isKey !== Boolean(bytes) || candidate || pendingAction) return;
      hideCatalog();
      list.hidden = true;
      const extension = isKey ? "pub" : "cavetto";
      choice = chooseLocalFile(() => direct(event), [extension]);
      busy = true;
      const selected = await choice.result;
      if (signal.aborted) return;
      if (!selected.file) return reset(selected.code === "CANCELLED"
        ? "Selection cancelled." : "Could not open the file chooser. Try again.");
      const input = selected.file;
      if (!input.name.toLowerCase().endsWith("." + extension) ||
          (isKey ? input.size !== 32 : input.size <= 64 || input.size > MAX_PACKAGE)) {
        return reset(isKey ? "Choose a 32-byte public key." : "Choose a valid signed .cavetto package within the size limit.");
      }
      if (typeof verify !== "function") {
        return reset("Package verification is unavailable in this build. Nothing was installed.");
      }
      const data = await input.arrayBuffer();
      if (signal.aborted) return;
      if (data.byteLength !== input.size) throw Error("File changed");
      if (!isKey) return askForKey(data);
      status.textContent = "Verifying the signed release…";
      const info = await inspect(verify, digest, bytes, data, signal);
      if (signal.aborted) return;
      if (listing && (info.id !== listing.id || info.version !== listing.version ||
          info.name !== listing.name || info.publisher !== listing.publisher || info.digest !== listing.digest ||
          info.capabilities.length !== listing.capabilities.length ||
          info.capabilities.some((cap, i) => cap !== listing.capabilities[i]))) {
        return reset("The signed release differs from the selected listing. Nothing was installed.");
      }
      const current = await store.read(info.id);
      checkSelection(current, info, data);
      if (signal.aborted) return;
      if (current?.active?.digest === info.digest) return reset("This release is already installed.");
      const snapshot = JSON.stringify(current);
      const characters = Array.from(info.name, c => c.codePointAt(0));
      // Shared punctuation such as curly quotes must not make the Han face
      // a prerequisite for reviewing an otherwise Latin name.
      // The pinned face also covers ideographic zero and fullwidth letters and digits.
      const usesHan = characters.some(cp => covered(cp) && /[\p{L}\p{N}]/u.test(String.fromCodePoint(cp)));
      if (usesHan && !nameFace) {
        key.hidden = true;
        status.textContent = "Preparing the app name. Close to cancel.";
        try {
          await prepareNameFace(signal);
        } catch {
          if (!signal.aborted) reset("Could not load the app name font. Reconnect and choose the package again. Nothing was installed.");
          return;
        }
        if (signal.aborted) return;
        if (JSON.stringify(await store.read(info.id)) !== snapshot) throw Error("Selection changed");
        if (signal.aborted) return;
      }
      candidate = {info, bytes, key:data, snapshot};
      const name = describe("Application", info.name);
      if (usesHan) name.className = "signed-name";
      describe("ID", info.id);
      if (current?.active) {
        describe("Installed version", String(current.active.version));
        if (validStorage(current.active)) {
          describe("Installed private storage", current.active.storage.replace("_", " "));
        }
      }
      describe("Version", String(info.version));
      describe("Publisher fingerprint (SHA-256)", info.publisher);
      describe("Package digest (SHA-256)", info.digest);
      describe("Requested permissions", info.capabilities.join(", ") || "None");
      details.hidden = false;
      key.hidden = true;
      busy = false;
      // Start reading at the signed identity. Focusing a footer action here
      // can scroll the name and publisher out of a compact dialog.
      name.tabIndex = -1;
      name.focus();
      const picker = pickerNotice(info.capabilities, feedPicker());
      if (typeof trial !== "function") {
        status.textContent = "This build cannot safely start an installation trial. Nothing was installed." + (picker ? " " + picker : "");
        return;
      }
      const asksStorage = info.capabilities.includes("storage.app");
      approve.textContent = asksStorage ? "Trust, allow storage and install" : "Trust publisher and install";
      denyStorage.hidden = !asksStorage;
      status.textContent = "Check the fingerprint against the publisher’s trusted record before installing." +
        (characters.some(cp => cp > 127 && (!usesHan || !covered(cp))) ? " If you can’t read the full app name, close this window." : "") +
        (current?.retained ? " Saved private data will be restored. Choose its access again." : "") +
        (asksStorage ? " Allowing storage lets this version read and save private app data, including data from earlier versions." : "") +
        (picker ? " " + picker + " Choosing the package and key gives the app no access to your files." : "") +
        (info.capabilities.some(id => id !== "storage.app" && id !== "file.picker")
          ? " Other requested permissions are unavailable." : "");
      approve.hidden = false;
    }
    for (const button of [file, key]) on(button, "click", event => {
      pick(event, button === key).catch(() => {
        if (!signal.aborted) reset("Could not verify this file, publisher or version. Nothing was installed.");
      });
    });
    for (const button of [approve, denyStorage]) on(button, "click", async event => {
      if (!direct(event) || !candidate || approve.hidden || typeof trial !== "function") return;
      if (button.hidden) return;
      candidate.allowStorage = button === approve;
      busy = true;
      denyStorage.hidden = approve.hidden = true;
      status.textContent = "Checking the first frame. Close to cancel.";
      try {
        const deadline = AbortSignal.any([signal, AbortSignal.timeout(30000)]);
        const cleaned = await select({signal:deadline}, async () => {
          try {
            return await install(store, digest, verify, trial, candidate, deadline, () => {
              committing = close.disabled = true;
              status.textContent = "Finishing installation…";
            });
          } finally {
            // Recovery may retire an interrupted candidate. Never scan during
            // another writer's trial, including after a lock acquisition timeout.
            await review.recover();
            review.onchange?.();
          }
        });
        if (!signal.aborted) reset(cleaned ? "Installed. This is a read-only view of the first frame."
          : "Installed. Reopen Manage packages to retry cleanup of the previous copy.", true);
      } catch {
        if (!signal.aborted) reset("Could not confirm installation. Check the app status and try again.");
      }
    });
    signal.addEventListener("abort", () => choice?.cancel(), {once:true});
    on(close, "click", () => { if (!committing) finish(); });
    on(dialog, "cancel", event => { event.preventDefault(); if (!committing) finish(); });
    on(dialog, "keydown", event => event.stopPropagation());
    on(window, "pagehide", finish);
    on(window, "runepanic", finish);
    reset("");
    try { dialog.showModal(); }
    catch (error) { finish(); throw error; }
  }
  const appDialog = document.querySelector("#installed-app");
  let active;
  function closeApp() {
    active?.abort();
    active = undefined;
    appDialog?.querySelector("iframe")?.remove();
    if (appDialog?.open) appDialog.close();
  }

  function showInstalled(item, reviewCapability) {
    if (active || session || !item?.enabled || !appDialog || appDialog.open) return;
    const reviewOnly = !!reviewCapability;
    const capability = reviewCapability || "storage.app";
    const pickerReview = capability === "file.picker";
    const controller = new AbortController();
    active = controller;
    const {signal} = controller;
    const status = appDialog.querySelector('[role="status"]');
    const permission = appDialog.querySelector("#installed-permission");
    const cancel = appDialog.querySelector("#installed-cancel");
    const close = appDialog.querySelector("#installed-close");
    const on = (node, type, listener) => node.addEventListener(type, listener, {signal});
    const direct = event => event.isTrusted && event.button === 0 && appDialog.open &&
      !signal.aborted && document.visibilityState === "visible" && navigator.userActivation?.isActive;
    appDialog.querySelector("h2").textContent = item.label;
    status.textContent = "Checking the installed release…";
    cancel.hidden = permission.hidden = true;
    close.disabled = false;
    on(close, "click", () => { if (!close.disabled) closeApp(); });
    on(appDialog, "cancel", event => {
      event.preventDefault();
      if (!close.disabled) closeApp();
    });
    on(appDialog, "keydown", event => event.stopPropagation());
    on(window, "pagehide", closeApp);
    on(window, "runepanic", closeApp);
    try { appDialog.showModal(); }
    catch { closeApp(); return; }

    // Keep the version and its data pinned until both the Worker and the
    // final storage operation have retired. Re-check the exact release from
    // the trusted catalog. A late catalog update cannot redirect this click.
    function accessState(state) {
      item.access = {capability, state};
      review.onchange?.();
    }
    // A previous read is no longer evidence of the current stored policy.
    if (item.capabilities.includes(capability)) {
      accessState("checking");
      signal.addEventListener("abort", () => {
        if (item.access?.state === "checking") accessState("unavailable");
      }, {once:true});
    }
    let decision;
    select({signal}, async () => {
      const row = await store.read(item.id);
      checkRecord(row, item.id);
      const listed = managed.get(item.id);
      if (row.state !== "stable" || row.enabled === false || row.active.digest !== item.digest ||
          row.publisher !== item.publisher || row.active.version !== item.version ||
          !review.installed.includes(item) || (listed && JSON.stringify(row) !== JSON.stringify(listed.record))) {
        throw Error("Installed release changed");
      }
      const approved = {...item, name:item.label};
      const startup = AbortSignal.any([signal, AbortSignal.timeout(30000)]);
      const hasStorage = validStorage(row.active) && approved.capabilities.includes("storage.app");
      const hasPicker = feedPicker() && validInstallation(row.installation) && approved.capabilities.includes("file.picker");
      const policy = pickerReview ? "picker" : "storage";
      const hasPolicy = pickerReview ? hasPicker : hasStorage;
      const granted = hasPolicy && row.active[policy] === "granted";
      const stopped = new AbortController();
      let live = AbortSignal.any([signal, stopped.signal]);
      let vm, frame, lease;
      let declarations = approved.capabilities;
      try {
        if (reviewOnly) {
          // Verify the signed declaration without running the app or opening
          // its private data. The previous grant must not be exercised first.
          const bytes = await store.load(item.id, row.active.slot, MAX_PACKAGE);
          const info = await inspect(verify, digest, bytes, new Uint8Array(row.publicKey).buffer, startup);
          startup.throwIfAborted();
          if (!hasPolicy || !info.capabilities.includes(capability) || info.id !== item.id ||
              info.publisher !== item.publisher || info.version !== item.version ||
              info.digest !== item.digest || info.name !== item.label) throw Error("Stale access review");
          declarations = info.capabilities;
        } else {
          const epoch = newEpoch();
          if (epoch === row.active.epoch) throw Error("Repeated generation");
          lease = granted ? await appStorage(store, row, approved, signal) : null;
          startup.throwIfAborted();
          // Storage authority lives until this window closes. The first-paint
          // timeout only limits opening, never an established editing session.
          const bundle = await trialBundle(store, approved, undefined, signal, epoch, lease?.invoke);
          startup.throwIfAborted();
          const mounted = () => active === controller && appDialog.open && frame?.isConnected &&
            !live.aborted && item.running && review.installed.includes(item);
          const installedPicker = hasPicker && row.active.picker === "granted"
            ? feedSession(store, row, bundle, epoch, live, mounted, parseFeed) : undefined;
          vm = await open(bundle, {signal:startup, installedPicker});
          startup.throwIfAborted();
          live = AbortSignal.any([live, vm.signal]);
          const {batches, revision} = vm.initial;
          if (!batches.length || !vm.fitsMailbox(batches)) throw Error("Invalid application scene");
          frame = document.createElement("iframe");
          frame.title = item.label;
          await render(frame, status, hostModule, epoch, batches, revision,
            AbortSignal.any([startup, live]), {
              signal:live, stop:() => stopped.abort(),
              bindPicker:installedPicker && ((owner, notify) => {
                if (owner !== frame || !frame.isConnected || !appDialog.open || live.aborted) throw Error("Retired view");
                const capture = trackPicker(frame.contentWindow, live);
                installedPicker.bind(notify);
                return events => mounted() ? capture(events) : undefined;
              }),
              poll:() => vm.poll(),
              dispatch:(events, gesture) => {
                live.throwIfAborted();
                return vm.dispatch(events, gesture);
              },
            });
          live.throwIfAborted();
          item.running = true;
        }
        if (hasPolicy) item.access = {capability, state:row.active[policy] ?? "denied"};
        review.onchange?.();
        const picker = pickerNotice(declarations, hasPicker, row.active.picker === "granted");
        const summary = item.id + " · v" + item.version + (reviewOnly
          ? " · Publisher SHA-256 " + item.publisher + " · Declared " + capability : "") +
          (picker && !pickerReview ? " · " + picker : "");
        function describeAccess() {
          if (live.aborted) return;
          permission.hidden = !hasPolicy;
          permission.textContent = (granted ? "Block " : "Allow ") + (pickerReview ? "feed requests" : "private storage");
          cancel.hidden = true;
          status.textContent = summary + (hasPolicy
            ? (pickerReview ? " · Feed requests" : " · Private storage") + (granted ? " allowed" : " blocked")
            : "");
        }
        describeAccess();
        on(cancel, "click", describeAccess);
        on(permission, "click", event => {
          if (!direct(event) || !hasPolicy || live.aborted) return;
          if (cancel.hidden) {
            const question = pickerReview
              ? granted ? "Block future feed requests?" : "Allow this app to ask for one RSS or Atom file at a time? You still choose each time. Only text is shared."
              : granted ? "Block access? Existing data will be kept."
                : "Allow access to its private data, including earlier versions?";
            status.textContent = summary + " · " + question + (reviewOnly ? "" : " The app will close.");
            permission.textContent = reviewOnly ? (granted ? "Confirm block" : "Confirm access")
              : granted ? "Close and block access" : "Close and allow access";
            cancel.hidden = false;
            return;
          }
          decision = granted ? "denied" : "granted";
          accessState("checking");
          permission.hidden = cancel.hidden = true;
          close.disabled = true;
          status.textContent = summary + (granted ? " · Blocking " : " · Allowing ") +
            (pickerReview ? "feed requests…" : "private storage…");
          stopped.abort();
        });
        await new Promise(resolve => live.addEventListener("abort", resolve, {once:true}));
        if (!signal.aborted && !decision) throw Error("Application stopped");
      } finally {
        frame?.remove();
        vm?.close();
        await lease?.close();
        item.running = false;
        review.onchange?.();
      }
      if (decision && !signal.aborted) {
        const latest = await store.read(item.id);
        checkRecord(latest, item.id);
        if (!review.installed.includes(item) || JSON.stringify(latest) !== JSON.stringify(row)) {
          throw Error("Stale permission change");
        }
        signal.throwIfAborted();
        latest.active[policy] = decision;
        await store.select(item.id, latest);
        const catalog = managed.get(item.id);
        if (catalog) catalog.record = latest;
        item.access = {capability, state:decision};
        review.onchange?.();
        if (!signal.aborted) closeApp();
      }
    }).catch(() => {
      if (signal.aborted) return;
      // The previous display is not evidence of the current grant. Only the
      // same live installation can receive a failed review result.
      if ((reviewOnly || decision || item.access?.state === "checking") && review.installed.includes(item)) {
        accessState("unavailable");
      }
      permission.hidden = cancel.hidden = true;
      close.disabled = false;
      status.textContent = decision ? "Could not confirm the change. Close this window and check access again."
        : reviewOnly ? "Could not verify access. Close this window and check again."
        : "The app stopped or could not open. Close this window and try again.";
    });
  }
  const review = {
    show, launch:item => showInstalled(item),
    reviewStorage:item => showInstalled(item, "storage.app"),
    reviewPicker:item => showInstalled(item, "file.picker"),
    close() { closeApp(); finish(); }, installed:[], incomplete:false,
    async recover() {
      const installed = [];
      managed.clear();
      let incomplete = false;
      try {
        for (const id of await store.ids()) {
          try {
            const entry = await recover(store, verify, digest, id);
            if (!entry) continue;
            managed.set(id, entry);
            const {info, record} = entry;
            // An installed identity alone does not authorize a launch.
            const asksForFeed = validInstallation(record.installation) && info?.capabilities.includes("file.picker");
            if (info) installed.push({id, label:info.name, version:info.version,
              publisher:info.publisher, digest:info.digest, capabilities:info.capabilities,
              get canPickFeed() { return asksForFeed && feedPicker() || undefined; },
              enabled:record.enabled !== false && Boolean(appDialog && trial), running:false});
          } catch { incomplete = true; }
        }
      } catch { incomplete = true; }
      review.installed = installed;
      review.incomplete = incomplete;
    },
  };
  return review;
}
