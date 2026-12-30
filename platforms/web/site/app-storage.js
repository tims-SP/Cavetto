// Spec: docs/product/features/FTR-ECO-005-independent-apps.md
// The package coordinator holds the selection lock for the lifetime of the
// session. Only the host has access to this binding and its private snapshot.
const encoder = new TextEncoder();
const maxBusiness = 32 << 20; // Core migration::stage byte budget

function exceeds(value, limit) {
  const text = JSON.stringify(value);
  // Each UTF-16 code unit needs one to three bytes in UTF-8.
  if (text === undefined || text.length * 3 <= limit) return false;
  if (text.length > limit) return true;
  if (!/[^\x00-\x7f]/.test(text)) return false;

  const buffer = new Uint8Array(64 << 10);
  for (let offset = 0; offset < text.length;) {
    // One extra code unit keeps a pair intact at the slice boundary.
    const {read, written} = encoder.encodeInto(text.slice(offset, offset + buffer.length + 1), buffer);
    limit -= written;
    if (limit < 0) return true;
    offset += read;
  }
  return false;
}

const validKey = key => typeof key === "string" && key.length > 0 &&
  key.length <= 256 && encoder.encode(key).length <= 256;
const object = value => value !== null && typeof value === "object" && !Array.isArray(value);
const denied = () => ({status:"denied"});

export function validInstallation(id) {
  return typeof id === "string" && /^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/.test(id);
}

export function validStorage(release) {
  return ["granted", "denied", "not_requested"].includes(release?.storage);
}

function sameRelease(a, b) {
  return a === b || Boolean(a && b && a.slot === b.slot && a.version === b.version &&
    a.digest === b.digest && a.epoch === b.epoch && a.storage === b.storage && a.picker === b.picker &&
    a.confirmedEpoch === b.confirmedEpoch && a.token === b.token);
}

function identity(record, release) {
  return {id:record.id, publisher:record.publisher, installation:record.installation,
    epoch:release.epoch, digest:release.digest};
}

async function readValues(store, record) {
  // A retained snapshot is data only. Reinstallation always stages it under
  // a new installation ID and uses only the new candidate's permission.
  const {active, retained} = record;
  const previous = active ?? retained;
  const installation = retained?.installation ?? record.installation;
  // The original read-only trial format had no business store or grants.
  if (retained) {
    if (active || !record.candidate || !validInstallation(installation) ||
        installation === record.installation || !["a", "b"].includes(previous.slot)) {
      throw Error("Invalid retained data source");
    }
  } else {
    if (!active || active.storage === undefined) return Object.create(null);
    if (!validStorage(active)) throw Error("Invalid prior storage policy");
  }
  const saved = await store.readBusiness(record.id, installation, previous.slot, maxBusiness);
  const expected = identity({...record, installation}, previous);
  if (!object(saved) || !object(saved.values) || exceeds(saved, maxBusiness) ||
      Object.keys(expected).some(k => saved[k] !== expected[k]) ||
      Object.keys(saved.values).some(key => !validKey(key) ||
        exceeds({key, value:saved.values[key]}, 65536))) throw Error("Invalid private app data");
  return Object.assign(Object.create(null), saved.values);
}

// Both backends return a detached copy. Until a matching frame is accepted,
// all trial writes are confined to this lease. The stable pointer changes
// only after the inactive data slot and the package are both durable.
export async function appStorage(store, record, info, signal) {
  const {id, publisher, installation, active, candidate} = record;
  const release = candidate ?? active;
  if (!validInstallation(installation) || !validStorage(release) ||
      !["a", "b"].includes(release.slot) || info.id !== id || info.publisher !== publisher ||
      info.version !== release.version || info.digest !== release.digest ||
      (candidate && candidate.slot === active?.slot)) throw Error("Invalid storage binding");
  let retired = false, pending;
  const permitted = release.storage === "granted" && info.capabilities.includes("storage.app");
  // A snapshot may be current when read, yet the caller can be retired
  // before its continuation runs. Check lifetime after each await.
  const stopped = () => retired || signal.aborted;
  async function current() {
    if (stopped()) return false;
    const row = await store.read(id);
    return row?.schema === 1 && row.id === id &&
      row.publisher === publisher && row.installation === installation &&
      (row.enabled === undefined || row.enabled === true) &&
      JSON.stringify(row.retained) === JSON.stringify(record.retained) &&
      JSON.stringify(row.previous) === JSON.stringify(record.previous) &&
      JSON.stringify(row.publicKey) === JSON.stringify(record.publicKey) &&
      row.highest === record.highest && row.digest === record.digest &&
      row.state === (candidate ? "activating" : "stable") &&
      sameRelease(row.active, active) && sameRelease(row.candidate, candidate);
  }
  if (!await current() || stopped()) throw Error("Stale installation");
  const values = await readValues(store, record);
  if (!await current() || stopped()) throw Error("Retired installation");
  const save = data => store.writeBusiness(id, installation, release.slot, data, maxBusiness);
  const snapshot = identity(record, release);

  /**
   * @param {{id:string,action:string,args:{key:string,value?:unknown}}} request
   * @param {AbortSignal} worker
   */
  async function invoke(request, worker) {
    if (pending || stopped() || !permitted || request?.id !== "storage.app" || worker.aborted ||
        !["get", "set"].includes(request.action)) return denied();
    let done;
    pending = new Promise(resolve => { done = resolve; });
    try {
      const {action, args} = request;
      if (!object(args) || !validKey(args.key) || exceeds(args, 65536) ||
          (action === "set" && !Object.hasOwn(args, "value"))) return denied();
      // Capture the admitted request before yielding to the store. Its
      // caller can reuse or edit the original object during that read.
      const key = args.key;
      const value = action === "set" ? structuredClone(args.value) : undefined;
      if (!await current() || stopped() || worker.aborted) return denied();
      if (action === "get") return {key, value:structuredClone(values[key] ?? null)};
      const next = {...values, [key]:value};
      const data = {...snapshot, values:next};
      if (exceeds(data, maxBusiness)) return {status:"error"};
      if (!candidate) {
        await save(data);
        // Publication has already succeeded. A lost reply must not let the
        // next write on this lease replace the committed key with old data.
        values[key] = next[key];
      }
      if (!await current() || stopped() || worker.aborted) return denied();
      if (candidate) values[key] = next[key];
      return {key, ok:true};
    } catch { return {status:"error"}; }
    finally {
      pending = undefined;
      done();
    }
  }

  async function stageCopy(target) {
    if (!await current() || pending || stopped()) throw Error("Storage session retired");
    retired = true;
    // Even unchanged values may no longer fit when the new epoch has more digits.
    const data = {...identity(record, target), values};
    if (exceeds(data, maxBusiness)) throw Error("Private app data exceeds storage limit");
    await store.writeBusiness(id, installation, target.slot, data, maxBusiness);
    signal.throwIfAborted();
    // Always reopen the destination, even when reinstalling from retained
    // data. Compare one bounded value at a time before selection can change.
    const staged = await readValues(store, {id, publisher, installation, active:target});
    signal.throwIfAborted();
    const keys = Object.keys(values);
    if (keys.length !== Object.keys(staged).length ||
        keys.some(key => !Object.hasOwn(staged, key) ||
          JSON.stringify(staged[key]) !== JSON.stringify(values[key]))) {
      throw Error("Private app data copy changed");
    }
  }

  return {
    invoke,
    async close() {
      retired = true;
      await pending;
    },
    async stage() {
      if (!candidate) throw Error("Trial storage retired");
      await stageCopy(candidate);
    },
    // Host-only. Copy the current values, never the previous app's stale
    // private slot. The restored app receives no access until a new review.
    async stageRollback(target) {
      const prior = record.previous;
      if (candidate || !prior || prior.installation !== installation || record.cleanup || record.retained ||
          prior.slot !== (active.slot === "a" ? "b" : "a") || target.slot !== prior.slot ||
          target.version !== prior.version || target.digest !== prior.digest ||
          !Number.isSafeInteger(target.epoch) || target.epoch < 1 ||
          target.epoch === active.epoch || target.epoch === prior.epoch ||
          !["denied", "not_requested"].includes(target.storage) || target.picker !== "denied") {
        throw Error("Invalid rollback storage target");
      }
      await stageCopy(target);
    },
  };
}
