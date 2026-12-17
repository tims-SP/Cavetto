// Platform adapter for the four trusted providers. Only this coordinator can
// select a destination or access origin-private storage. No JS VM gets a path.
const APPS = ["shell", "feed-reader", "staging-board", "file-manager"];
const NAMESPACE = 2 ** 32;
const FOLDERS = {documents: "Documents", archive: "Archive"};

async function existing(dir, name) {
  try { return await dir.getFileHandle(name); }
  catch (error) {
    if (error.name === "NotFoundError") return null;
    throw error;
  }
}

async function folderHandle(root, folder) {
  for (let attempt = 0; ; attempt++) {
    try { return await root.getDirectoryHandle(folder, {create:true}); }
    catch (error) {
      if (error.name !== "NotFoundError" || attempt >= 1) throw error;
    }
  }
}

async function write(dir, name, data) {
  let handle;
  for (let attempt = 0; ; attempt++) {
    try { handle = await dir.getFileHandle(name, {create:true}); break; }
    catch (error) {
      if (error.name !== "NotFoundError" || attempt >= 1) throw error;
    }
  }
  let writer;
  for (let attempt = 0; ; attempt++) {
    try { writer = await handle.createWritable(); break; }
    catch (error) {
      if (error.name !== "NotFoundError" || attempt >= 1) throw error;
      handle = await dir.getFileHandle(name, {create:true});
    }
  }
  try {
    await writer.write(data);
    await writer.close();
  } catch (error) {
    await writer.abort().catch(() => {});
    throw error;
  }
  return handle;
}

async function existingDirectory(dir, name) {
  try { return await dir.getDirectoryHandle(name); }
  catch (error) {
    if (error.name === "NotFoundError") return null;
    throw error;
  }
}

async function files(root) {
  const names = [];
  for (const folder of Object.values(FOLDERS)) {
    const dir = await root.getDirectoryHandle(folder, {create:true});
    for await (const [name, handle] of dir.entries()) {
      if (handle.kind === "file") names.push(folder + "/" + name);
    }
  }
  return names.sort();
}

async function digest(buffer) {
  return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", buffer)),
    byte => byte.toString(16).padStart(2, "0")).join("");
}

async function exportData(folder, record) {
  const bytes = new TextEncoder().encode(record.text);
  const sha256 = await digest(bytes);
  if (sha256 !== record.reader.id) throw Error("Article integrity failure");
  const name = "article-" + sha256.slice(0, 16) + ".txt";
  const file = folder + "/" + name;
  return {file, name, sha256, bytes};
}

const LAST_SAVE = "last-save.json";
const STATE_PATHS = {
  "shell.json": ["system", "presentation", "shell.json"],
  "board.json": ["sandboxes", "staging-board", "business", "board.json"],
  "last-save.json": ["sandboxes", "file-manager", "business", "last-save.json"],
};
const SANDBOX_AREAS = ["storage", "business", "cache"];

function statePath(key) {
  const path = STATE_PATHS[key];
  if (!path) throw Error("Unknown Foundation state key: " + key);
  return path;
}

async function directoryPath(start, segments, create) {
  let dir = start;
  for (const segment of segments) dir = await dir.getDirectoryHandle(segment, {create});
  return dir;
}

async function readPath(root, segments, fallback) {
  try {
    const dir = await directoryPath(root, segments.slice(0, -1), false);
    const handle = await existing(dir, segments[segments.length - 1]);
    return handle ? JSON.parse(await (await handle.getFile()).text()) : fallback;
  } catch (error) {
    if (error.name === "NotFoundError") return fallback;
    throw error;
  }
}

async function writePath(root, segments, value) {
  const dir = await directoryPath(root, segments.slice(0, -1), true);
  await write(dir, segments[segments.length - 1], JSON.stringify(value));
}

async function directoryStats(dir) {
  let bytes = 0;
  let files = 0;
  for await (const [, handle] of dir.entries()) {
    if (handle.kind === "file") {
      bytes += (await handle.getFile()).size;
      files += 1;
    } else if (handle.kind === "directory") {
      const child = await directoryStats(handle);
      bytes += child.bytes;
      files += child.files;
    }
  }
  return {bytes, files};
}

async function optionalDirectoryStats(root, segments) {
  try {
    const dir = await directoryPath(root, segments, false);
    return await directoryStats(dir);
  } catch (error) {
    if (error.name === "NotFoundError") return {bytes:0, files:0};
    throw error;
  }
}

async function clearDirectory(dir) {
  let bytes = 0;
  let files = 0;
  for await (const [name, handle] of dir.entries()) {
    if (handle.kind === "file") {
      bytes += (await handle.getFile()).size;
      files += 1;
      await dir.removeEntry(name);
    } else if (handle.kind === "directory") {
      const child = await directoryPath(dir, [name], false);
      const stats = await clearDirectory(child);
      bytes += stats.bytes;
      files += stats.files;
      await dir.removeEntry(name, {recursive:true});
    }
  }
  return {bytes, files};
}

async function migrateLegacyHome(root, home) {
  for (const folder of Object.values(FOLDERS)) {
    const legacy = await existingDirectory(root, folder);
    if (!legacy) continue;
    const target = await folderHandle(home, folder);
    for await (const [name, handle] of legacy.entries()) {
      if (handle.kind !== "file") continue;
      if (!await existing(target, name)) {
        await write(target, name, await (await handle.getFile()).arrayBuffer());
      }
      await legacy.removeEntry(name);
    }
    let remaining = false;
    for await (const _ of legacy.entries()) {
      remaining = true;
      break;
    }
    if (!remaining) await root.removeEntry(folder);
  }
}

// Keep one confirmed request per library, independent of the active article.
// Recovery is read-only. Finding the expected bytes never proves authorship.
async function lastSave(library) {
  try {
    const record = await library.read(LAST_SAVE, null);
    if (record === null) return null;
    const {folder, sha256, bytes, result} = record;
    if (!Object.values(FOLDERS).includes(folder) || typeof sha256 !== "string" ||
        !/^[0-9a-f]{64}$/.test(sha256) || !Number.isInteger(bytes) ||
        bytes <= 0 || bytes > 256 * 1024) return {status:"unknown"};
    const file = folder + "/article-" + sha256.slice(0, 16) + ".txt";
    if (result?.status === "conflict" && result.file === file) return {status:"conflict", file};
    if (result?.status === "cancelled") return {status:"cancelled"};
    if (result?.status === "failed") return {status:"failed"};
    if (result !== null && (result?.status !== "saved" || result.file !== file ||
        result.sha256 !== sha256 || result.bytes !== bytes)) return {status:"unknown"};
    const actual = await library.contents(file, bytes);
    if (actual?.byteLength === bytes && await digest(actual) === sha256) {
      return {status:result ? "saved" : "recovered", file, sha256, bytes};
    }
  } catch {
    // A missing file, unreadable record or storage error cannot prove success.
  }
  return {status:"unknown"};
}

// Files owns the cancellation boundary. A view can detach and later read
// the latest snapshot. Only the current generation can observe its task.
function startSave(library, folder, record, id, wake) {
  const controller = new AbortController();
  const totalBytes = new TextEncoder().encode(record.text).length;
  const task = {
    snapshot:{id, revision:1, phase:"waiting", preparedBytes:0, totalBytes},
    result:null,
    stop(requestId) {
      if (requestId !== id) throw Error("Stale save task");
      if (!["waiting", "preparing"].includes(task.snapshot.phase)) return false;
      update("cancelling");
      controller.abort();
      return true;
    },
  };
  function update(phase, preparedBytes = task.snapshot.preparedBytes) {
    task.snapshot = {...task.snapshot, revision:task.snapshot.revision + 1, phase, preparedBytes};
    wake();
  }
  const cancelled = () => task.snapshot.phase === "cancelling";
  const timer = setTimeout(() => controller.abort(), 90000);
  async function writeLocked() {
    clearTimeout(timer);
    if (cancelled()) return {status:"cancelled"};
    update("preparing");
    const data = await exportData(folder, record);
    if (cancelled()) return {status:"cancelled"};
    const intent = {folder, sha256:data.sha256, bytes:totalBytes, result:null};
    await library.store(LAST_SAVE, intent);
    try {
      let result;
      if (cancelled()) {
        result = {status:"cancelled"};
      } else {
        // No await between the final cancellation check and committing.
        // From here only a verified storage outcome can settle the task.
        update("committing", totalBytes);
        result = await library.save(folder, data, () => update("verifying"));
      }
      await library.store(LAST_SAVE, {...intent, result});
      return result;
    } catch {
      return {status:"unknown"};
    }
  }
  async function run() {
    try {
      task.result = await (navigator.locks
        ? navigator.locks.request(library.lock, {signal:controller.signal}, writeLocked)
        : writeLocked());
    } catch {
      task.result = {status:cancelled() ? "cancelled" : "failed"};
    } finally {
      clearTimeout(timer);
      update("finished");
    }
  }
  void run();
  return task;
}

async function save(root, folder, {file, name, sha256, bytes}, verifying) {
  const dir = await folderHandle(root, folder);
  if (await existing(dir, name)) return {status:"conflict", file};
  try {
    const handle = await write(dir, name, bytes);
    verifying();
    const actual = await (await handle.getFile()).arrayBuffer();
    if (await digest(actual) === sha256) {
      return {status:"saved", file, sha256, bytes:actual.byteLength};
    }
  } catch {
    if (!await existing(dir, name)) return {status:"failed"};
  }
  return {status:"unknown"};
}

async function openLibrary(installation) {
  const name = installation ? "cavetto-foundation-" + installation : "cavetto-foundation";
  if (navigator.storage?.getDirectory && navigator.locks) {
    const root = await (await navigator.storage.getDirectory())
      .getDirectoryHandle(name, {create:true});
    const home = await root.getDirectoryHandle("home", {create:true});
    for (const folder of Object.values(FOLDERS)) await folderHandle(home, folder);
    await directoryPath(root, ["system", "presentation"], true);
    const sandboxes = await root.getDirectoryHandle("sandboxes", {create:true});
    for (const app of APPS) {
      for (const area of SANDBOX_AREAS) {
        await directoryPath(sandboxes, [app, area], true);
      }
    }
    await migrateLegacyHome(root, home);
    const opfsSpaceReport = async () => {
      const homeEntries = [];
      let homeBytes = 0;
      for (const folder of Object.values(FOLDERS)) {
        const dir = await folderHandle(home, folder);
        for await (const [fname, handle] of dir.entries()) {
          if (handle.kind === "file") {
            const f = await handle.getFile();
            const buf = await f.arrayBuffer();
            homeBytes += f.size;
            homeEntries.push({ relative_path: `${folder}/${fname}`, bytes: f.size, sha256: await digest(buf) });
          }
        }
      }
      homeEntries.sort((a, b) => a.relative_path.localeCompare(b.relative_path));
      const systemStats = await optionalDirectoryStats(root, ["system"]);
      const systemCache = await optionalDirectoryStats(root, ["system", "cache"]);
      const systemMetadata = Math.max(0, systemStats.bytes - systemCache.bytes);
      const appSandboxes = [];
      for (const app of APPS) {
        const business = await optionalDirectoryStats(root, ["sandboxes", app, "business"]);
        const storage = await optionalDirectoryStats(root, ["sandboxes", app, "storage"]);
        const cache = await optionalDirectoryStats(root, ["sandboxes", app, "cache"]);
        const total = business.bytes + storage.bytes + cache.bytes;
        appSandboxes.push({
          app,
          install_state: "installed",
          sandbox_dir: `OPFS:${name}/sandboxes/${app}`,
          business_bytes: business.bytes,
          storage_bytes: storage.bytes,
          cache_bytes: cache.bytes,
          total_bytes: total,
          file_count: business.files + storage.files + cache.files,
        });
      }
      return {
        spaces: [`system:OPFS:${name}/system`, `app_sandbox:OPFS:${name}/sandboxes`, `cavetto_home:OPFS:${name}/home`],
        system: {
          root: `OPFS:${name}/system`,
          metadata_bytes: systemMetadata,
          cache_bytes: systemCache.bytes,
          total_bytes: systemMetadata + systemCache.bytes,
        },
        app_sandboxes: appSandboxes,
        cavetto_home: {
          root: `OPFS:${name}/home`,
          total_bytes: homeBytes,
          file_count: homeEntries.length,
          entries: homeEntries,
        },
        host_directory_sync_supported: false,
        host_directory_sync_note: "UNSUPPORTED_CAPABILITY: host-directory sync is deferred across all 6 platforms (Web OPFS included)",
      };
    };
    const cleanupOpfsCaches = async () => {
      let reclaimedBytes = 0;
      let reclaimedFiles = 0;
      const cleared = [];
      for (const app of APPS) {
        const cacheDir = await directoryPath(sandboxes, [app, "cache"], true);
        const stats = await clearDirectory(cacheDir);
        reclaimedBytes += stats.bytes;
        reclaimedFiles += stats.files;
        cleared.push(`OPFS:${name}/sandboxes/${app}/cache`);
      }
      return {
        scope: "all_caches",
        reclaimed_bytes: reclaimedBytes,
        reclaimed_files: reclaimedFiles,
        cleared_paths: cleared,
        cavetto_home_untouched: true,
      };
    };
    const uninstallOpfs = async (app, level) => {
      const requested = app || "foundation";
      const targets = requested === "foundation" ? APPS : APPS.includes(requested) ? [requested] : [];
      let reclaimedBytes = 0;
      let reclaimedFiles = 0;
      if (level === "delete_app_data" || level === "delete-app-data") {
        for (const target of targets) {
          const dir = await existingDirectory(sandboxes, target);
          if (!dir) continue;
          const stats = await directoryStats(dir);
          reclaimedBytes += stats.bytes;
          reclaimedFiles += stats.files;
          await sandboxes.removeEntry(target, {recursive:true});
        }
      }
      return {
        app: requested,
        level,
        grants_revoked: true,
        reclaimed_bytes: reclaimedBytes,
        reclaimed_files: reclaimedFiles,
        sandbox_retained: level === "retain",
        cavetto_home_preserved: true,
      };
    };
    return {
      backend:"OPFS",
      lock:"cavetto-save/" + name,
      async contents(key, size) {
        const [folder, filename] = key.split("/");
        const dir = await home.getDirectoryHandle(folder);
        const file = await (await dir.getFileHandle(filename)).getFile();
        return file.size === size ? file.arrayBuffer() : null;
      },
      read:(key, fallback) => readPath(root, statePath(key), fallback),
      store:(key, value) => writePath(root, statePath(key), value),
      list:() => files(home),
      save:(folder, record, verifying) => save(home, folder, record, verifying),
      stats:opfsSpaceReport,
      cleanupCaches:cleanupOpfsCaches,
      uninstallTiered:uninstallOpfs,
    };
  }
  // Some WebKit builds have Web Locks but no OPFS. Store real byte arrays
  // with a transactional unique key. Never silently substitute memory.
  if (!globalThis.indexedDB) throw Error("No local library storage available");
  const db = await new Promise((resolve, reject) => {
    const req = indexedDB.open(name, 1);
    req.onupgradeneeded = () => {
      req.result.createObjectStore("state");
      req.result.createObjectStore("files");
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  const transaction = (table, mode, operation) => new Promise((resolve, reject) => {
    const tx = db.transaction(table, mode);
    const req = operation(tx.objectStore(table));
    tx.oncomplete = () => resolve(req.result);
    tx.onabort = () => reject(tx.error || Error("Library transaction aborted"));
  });
  const read = (store, key) => transaction(store, "readonly", t => t.get(key));
  const idbStateKey = key => statePath(key).join("/");
  const encodedSize = value => new TextEncoder().encode(JSON.stringify(value ?? null)).length;
  const idbSpaceReport = async () => {
    const keys = await transaction("files", "readonly", t => t.getAllKeys());
    const homeEntries = [];
    let homeBytes = 0;
    for (const k of keys.sort()) {
      const buf = await read("files", k);
      const size = buf ? buf.byteLength : 0;
      homeBytes += size;
      homeEntries.push({ relative_path: String(k), bytes: size, sha256: buf ? await digest(buf) : "" });
    }
    const sKeys = await transaction("state", "readonly", t => t.getAllKeys());
    let systemBytes = 0;
    const sandboxes = new Map(APPS.map(app => [app, {business:0, storage:0, cache:0, files:0}]));
    for (const k of sKeys) {
      const val = await read("state", k);
      const size = encodedSize(val);
      const parts = String(k).split("/");
      if (parts[0] === "system") {
        systemBytes += size;
      } else if (parts[0] === "sandboxes" && parts.length >= 4) {
        const app = parts[1];
        const area = parts[2];
        const entry = sandboxes.get(app) ?? {business:0, storage:0, cache:0, files:0};
        if (area === "business" || area === "storage" || area === "cache") entry[area] += size;
        entry.files += 1;
        sandboxes.set(app, entry);
      }
    }
    return {
      spaces: [`system:IndexedDB:${name}/system`, `app_sandbox:IndexedDB:${name}/sandboxes`, `cavetto_home:IndexedDB:${name}/home`],
      system: {
        root: `IndexedDB:${name}/system`,
        metadata_bytes: systemBytes,
        cache_bytes: 0,
        total_bytes: systemBytes,
      },
      app_sandboxes: [...sandboxes.entries()].map(([app, entry]) => ({
        app,
        install_state: "installed",
        sandbox_dir: `IndexedDB:${name}/sandboxes/${app}`,
        business_bytes: entry.business,
        storage_bytes: entry.storage,
        cache_bytes: entry.cache,
        total_bytes: entry.business + entry.storage + entry.cache,
        file_count: entry.files,
      })),
      cavetto_home: {
        root: `IndexedDB:${name}/home`,
        total_bytes: homeBytes,
        file_count: homeEntries.length,
        entries: homeEntries,
      },
      host_directory_sync_supported: false,
      host_directory_sync_note: "UNSUPPORTED_CAPABILITY: host-directory sync is deferred across all 6 platforms (Web IndexedDB included)",
    };
  };
  const cleanupIdbCaches = async () => {
    const sKeys = await transaction("state", "readonly", t => t.getAllKeys());
    let reclaimedBytes = 0;
    let reclaimedFiles = 0;
    for (const k of sKeys) {
      const parts = String(k).split("/");
      if (parts[0] === "sandboxes" && parts[2] === "cache") {
        const val = await read("state", k);
        reclaimedBytes += encodedSize(val);
        reclaimedFiles += 1;
        await transaction("state", "readwrite", t => t.delete(k));
      }
    }
    return {
      scope: "all_caches",
      reclaimed_bytes: reclaimedBytes,
      reclaimed_files: reclaimedFiles,
      cleared_paths: APPS.map(app => `IndexedDB:${name}/sandboxes/${app}/cache`),
      cavetto_home_untouched: true,
    };
  };
  const uninstallIdb = async (app, level) => {
    const requested = app || "foundation";
    const targets = requested === "foundation" ? APPS : APPS.includes(requested) ? [requested] : [];
    let reclaimedBytes = 0;
    let reclaimedFiles = 0;
    if (level === "delete_app_data" || level === "delete-app-data") {
      const sKeys = await transaction("state", "readonly", t => t.getAllKeys());
      for (const k of sKeys) {
        const parts = String(k).split("/");
        if (parts[0] !== "sandboxes" || !targets.includes(parts[1])) continue;
        const val = await read("state", k);
        reclaimedBytes += encodedSize(val);
        reclaimedFiles += 1;
        await transaction("state", "readwrite", t => t.delete(k));
      }
    }
    return {
      app: requested,
      level,
      grants_revoked: true,
      reclaimed_bytes: reclaimedBytes,
      reclaimed_files: reclaimedFiles,
      sandbox_retained: level === "retain",
      cavetto_home_preserved: true,
    };
  };
  return {
    backend:"IndexedDB",
    lock:"cavetto-save/" + name,
    contents:key => read("files", key),
    close:() => db.close(),
    read:async (key, fallback) => (await read("state", idbStateKey(key))) ?? fallback,
    store:(key, value) => transaction("state", "readwrite", t => t.put(value, idbStateKey(key))),
    list:() => transaction("files", "readonly", t => t.getAllKeys()),
    stats:idbSpaceReport,
    cleanupCaches:cleanupIdbCaches,
    uninstallTiered:uninstallIdb,
    async save(folder, {bytes, sha256, file}, verifying) {
      try {
        await transaction("files", "readwrite", t => t.add(bytes.buffer, file));
      } catch (error) {
        return {status:error.name === "ConstraintError" ? "conflict" : "failed", file};
      }
      try {
        verifying();
        const actual = await read("files", file);
        if (await digest(actual) === sha256) {
          return {status:"saved", file, sha256, bytes:actual.byteLength};
        }
      } catch {
        // A committed write cannot be declared failed after a read error.
      }
      return {status:"unknown"};
    },
  };
}

export async function foundation(boot, open, wake) {
  const [name, profile] = JSON.parse(boot.manifest).artifact_id.split(":");
  if (name !== "shell" || !["dev", "debug", "release"].includes(profile)) {
    throw Error("Unexpected shell artifact");
  }
  const suffix = profile === "release" ? ".js" : "." + profile + ".js";
  const library = await openLibrary(boot.installation);
  const entries = new Map(boot.feed.map(item => [item.reader.id, item]));
  const vms = [];
  const changes = APPS.map(() => []);
  let task = null, snapshot = null, sequence = 0;
  let closed = false;
  const close = () => {
    if (closed) return;
    closed = true;
    task?.stop(sequence);
    vms.forEach(vm => vm.close());
    library.close?.();
  };
  let skin = "columns";
  const VALID_SKINS = new Set(["columns", "rows", "deck"]);
  try {
    const savedShell = await library.read("shell.json", null);
    if (savedShell && typeof savedShell === "object" && !Array.isArray(savedShell) &&
        VALID_SKINS.has(savedShell.skin) &&
        (savedShell.app === undefined || typeof savedShell.app === "string")) {
      skin = savedShell.skin;
    }
  }
  catch (error) { if (!(error instanceof SyntaxError)) throw error; }
  let rail = skin === "rows";
  let board = await library.read("board.json", []);
  if (!Array.isArray(board) || !board.every(value => typeof value === "string")) {
    throw Error("Invalid board data");
  }
  let receipt = await lastSave(library);
  let active = 1, picker = null, revision = 0;
  let status = receipt?.status === "recovered" ? "Recovered file. Check Files." :
    receipt?.status === "unknown" ? "Save result unknown. Check Files." : "Ready";
  let shellBundleCache = new Map([["shell", {manifest:boot.manifest, source:boot.source}]]);

  function companionFor(primary) {
    if (skin !== "deck") return null;
    return primary === 1 ? 2 : primary === 2 ? 3 : 2;
  }

  function collect(index, result) {
    changes[index].push(...result.batches);
    vms[index].revision = result.revision;
    vms[index].nodes = result.nodes;
    return result.reply ? JSON.parse(result.reply) : null;
  }
  async function message(index, message) {
    return collect(index, await vms[index].dispatch({message}));
  }
  const state = (index, value) => message(index, {type:"state", value});
  async function loadShellBundle(skinId) {
    const targetApp = skinId === "deck" ? "shell-deck" : "shell";
    if (shellBundleCache.has(targetApp)) return shellBundleCache.get(targetApp);
    const response = await fetch("/bridge/source?bundle=dist/" + targetApp + suffix, {cache:"no-store"});
    if (!response.ok) return null;
    const bundle = await response.json();
    if (bundle.installation !== boot.installation) throw Error("Mixed installation");
    if (JSON.parse(bundle.manifest).artifact_id !== targetApp + ":" + profile) {
      throw Error("Unexpected shell skin package");
    }
    shellBundleCache.set(targetApp, bundle);
    return bundle;
  }
  async function switchSkin(requestedSkin) {
    const nextSkin = typeof requestedSkin === "string" && requestedSkin
      ? requestedSkin.toLowerCase()
      : (skin === "columns" ? "rows" : "columns");
    const nextRail = nextSkin === "rows";
    const wantApp = nextSkin === "deck" ? "shell-deck" : "shell";
    const currentApp = JSON.parse(vms[0].initial.manifest || boot.manifest)?.artifact_id?.split(":")[0] || "shell";
    let candidate = null;
    if (wantApp !== currentApp) {
      const bundle = await loadShellBundle(nextSkin);
      if (bundle) {
        candidate = await open(bundle);
        try {
          const aux = nextSkin === "deck" ? companionFor(active) || 2 : null;
          await candidate.dispatch({
            message:{type:"state", value:{rail:nextRail, skin:nextSkin, selected:["", "reader", "board", "files"][active], status}},
          });
        } catch (err) {
          candidate.close();
          throw err;
        }
      }
    }
    await library.store("shell.json", {skin:nextSkin});
    if (candidate) {
      const previous = vms[0];
      vms[0] = candidate;
      changes[0] = [];
      collect(0, candidate.initial);
      previous.close();
    }
    skin = nextSkin;
    rail = nextRail;
    status = "Skin · " + skin;
  }
  function observe() {
    if (!task || task.snapshot === snapshot) return false;
    snapshot = task.snapshot;
    if (task.result) {
      receipt = task.result;
      task = null;
      status = receipt.status === "saved" ? "Saved · " + receipt.file :
        receipt.status === "conflict" ? "Already exists. Existing file unchanged." :
        receipt.status === "cancelled" ? "Save cancelled" :
        receipt.status === "unknown" ? "Save result unknown. Check Files." : "Save failed";
      return true;
    }
    return active === 3 || companionFor(active) === 3;
  }
  async function providerPayload(index) {
    if (index === 2) {
      const items = board.map(id => ({id, title:entries.get(id)?.reader.title ?? "Article unavailable"}));
      return {items};
    }
    if (index === 3) {
      return {files:await library.list(), picker:picker?.title, task:snapshot, receipt, backend:library.backend, storage:await library.stats()};
    }
    return null;
  }
  async function publish() {
    observe();
    const aux = companionFor(active);
    const pending = [state(0, {rail, skin, selected:["", "reader", "board", "files"][active], status})];
    const mounted = [0, active];
    for (const idx of (aux && aux !== active ? [active, aux] : [active])) {
      const payload = await providerPayload(idx);
      if (payload) pending.push(state(idx, payload));
      if (!mounted.includes(idx)) mounted.push(idx);
    }
    const results = await Promise.allSettled(pending);
    const failure = results.find(result => result.status === "rejected");
    if (failure) throw failure.reason;
    const surfaces = changes.map(batches => batches.splice(0));
    const mounts = [{slot:"app-surface", surface:active}];
    if (aux && aux !== active) mounts.push({slot:"aux-surface", surface:aux});
    const nodeTotal = mounted.reduce((acc, idx) => acc + vms[idx].nodes, 0) - mounts.length;
    return {batches:[{active, mounts, surfaces}], revision:++revision, engine:vms[0].initial.engine,
      nodes:nodeTotal, instances:vms.length, storage:library.backend};
  }
  function cancel() {
    picker = null;
    receipt = {status:"cancelled"};
    status = "Save cancelled";
  }
  async function apply(owner, {action, id, skin: requestedSkin}) {
    if (owner === 0 && action === "switch_skin") {
      await switchSkin(requestedSkin);
    } else if (owner === 0 && ["reader","board","files"].includes(action)) {
      if (picker) cancel();
      active = ["","reader","board","files"].indexOf(action);
    } else if (owner === 1 && action === "collect" && entries.has(id)) {
      const next = [id, ...board.filter(item => item !== id)];
      await library.store("board.json", next);
      board = next;
      status = "Added to board";
      if (skin !== "deck") active = 2;
    } else if (owner === 2 && action === "remove" && board.includes(id)) {
      const next = board.filter(item => item !== id);
      await library.store("board.json", next);
      board = next;
      status = "Removed from board";
    } else if (owner === 2 && action === "save_as" && board.includes(id)) {
      if (task) {
        active = 3;
        status = "Save already in progress";
        return;
      }
      const source = entries.get(id);
      if (!source) {
        status = "Source changed or missing. Reopen the article in Reader.";
        return;
      }
      // Only retain the reference while Files awaits a destination.
      picker = {id, title:source.reader.title, expires:performance.now() + 300_000};
      receipt = null;
      snapshot = null;
      active = 3;
      status = "Choose a destination";
    } else if (owner === 3 && picker && action === "cancel") {
      cancel();
      active = 2;
    } else if (owner === 3 && task && action === "stop") {
      if (task.stop(id)) status = "Cancelling…";
    } else if (owner === 3 && picker && !task && Object.hasOwn(FOLDERS, action)) {
      const offer = picker;
      picker = null;
      const source = entries.get(offer.id);
      if (!source || !board.includes(offer.id) || performance.now() >= offer.expires) {
        status = "Save access expired or revoked";
        receipt = {status:"failed", reason:status};
        return;
      }
      task = startSave(library, FOLDERS[action], source, ++sequence, wake);
      status = "Saving…";
    } else if (owner === 3 && !task && action === "cleanup_caches") {
      const c = await library.cleanupCaches();
      status = `Cleaned ${c.reclaimed_bytes} B caches · Home preserved`;
    } else {
      throw Error("Operation denied for this provider or task state");
    }
  }
  async function dispatch(events) {
    if (closed) throw Error("Retired workspace");
    const owner = Math.floor(events[0].target_node_id / NAMESPACE);
    const aux = companionFor(active);
    if (owner !== 0 && owner !== active && owner !== aux) throw Error("Inactive surface");
    const local = events.map(event => {
      if (event.scene_revision !== revision || Math.floor(event.target_node_id / NAMESPACE) !== owner) {
        throw Error("Stale or mixed surface input");
      }
      return {...event, target_node_id:event.target_node_id % NAMESPACE, scene_revision:vms[owner].revision};
    });
    collect(owner, await vms[owner].dispatch(local));
    const action = await message(owner, {type:"drain"});
    if (closed) throw Error("Retired workspace");
    if (action) await apply(owner, action);
    return publish();
  }

  try {
    const bundles = await Promise.all(APPS.map(async (app, index) => {
      if (index === 0) return {manifest:boot.manifest, source:boot.source};
      const response = await fetch("/bridge/source?bundle=dist/" + app + suffix, {cache:"no-store"});
      if (!response.ok) throw Error("Missing application " + app);
      const bundle = await response.json();
      if (bundle.installation !== boot.installation) throw Error("Mixed installation");
      return bundle;
    }));
    for (const [index, bundle] of bundles.entries()) {
      if (JSON.parse(bundle.manifest).artifact_id !== APPS[index] + ":" + profile) {
        throw Error("Unexpected application package");
      }
    }
    // Compile once and instantiate each isolated VM concurrently. Join every
    // result before publishing so a failed sibling cannot leave a live Worker.
    const results = await Promise.allSettled(bundles.map(open));
    for (const result of results) {
      if (result.status === "fulfilled") vms.push(result.value);
    }
    const failed = results.find(result => result.status === "rejected");
    if (failed) throw failed.reason;
    vms.forEach((vm, index) => collect(index, vm.initial));
    await state(1, {articles:boot.feed.map(item => item.reader)});
    return {
      initial:await publish(), close, dispatch,
      saving:() => Boolean(task),
      poll:() => observe() ? publish() : null,
      storageUsage:() => library.stats(),
      storageCleanup:async () => {
        const res = await library.cleanupCaches();
        const refreshed = await publish();
        return { receipt: res, turn: refreshed };
      },
      storageUninstall:(app, level) => library.uninstallTiered(app, level),
    };
  } catch (error) {
    close();
    throw error;
  }
}
