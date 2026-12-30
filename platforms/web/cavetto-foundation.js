// Platform adapter for the eight trusted providers. Only this coordinator can
// select a destination or access origin-private storage. No JS VM gets a path.
import {
  CAPTION_EXTENSIONS, CAPTION_LIMIT, VIDEO_EXTENSIONS, VIDEO_LIMIT,
  createBrowserPlayer,
} from "./cavetto-video.js";

import {BoardEditing,BOARD_EDIT_ACCESS,BOARD_EDITS,BOARD_EDIT_READS,BOARD_EDIT_SNAPSHOT,BuiltinAccess,BUILTIN_DENIAL_KEY,readBuiltinDenials, builtinIdentity, BUILTIN_ACCESS_KEY, BUILTIN_ACCESS_LIMIT} from "./cavetto-builtin-access.js";

import {
  BOARD_HISTORY_LIMIT, BOARD_IMAGE_LIMIT, BOARD_ITEM_COUNT, boardSnapshotId, createBoardItemIntake,
  readBoardHistorySnapshot,
} from "./cavetto-board-item-intake.js";

const APPS = ["shell", "feed-reader", "staging-board", "file-manager", "home", "images", "books", "video"];
const NAMESPACE = 2 ** 32;
const FOLDERS = {documents: "Documents", archive: "Archive"};
const FILE_PREVIEW_LIMIT = 64 << 10;
const FILE_PNG_LIMIT = 32 << 20;
const BOARD_FILE_SNAPSHOTS = "board-file-snapshots.json";
const BOARD_FILE_LIMIT = 256 << 10;
const FILE_SHARE_POLICY = "files-board-sharing.json";
const FILE_SHARE_POLICY_LIMIT = 1024;
const sameFileBytes = (data, wanted) => data instanceof ArrayBuffer && data.byteLength === wanted.length &&
  new Uint8Array(data).every((byte, index) => byte === wanted[index]);

function fileSharePolicy(value) {
  if (value === undefined) return {generation:0, blocked:false};
  if (value?.version !== 1 || Object.keys(value).length !== 3 || !Number.isSafeInteger(value.generation) ||
      value.generation < 1 || typeof value.blocked !== "boolean") throw Error("Invalid Files sharing policy");
  return {generation:value.generation, blocked:value.blocked};
}

const readableExport = path => /^(Documents|Archive)\/(article|excerpt)-[a-f0-9]{16}\.txt$/.test(path);

const bookMarkdown = path => /^Documents\/books\/excerpt-[0-9a-f]{12}\.md$/.test(path);
const imagePng = path => /^Documents\/images\/image-[0-9a-f]{16}\.png$/.test(path);

// Validate the chunk framing and CRCs before allocating a bitmap. A Files
// export is a single still image. Reject animation and extra frames entirely.
function checkFilesPng(bytes) {
  const invalid = () => { throw Error("Invalid PNG export"); };
  if (bytes.byteLength > FILE_PNG_LIMIT) throw new HomeFileTooLarge();
  if (bytes.byteLength < 45) invalid();
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (view.getUint32(0) !== 0x89504e47 || view.getUint32(4) !== 0x0d0a1a0a ||
      view.getUint32(8) !== 13 || view.getUint32(12) !== 0x49484452) invalid(); // IHDR
  const width = view.getUint32(16), height = view.getUint32(20);
  if (!width || !height) invalid();
  if (width > 16384 || height > 16384 || width * height > 32 * 1024 * 1024) throw new HomeFileTooLarge();
  const table = Uint32Array.from({length:256}, (_, value) => {
    for (let bit = 0; bit < 8; bit++) value = (value >>> 1) ^ (value & 1 ? 0xedb88320 : 0);
    return value;
  });
  let payload = false;
  for (let offset = 8; offset <= bytes.byteLength - 12;) {
    const length = view.getUint32(offset), tag = view.getUint32(offset + 4);
    if (length > bytes.byteLength - offset - 12 || (offset !== 8 && tag === 0x49484452)) invalid();
    if (tag === 0x6163544c || tag === 0x6663544c || tag === 0x66644154) invalid(); // acTL, fcTL, fdAT
    const end = offset + 8 + length;
    let crc = 0xffffffff;
    for (let i = offset + 4; i < end; i++) crc = (crc >>> 8) ^ table[(crc ^ bytes[i]) & 255];
    if ((~crc >>> 0) !== view.getUint32(end)) invalid();
    if (tag === 0x49444154 && length) payload = true; // IDAT
    if (tag === 0x49454e44) { // IEND
      if (!payload || length || end + 4 !== bytes.byteLength) invalid();
      return;
    }
    offset = end + 4;
  }
  invalid();
}

// Books originally stored TextEncoder output directly. Only its own export
// paths may hold a Uint8Array in place of the Files provider's ArrayBuffer.
const homeReadBuffer = (path, data) => data instanceof ArrayBuffer ||
  (bookMarkdown(path) && data instanceof Uint8Array);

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

function requireScopeGuard(guard) {
  if (guard === undefined) return;
  if (typeof guard !== "function") throw Error("Invalid operation scope guard");
  const accepted = guard();
  if (accepted !== true) {
    // Reject async predicates instead of treating their Promise as truthy.
    if (accepted && typeof accepted.catch === "function") accepted.catch(() => {});
    throw Error("Operation scope expired");
  }
}

async function write(dir, name, data, scopeGuard, rollbackNewEmpty = false, atCommit) {
  requireScopeGuard(scopeGuard);
  const prior = scopeGuard === undefined && !rollbackNewEmpty ? true : await existing(dir, name);
  let handle, writer;
  try {
    for (let attempt = 0; ; attempt++) {
      try { handle = await dir.getFileHandle(name, {create:true}); break; }
      catch (error) {if (error.name !== "NotFoundError" || attempt >= 1) throw error;}
    }
    for (let attempt = 0; ; attempt++) {
      try { writer = await handle.createWritable(); break; }
      catch (error) {
        if (error.name !== "NotFoundError" || attempt >= 1) throw error;
        handle = await dir.getFileHandle(name, {create:true});
      }
    }
    requireScopeGuard(scopeGuard);
    await writer.write(data);
    requireScopeGuard(scopeGuard);
    requireScopeGuard(atCommit);
    await writer.close();
  } catch (error) {
    const cleanupFailures=[];
    try {await writer?.abort();} catch (failure) {cleanupFailures.push({step:"abort",message:String(failure?.message || failure)});}
    // Guarded state writes run under the cooperative CAS lock. Remove only a
    // newly created name; existing committed state must never be deleted.
    if ((scopeGuard !== undefined || rollbackNewEmpty) && !prior) {
      try {
        const current = handle && await existing(dir, name);
        if (current && await current.isSameEntry(handle) && (await current.getFile()).size === 0) await dir.removeEntry(name);
      } catch (failure) {
        if (failure?.name !== "NotFoundError") cleanupFailures.push({step:"remove",message:String(failure?.message || failure)});
      }
    }
    if (cleanupFailures.length) {
      const incomplete=new Error(`${error?.message || error}; write cleanup incomplete`,{cause:error});
      incomplete.cleanupIncomplete=true;incomplete.cleanupFailures=cleanupFailures;throw incomplete;
    }
    throw error;
  }
  return handle;
}

// Both callers hold the library save lock. Publish only after close. An
// interrupted first write must not reserve the destination for the next try.
async function writeNew(dir, name, bytes, scopeGuard, atCommit) {
  requireScopeGuard(scopeGuard);
  if (await existing(dir, name)) throw Error("conflict: file already exists in Cavetto Home");
  if (typeof globalThis.FileSystemFileHandle?.prototype.move === "function") {
    const slot = ".cavetto-" + crypto.randomUUID();
    const staging = await dir.getDirectoryHandle(slot, {create:true});
    let published = false;
    try {
      const file = await write(staging, name, bytes, scopeGuard);
      if (await existing(dir, name)) throw Error("conflict: file already exists in Cavetto Home");
      requireScopeGuard(scopeGuard);
      requireScopeGuard(atCommit);
      await file.move(dir, name);
      published = true;
      return file;
    } finally {
      // Do not remove the destination, even when the move result is unknown.
      if (!published) await staging.removeEntry(name).catch(() => {});
      await dir.removeEntry(slot).catch(() => {});
    }
  }
  // OPFS implementations without move can roll back only the unchanged
  // placeholder this locked operation created. Keep ambiguous results.
  const handle = await dir.getFileHandle(name, {create:true});
  const empty = await handle.getFile();
  if (empty.size) throw Error("conflict: file already exists in Cavetto Home");
  try {
    return await write(dir, name, bytes, scopeGuard, false, atCommit);
  } catch (error) {
    try {
      const current = await existing(dir, name);
      if (current && await current.isSameEntry(handle)) {
        const file = await current.getFile();
        if (!file.size && file.lastModified === empty.lastModified) await dir.removeEntry(name);
      }
    } catch {
      // An unverifiable entry may be user data.
    }
    throw error;
  }
}

async function existingDirectory(dir, name) {
  try { return await dir.getDirectoryHandle(name); }
  catch (error) {
    if (error.name === "NotFoundError") return null;
    throw error;
  }
}

async function* homeFiles(dir, prefix = "") {
  for await (const [name, handle] of dir.entries()) {
    const path = prefix + name;
    if (handle.kind === "file") yield {path, handle};
    else if (handle.kind === "directory") yield* homeFiles(handle, path + "/");
  }
}

async function files(root) {
  const names = [];
  for await (const {path} of homeFiles(root)) names.push(path);
  return names.sort();
}

async function digest(buffer) {
  return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", buffer)),
    byte => byte.toString(16).padStart(2, "0")).join("");
}

// Use the same order as cavetto-host-images Edits::apply. The decoder applies
// EXIF orientation before rotation, centered crop, mirror and color edits.
const IMAGE_LIMIT = 48 * 1024 * 1024;
const IMAGE_COUNT = 200;
const IMAGE_EXT = ["jpg", "jpeg", "png", "gif", "bmp", "webp"];
const PREVIEW_EDGE = 256;

// The picker removes imported entries after scanning. A smaller image scan
// would hide every remaining candidate once the first 100 were imported.
function scanLimit(extensions) {
  return extensions.every(ext => IMAGE_EXT.includes(ext)) ? IMAGE_COUNT : 100;
}

/** @param {ArrayBuffer} bytes @param {object} edits @param {"preview"|"export"} size */
async function renderImage(bytes, edits, size) {
  if (bytes.byteLength > IMAGE_LIMIT) throw new Error("Image larger than 48 MiB");
  if (!globalThis.createImageBitmap || !globalThis.OffscreenCanvas) {
    throw new Error("Image editing requires ImageBitmap and OffscreenCanvas");
  }
  const bitmap = await createImageBitmap(new Blob([bytes]));
  try {
    if (bitmap.width > 16384 || bitmap.height > 16384 || bitmap.width * bitmap.height > 32 * 1024 * 1024) {
      throw new Error("Decoded image exceeds the display limit");
    }
    const turn = edits.rotation % 4;
    const width = turn % 2 ? bitmap.height : bitmap.width;
    const height = turn % 2 ? bitmap.width : bitmap.height;
    const cropWidth = edits.square ? Math.min(width, height) : width;
    const cropHeight = edits.square ? Math.min(width, height) : height;
    const ratio = size === "preview" ? Math.min(1, PREVIEW_EDGE / Math.max(cropWidth, cropHeight)) : 1;
    const canvas = new OffscreenCanvas(Math.max(1, Math.round(cropWidth * ratio)), Math.max(1, Math.round(cropHeight * ratio)));
    const ctx = canvas.getContext("2d", {willReadFrequently:true});
    if (!ctx) throw new Error("Image canvas unavailable");
    ctx.scale(canvas.width / cropWidth, canvas.height / cropHeight);
    if (edits.mirror) {
      ctx.translate(cropWidth, 0);
      ctx.scale(-1, 1);
    }
    ctx.translate(-Math.floor((width - cropWidth) / 2), -Math.floor((height - cropHeight) / 2));
    if (turn === 1) ctx.transform(0, 1, -1, 0, width, 0);
    if (turn === 2) ctx.transform(-1, 0, 0, -1, width, height);
    if (turn === 3) ctx.transform(0, -1, 1, 0, 0, height);
    ctx.drawImage(bitmap, 0, 0);
    const brightness = Math.min(90, Math.max(-90, edits.brightness));
    if (edits.monochrome || brightness) {
      const rows = Math.max(1, Math.floor(524288 / canvas.width));
      for (let y = 0; y < canvas.height; y += rows) {
        if (y) await new Promise(resolve => setTimeout(resolve, 0));
        const stripe = ctx.getImageData(0, y, canvas.width, Math.min(rows, canvas.height - y));
        const pixels = stripe.data;
        for (let i = 0; i < pixels.length; i += 4) {
          if (edits.monochrome) {
            const luma = Math.floor((2126 * pixels[i] + 7152 * pixels[i + 1] + 722 * pixels[i + 2]) / 10000);
            pixels[i] = pixels[i + 1] = pixels[i + 2] = luma;
          }
          pixels[i] += brightness;
          pixels[i + 1] += brightness;
          pixels[i + 2] += brightness;
        }
        ctx.putImageData(stripe, 0, y);
      }
    }
    const png = await canvas.convertToBlob({type:"image/png"});
    if (png.type !== "image/png") throw new Error("PNG conversion unsupported");
    if (size === "preview" && png.size > 288 * 1024) throw new Error("Preview exceeds display limit");
    return png;
  } finally {
    bitmap.close();
  }
}

function previewUri(png) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(new Error("Cannot read preview"));
    reader.onabort = () => reject(new Error("Preview cancelled"));
    reader.readAsDataURL(png);
  });
}

// Keep the full text. Earlier versions silently discarded everything after
// 900 characters per line and after 2,000 lines. Preserve Unicode code points
// at page breaks and reject oversized books before modifying the shelf.
const BOOK_LIMIT = 32 * 1024 * 1024;
const archiveBooks = Symbol("archive damaged Books index");
const BOOK_INDEX_LIMIT = 64 * 1024 * 1024;
const BOOK_EXCERPT_LIMIT = 500;
function webBook(path, bytes) {
  if (bytes.byteLength > BOOK_LIMIT) throw Error("Book larger than 32 MiB");
  const text = new TextDecoder("utf-8", {fatal:true}).decode(bytes);
  const passages = [], chapters = [];
  let title = path;
  let heading = title;
  const label = value => [...value.slice(0, 240)].slice(0, 120).join("");
  function push(passage) {
    if (!passage.trim()) return;
    if (passages.length >= 120000) throw Error("Too many passages");
    if (chapters.at(-1)?.[1] !== heading) {
      if (chapters.length >= 4096) throw Error("Too many chapters");
      chapters.push([passages.length, heading]);
    }
    passages.push(passage);
  }
  function append(line) {
    let size = 0, start = 0, end = 0;
    for (const ch of line) {
      const code = ch.codePointAt(0);
      const length = code < 128 ? 1 : code < 2048 ? 2 : code < 65536 ? 3 : 4;
      if (size + length > 900) {
        push(line.slice(start, end));
        start = end;
        size = 0;
      }
      end += ch.length;
      size += length;
    }
    push(line.slice(start));
  }
  if (/\.html?$/i.test(path)) {
    // Template contents remain inert. Never mount them into the document,
    // load a linked resource, or interpret script and styling as book text.
    const template = document.createElement("template");
    template.innerHTML = text;
    const walker = document.createTreeWalker(template.content, NodeFilter.SHOW_TEXT);
    for (let node; (node = walker.nextNode());) {
      const parent = node.parentElement;
      if (parent?.closest("script,style,template,noscript,nav,svg,[hidden]")) continue;
      const line = node.data.trim();
      if (!line) continue;
      if (parent?.matches("title")) {
        title = heading = label(line);
        continue;
      }
      if (parent?.closest("h1,h2,h3,h4,h5,h6")) heading = label(line);
      append(line);
    }
    template.content.replaceChildren();
  } else {
    const markdown = /\.(md|markdown)$/i.test(path);
    for (const [raw] of text.matchAll(/[^\r\n]+/g)) {
      let line = raw.trim();
      if (!line) continue;
      if (markdown && /^#{1,6}\s/.test(line)) {
        line = line.replace(/^#{1,6}\s+/, "");
        heading = label(line);
      } else if (/^(Chapter |CHAPTER )/.test(line) || (line.startsWith("第") && line.includes("章") && line.length < 240)) {
        heading = label(line);
      }
      append(line);
    }
  }
  if (!passages.length) throw Error("No readable text in this publication");
  return {title, chapters, passages};
}

function chapterAt(record, position) {
  return record.chapters?.findLast(([start]) => start <= position)?.[1] ?? "Section 1";
}

async function exportData(folder, record) {
  const bytes = new TextEncoder().encode(record.text);
  const sha256 = await digest(bytes);
  if (sha256 !== record.reader.id) throw Error("Article integrity failure");
  const name = (record.kind === "excerpt" ? "excerpt-" : "article-") + sha256.slice(0, 16) + ".txt";
  const file = folder + "/" + name;
  return {file, name, sha256, bytes};
}

const LAST_SAVE = "last-save.json";
const STATE_PATHS = {
  "shell.json": ["system", "presentation", "shell.json"],
  "workspace.json": ["system", "presentation", "workspace.json"],
  "builtin-access.json": ["system", "presentation", "builtin-access.json"],
  "builtin-denial-intent.json": ["system", "presentation", "builtin-denial-intent.json"],
  "board.json": ["sandboxes", "staging-board", "business", "board.json"],
  [BOARD_FILE_SNAPSHOTS]: ["sandboxes", "staging-board", "business", BOARD_FILE_SNAPSHOTS],
  [FILE_SHARE_POLICY]: ["system", "presentation", FILE_SHARE_POLICY],
  [BOARD_EDIT_ACCESS]: ["sandboxes", "staging-board", "business", BOARD_EDIT_ACCESS],
  [BOARD_EDITS]: ["sandboxes", "staging-board", "business", BOARD_EDITS],
  "reader-progress.json": ["sandboxes", "feed-reader", "business", "reader-progress.json"],
  "reader-titles.json": ["sandboxes", "feed-reader", "business", "reader-titles.json"],
  "reader-source.json": ["sandboxes", "feed-reader", "business", "reader-source.json"],
  "reader-subscriptions.json": ["sandboxes", "feed-reader", "business", "reader-subscriptions.json"],
  "reader-site-feed.json": ["sandboxes", "feed-reader", "business", "reader-site-feed.json"],
  "last-save.json": ["sandboxes", "file-manager", "business", "last-save.json"],
  "home.json": ["sandboxes", "home", "business", "home.json"],
  "home.previous.json": ["sandboxes", "home", "business", "home.previous.json"],
  "images.json": ["sandboxes", "images", "business", "images.json"],
  "images.export.json": ["sandboxes", "images", "business", "images.export.json"],
  "books.json": ["sandboxes", "books", "business", "books.json"],
  "books.view.json": ["sandboxes", "books", "storage", "view.json"],
  "books.export.json": ["sandboxes", "books", "business", "books.export.json"],
  "books.previous.json": ["sandboxes", "books", "business", "books.previous.json"],
  "books.damaged.json": ["sandboxes", "books", "business", "books.damaged.json"],
  "videos.json": ["sandboxes", "video", "business", "videos.json"],
};
const SANDBOX_AREAS = ["storage", "business", "cache"];
const BOARD_LIMIT = 4096;
const BOARD_BYTES = 512 * 1024;
function validBoard(value) {
  return Array.isArray(value) && value.length <= BOARD_LIMIT &&
    new Set(value).size === value.length &&
    value.every(id => typeof id === "string" && /^[0-9a-f]{64}$/.test(id));
}
function checkBoard(current, expected, next) {
  if (!validBoard(current) || !validBoard(expected) || !validBoard(next) ||
      JSON.stringify(current) !== JSON.stringify(expected)) {
    throw Error("Board changed or is unreadable. Check the saved collection and retry.");
  }
}


function statePath(key) {
  if (typeof key !== "string" || !Object.hasOwn(STATE_PATHS, key)) {
    throw Error("Unknown Foundation state key: " + key);
  }
  return STATE_PATHS[key];
}

async function directoryPath(start, segments, create) {
  let dir = start;
  for (const segment of segments) dir = await dir.getDirectoryHandle(segment, {create});
  return dir;
}

async function readPath(root, segments, fallback, limit = Infinity) {
  try {
    const dir = await directoryPath(root, segments.slice(0, -1), false);
    const handle = await existing(dir, segments[segments.length - 1]);
    if (!handle) return fallback;
    const file = await handle.getFile();
    if (file.size > limit) throw Error("Saved state exceeds the size limit");
    return JSON.parse(await file.text());
  } catch (error) {
    if (error.name === "NotFoundError") return fallback;
    throw error;
  }
}

async function writePath(root, segments, value, limit = Infinity, scopeGuard, rollbackNewEmpty = false) {
  const data = new Blob([JSON.stringify(value)], {type:"application/json"});
  if (data.size > limit) throw Error("Saved state exceeds the size limit");
  requireScopeGuard(scopeGuard);
  const dir = await directoryPath(root, segments.slice(0, -1), true);
  await write(dir, segments[segments.length - 1], data, scopeGuard, rollbackNewEmpty);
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
      // A previous interrupted copy or a same-name user file can already
      // exist. Only remove an old copy after verifying the destination.
      const source = await handle.getFile();
      let destination = await existing(target, name);
      if (!destination) destination = await write(target, name, source);
      const copy = await destination.getFile();
      if (source.size === copy.size && await digest(await source.arrayBuffer()) === await digest(await copy.arrayBuffer())) {
        await legacy.removeEntry(name);
      }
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
const localRecovery = new WeakMap();
const confirmedLocal = new WeakMap();

// A second tab, a normal visit and a prior Files result cannot claim the
// reminder. This navigation entry holds only an opaque reference. It never
// authorizes reading a file, issuing a new save or resuming a remote request.
function activityReminder() {
  const entry = globalThis.navigation?.currentEntry?.key;
  if (!entry || self !== top || !isSecureContext || !crypto.randomUUID) return;
  let pending;
  function discard() {
    pending = undefined;
    try {
      const state = history.state;
      if (state?.cavettoUnread?.entry === entry && Object.keys(state).length === 1) history.replaceState(null, "");
    } catch { /* Presentation state is optional. */ }
  }
  try {
    const prior = history.state?.cavettoUnread;
    if (prior?.entry === entry) {
      discard();
      if (history.state === null && performance.getEntriesByType("navigation")[0]?.type === "reload") pending = prior;
    }
    // The site reloads BFCache restores. Retire this entry before that reload.
    window.addEventListener("pageshow", event => { if (event.persisted) discard(); }, {capture:true});
  } catch { return; }
  return {
    discard,
    get pending() { return pending; },
    owns(tag) {
      try {
        const state = history.state, marker = state?.cavettoUnread;
        return !pending && !!tag && marker?.entry === entry && Object.keys(state).length === 1 &&
          navigation.currentEntry?.key === entry && marker.nonce === tag.nonce &&
          marker.generation === tag.generation && marker.board === tag.board && marker.files === tag.files;
      } catch { return false; }
    },
    remember(tag) {
      try {
        if (tag && history.state === null && navigation.currentEntry?.key === entry) {
          const {nonce, generation, board, files} = tag;
          history.replaceState({cavettoUnread:{entry, nonce, generation, board, files}}, "");
        }
      } catch { /* No reminder when the browser declines a state change. */ }
    },
  };
}

async function lastSave(library, remote, recovery) {
  try {
    const record = await library.read(LAST_SAVE, null);
    if (record === null) return null;
    if (recovery && (!recovery.current() || Object.hasOwn(record, "webdav"))) return {status:"unknown"};
    if (record.webdav === 1) return remote?.restore(record) ?? {status:"unknown"};
    const {folder, sha256, bytes, result} = record;
    if (!Object.values(FOLDERS).includes(folder) || typeof sha256 !== "string" ||
        !/^[0-9a-f]{64}$/.test(sha256) || !Number.isInteger(bytes) ||
        bytes <= 0 || bytes > 256 * 1024) return {status:"unknown"};
    // Older completed excerpts identify themselves only by their exact
    // result path. A new excerpt must keep that target even with no result.
    if (record.kind !== undefined && record.kind !== "excerpt") return {status:"unknown"};
    const excerpt = folder + "/excerpt-" + sha256.slice(0, 16) + ".txt";
    const file = record.kind === "excerpt" || result?.file === excerpt
      ? excerpt : folder + "/article-" + sha256.slice(0, 16) + ".txt";
    if (result?.file !== undefined && result.file !== file) return {status:"unknown"};
    if (result?.status === "conflict" && result.file === file) return {status:"conflict", file};
    if (result?.status === "cancelled") return {status:"cancelled"};
    if (result?.status === "failed") return {status:"failed"};
    // Both an interrupted save and a failed read-back leave authorship unconfirmed.
    const unconfirmed = result === null ||
      (result?.status === "unknown" && !Array.isArray(result) && Object.keys(result).length === 1);
    if (!unconfirmed && (result?.status !== "saved" || result.file !== file ||
        result.sha256 !== sha256 || result.bytes !== bytes)) return {status:"unknown"};
    async function authorized() {
      if (!recovery.current()) return false;
      if (recovery.preview) return true;
      const policy = await library.read(BUILTIN_ACCESS_KEY, undefined, BUILTIN_ACCESS_LIMIT);
      return recovery.current() && recovery.condition?.(policy) === true;
    }
    function sameJournal(current) {
      return current != null && !Object.hasOwn(current, "webdav") &&
        current.folder === folder && current.kind === record.kind &&
        current.sha256 === sha256 && current.bytes === bytes &&
        current.result?.status === "unknown" && !Array.isArray(current.result) &&
        Object.keys(current.result).length === 1 && Object.hasOwn(current.result, "status");
    }
    if (recovery) {
      if (!unconfirmed || !sameJournal(record) || recovery.file !== file ||
          recovery.sha256 !== sha256 || recovery.bytes !== bytes ||
          !await authorized() || !recovery.current()) return {status:"unknown"};
    }
    const actual = await library.contents(file, bytes);
    if (actual?.byteLength === bytes && await digest(actual) === sha256) {
      if (recovery && (!recovery.current() || !sameJournal(await library.read(LAST_SAVE, null)) ||
          !await authorized() || !recovery.current())) return {status:"unknown"};
      const receipt = {status:unconfirmed ? "recovered" : "saved", file, sha256, bytes};
      const tag = record.activity;
      if (!unconfirmed && !Object.hasOwn(record, "webdav") && typeof tag?.nonce === "string" &&
          Object.keys(tag).length === 2 &&
          /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(tag.nonce) &&
          Number.isSafeInteger(tag.generation) && tag.generation >= 0) {
        try {
          if (JSON.stringify(await library.read(LAST_SAVE, null)) === JSON.stringify(record)) {
            confirmedLocal.set(receipt, tag);
          }
        } catch { /* A reminder also needs an unchanged journal. */ }
      }
      return receipt;
    }
  } catch {
    // A missing file, unreadable record or storage error cannot prove success.
  }
  return {status:"unknown"};
}

// Files owns the cancellation boundary. A view can detach and later read
// the latest snapshot. Only the current generation can observe its task.
function startSave(library, folder, record, id, wake, remote, transfer, authority, recoveryScope) {
  const controller = new AbortController();
  const totalBytes = transfer?.verify?.bytes ?? new TextEncoder().encode(record.text).length;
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
    if (authority) {
      try {
        requireScopeGuard(authority.scopeGuard);
        const policy = await library.read(authority.key, undefined, authority.limit);
        // Files can accept Stop while the policy read holds the save lock.
        // Never replace that decision with a new preparing phase.
        if (cancelled()) return {status:"cancelled"};
        requireScopeGuard(() => authority.condition(policy));
        requireScopeGuard(authority.scopeGuard);
      } catch {
        return cancelled() ? {status:"cancelled"} : {status:"failed", reason:"Save access expired or revoked"};
      }
    }
    update("preparing");
    const verify = transfer?.verify;
    const data = verify
      ? {...verify, name:"article-" + verify.sha256.slice(0, 16) + ".txt"}
      : await exportData(folder, record);
    if (cancelled()) return {status:"cancelled"};
    if (transfer && !transfer.live()) return {status:verify ? "unknown" : "failed"};
    const intent = {...(transfer ? {webdav:1} : {folder}), sha256:data.sha256, bytes:totalBytes, result:null};
    if (!transfer && record.kind === "excerpt") intent.kind = "excerpt";
    // Check the current durable version under the same lock as local saves.
    // A read-only check never overwrites a newer journal or admits a PUT.
    if (verify) {
      const current = await library.read(LAST_SAVE, null);
      if (cancelled()) return {status:"cancelled"};
      if (!remote.matches(current, verify)) {
        remote.restore(null);
        return {status:"unknown"};
      }
    } else {
      await library.store(LAST_SAVE, intent);
      remote?.restore(transfer ? intent : null);
    }
    try {
      let result, published = false;
      if (cancelled()) {
        result = {status:"cancelled"};
      } else {
        // No await between the final cancellation check and committing.
        // From here only a verified storage outcome can settle the task.
        update("committing", totalBytes);
        const reading = () => {
          published = true;
          update("verifying");
        };
        if (authority) requireScopeGuard(authority.scopeGuard);
        result = transfer ? await transfer.send(data, reading, authority?.scopeGuard)
          : authority ? await library.saveAuthorized(folder, data, reading, authority)
          : await library.save(folder, data, reading);
      }
      if (!verify) {
        const journal = {...intent, result:transfer ? {status:result.status} : result};
        try {
          if (!transfer && authority && recoveryScope?.reminders && result.status === "saved" &&
              result.file === data.file && result.sha256 === data.sha256 && result.bytes === totalBytes &&
              authority.scopeGuard()) {
            journal.activity = {nonce:crypto.randomUUID(), generation:recoveryScope.lease.rule.generation};
          }
        } catch { /* The optional reminder must not prevent saving the receipt. */ }
        try {
          await library.store(LAST_SAVE, journal);
        } catch (error) {
          if (!journal.activity) throw error;
          // The receipt can fit even when the optional reminder does not.
          delete journal.activity;
          await library.store(LAST_SAVE, journal);
        }
        try {
          if (journal.activity && authority.scopeGuard()) {
            // Keep public release identities on this page, never a grant or a lease.
            const {caller, provider} = recoveryScope.lease.rule.grant;
            confirmedLocal.set(result, {...journal.activity, board:caller.digest, files:provider.digest});
          }
        } catch { /* The optional reminder must not invalidate the saved receipt. */ }
        if (transfer) remote.restore(journal);
        // The backend entered read-back and the final unknown was journaled.
        // An intent alone cannot distinguish a conflict from a published copy.
        else if (published && recoveryScope && result.status === "unknown") {
          localRecovery.set(result, {...recoveryScope, id, file:data.file, sha256:data.sha256, bytes:totalBytes});
        }
      }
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
      // A failed or cancelled read-only check says nothing about the
      // original PUT. Keep it unconfirmed and eligible for another GET.
      if (transfer?.verify && task.result?.status !== "recovered") {
        task.result = {status:"unknown"};
      }
      update("finished");
    }
  }
  void run();
  return task;
}

async function save(root, folder, {file, name, sha256, bytes}, verifying, remember, scopeGuard) {
  const dir = await folderHandle(root, folder);
  if (await existing(dir, name)) return {status:"conflict", file};
  try {
    const handle = await writeNew(dir, name, bytes, scopeGuard);
    verifying();
    const published = await handle.getFile();
    const actual = await published.arrayBuffer();
    if (await digest(actual) === sha256) {
      // A copy verified independently of the optional preview index remains saved.
      try { await remember(file, published, sha256); }
      catch { /* The same file can still be selected as an older export. */ }
      return {status:"saved", file, sha256, bytes:actual.byteLength};
    }
  } catch {
    if (!await existing(dir, name)) return {status:"failed"};
  }
  return {status:"unknown"};
}

// Resolve every deletion target before touching either backend. The eight
// active built-ins have no retained or individually removable sandboxes.
function cleanupPlan(scope, app) {
  const system = [["system", "cache"]];
  const apps = APPS.map(id => ["sandboxes", id, "cache"]);
  if (scope === "app_caches" || scope === "apps") {
    if (app == null) return {scope:"app_caches:all", paths:apps};
    if (!APPS.includes(app)) throw Error("Unknown application cache");
    return {scope:"app_caches:" + app, paths:[["sandboxes", app, "cache"]]};
  }
  if (scope === "retained" || scope === "retained_app_sandbox") {
    throw Error("UNSUPPORTED_CAPABILITY: browser storage is unavailable");
  }
  if (app != null) throw Error("Only app_caches accepts an application ID");
  if (scope === "system_caches" || scope === "system") return {scope:"system_caches", paths:system};
  if (scope === "all_caches" || scope === "caches") return {scope:"all_caches", paths:system.concat(apps)};
  throw Error("Unknown cache cleanup scope");
}

function cleanupReceipt(plan, root, bytes, files) {
  return {
    scope:plan.scope,
    reclaimed_bytes:bytes,
    reclaimed_files:files,
    cleared_paths:plan.paths.map(parts => root + "/" + parts.join("/")),
    cavetto_home_untouched:true,
  };
}

function relativeParts(relative) {
  if (typeof relative !== "string" || !relative || /[\\\u0000-\u001f\u007f]/.test(relative) ||
      relative.split("/").some(part => !part || part.startsWith("."))) {
    throw Error("Choose a visible file inside the library");
  }
  return relative.split("/");
}

// A Files action may open the browser's own picker, but cannot choose a
// source path or a destination. The file handle never leaves the coordinator.
const IMPORT_LIMIT = 32 * 1024 * 1024;
function plainImportName(name) {
  return typeof name === "string" && name.length > 0 && !name.startsWith(".") && name === name.trim() &&
    !/[/\\\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/.test(name) &&
    new TextEncoder().encode(name).length <= 255;
}

function supportedImport(name, extensions) {
  return name.includes(".") && extensions.includes(name.split(".").pop().toLowerCase());
}

// Mirror the native Files provider. The storage inventory and media scans
// have different scopes and must not be forwarded to the Files VM.
function fileManagerNames(paths, extensions) {
  const visible = [];
  for (const path of paths) {
    if (typeof path !== "string") continue;
    const parts = path.split("/");
    let allowed = false;
    if (parts.length === 2) {
      const [folder, name] = parts;
      if (folder === "Imports") {
        allowed = plainImportName(name) && supportedImport(name, extensions);
      } else {
        allowed = Object.values(FOLDERS).includes(folder) && /^(?:article|excerpt)-[0-9a-f]{16}\.txt$/.test(name);
      }
    } else if (parts.length === 3) {
      allowed = bookMarkdown(path) ||
        imagePng(path);
    }
    if (!allowed) continue;
    if (visible.length >= 4096) return null;
    visible.push(path);
  }
  // Reserve 64 KiB in the 1 MiB Files Worker mailbox for the envelope,
  // storage summary, save task and receipt. Never present a truncated list.
  return new TextEncoder().encode(JSON.stringify(visible)).length <= 960 * 1024 ? visible : null;
}

async function importFile(library, extensions, file, cancelled, beginWrite) {
  if (!file || cancelled()) return "Selection cancelled.";
  const name = file.name;
  if (!plainImportName(name)) {
    return "Choose a visible file with a shorter, plain name.";
  }
  if (!supportedImport(name, extensions)) {
    return extensions.includes("epub") ? "Unsupported format. Choose a photo, book or video."
      : "Unsupported format. Choose a photo, text or HTML book, or video.";
  }
  const caption = CAPTION_EXTENSIONS.includes(name.split(".").pop().toLowerCase());
  if (caption && (!file.size || file.size > CAPTION_LIMIT)) return "Choose nonempty subtitles up to 512 KiB.";
  if (!file.size || file.size > IMPORT_LIMIT) return "Choose a nonempty file up to 32 MiB.";
  const destination = "Imports/" + name;
  const bytes = await file.arrayBuffer();
  if (cancelled()) return "Selection cancelled.";
  if (bytes.byteLength !== file.size) return "The source changed during import. Try again.";
  const hash = await digest(bytes);
  if (cancelled()) return "Selection cancelled.";
  // Home writes cannot be withdrawn. Retire the cancel ID before starting
  // the write, even if the page still shows the previous selection frame.
  beginWrite();
  try {
    await library.writeHome(destination, bytes, supportedImport(name, ["epub"]) ? hash : undefined);
  } catch (error) {
    return error.message?.startsWith("conflict:") ? "Already exists. Existing file unchanged." :
      "Could not write to Home. Check your available storage.";
  }
  try {
    if (await digest(await library.readHome(destination, IMPORT_LIMIT)) === hash) {
      return {message:"Imported · " + destination, destination};
    }
  } catch {
    // A read failure after a committed write cannot establish a failed write.
  }
  return "Could not verify the copy. Check Files before retrying.";
}

function chooseImport(library, extensions, localFiles, gesture, copying) {
  let stopped = false, cancelId = crypto.randomUUID();
  const choice = localFiles.chooseLocalFile(gesture, extensions);
  const result = choice.result.then(async ({file, code}) => {
    if (code === "DENIED") return "Select Import a file directly in the browser to allow file access.";
    if (code === "TIMEOUT") return "Selection timed out. Choose a file again.";
    if (code === "BUSY") return "Finish choosing the other file first.";
    try {
      return await importFile(library, extensions, file, () => stopped, () => {
        cancelId = undefined;
        copying();
      });
    } catch { return "Could not read that file. Choose an accessible file."; }
  });
  return {
    get cancelId() { return cancelId; },
    cancel() {
      if (!cancelId) return false;
      cancelId = undefined;
      stopped = true;
      choice.cancel();
      return true;
    },
    result,
  };
}

// The page stores the parsed projection, never a filename or the original
// XML. A restart only reads this private local copy and never resubmits it.
const READER_SOURCE = "reader-source.json";
const READER_LIMIT = 9 << 20; // 2 MiB feed, duplicated page/export text and JSON escaping
async function checkedArticles(records) {
  if (!Array.isArray(records) || !records.length || records.length > 64) {
    throw Error("Invalid article count");
  }
  const result = new Map();
  const encoder = new TextEncoder();
  for (const item of records) {
    const {reader, text} = item ?? {};
    const {id, title, pages} = reader ?? {};
    if (typeof id !== "string" || !/^[a-f0-9]{64}$/.test(id) || result.has(id) ||
        typeof title !== "string" || title.length > 2048 || Array.from(title).length > 1024 ||
        typeof text !== "string" || !text.startsWith(title + "\n") ||
        !Array.isArray(pages) || !pages.length || pages.length > Math.ceil((256 << 10) / 320) ||
        !pages.every(page => typeof page === "string" && page.length <= 640 && Array.from(page).length <= 320) ||
        !text.endsWith("\n\n" + pages.join("") + "\n")) throw Error("Invalid article");
    const bytes = encoder.encode(text);
    if (bytes.length > (256 << 10) || await digest(bytes) !== id) throw Error("Damaged article");
    result.set(id, {reader:{id, title, pages}, text});
  }
  // Keep headroom for the state envelope in the 8 MiB Reader mailbox.
  const payload = JSON.stringify(Array.from(result.values(), item => item.reader));
  if (encoder.encode(payload).length > (7 << 20)) throw Error("Reader data is too large");
  return result;
}

// Private to Foundation. Never project install records, file handles or
// authority into an application VM, Home or the development bridge.
const packages = Symbol("signed packages");
const businessPath = (id, installation, slot) =>
  ["sandboxes", id, "business", installation, slot + ".json"];

class HomeFileTooLarge extends Error {
  constructor() { super("Library file exceeds the size limit"); }
}

class BoardChanged extends Error {}

function matchesBoard(saved, expected) {
  return Array.isArray(saved) && saved.length === expected.length &&
    saved.every((id, index) => id === expected[index]);
}

function validHomeVersion(value) {
  return typeof value?.version === "string" && /^[0-9a-f-]{36}$/.test(value.version)
    && typeof value.sha256 === "string" && /^[0-9a-f]{64}$/.test(value.sha256)
    && Number.isSafeInteger(value.bytes) && value.bytes > 0;
}

function checkHomeVersion(saved, selected, limit) {
  if (!validHomeVersion(saved) || saved.version !== selected.version || saved.sha256 !== selected.sha256 ||
      saved.bytes !== selected.bytes || saved.bytes > limit) throw Error("Home file changed");
}

const BOARD_ITEM_TYPES = {
  "image-item": {dir:"shared-images", type:"image/png", limit:BOARD_IMAGE_LIMIT},
  "history-text": {dir:"shared-history", type:"application/json", limit:6 * BOARD_HISTORY_LIMIT + 4096},
};
const boardItemPath = kind => ["sandboxes", "staging-board", "business", BOARD_ITEM_TYPES[kind].dir];

function boardItemBlob(kind, data) {
  const rule = BOARD_ITEM_TYPES[kind];
  if (!(data instanceof Blob) || data.size <= 0 || data.size > rule.limit) throw Error("Invalid Board snapshot");
  return data.slice(0, data.size, rule.type);
}

export async function openLibrary(installation, authority) {
  const name = installation ? "cavetto-foundation-" + installation : "cavetto-foundation";
  const lock = "cavetto-save/" + name;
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
    await navigator.locks.request(lock, () => migrateLegacyHome(root, home));
    const opfsSpaceReport = async (includeEntries = true) => {
      const homeEntries = [];
      let homeBytes = 0;
      let homeCount = 0;
      for await (const {path, handle} of homeFiles(home)) {
        const file = await handle.getFile();
        homeCount += 1;
        homeBytes += file.size;
        if (includeEntries) {
          homeEntries.push({relative_path:path, bytes:file.size, sha256:await digest(await file.arrayBuffer())});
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
          file_count: homeCount,
          ...(includeEntries ? {entries:homeEntries} : {}),
        },
        host_directory_sync_supported: false,
        host_directory_sync_note: "UNSUPPORTED_CAPABILITY: host-directory sync is deferred across all 6 platforms (Web OPFS included)",
      };
    };
    const cleanupOpfsCaches = async (scope, app) => {
      const plan = cleanupPlan(scope, app);
      return navigator.locks.request("cavetto-cache/" + name, async () => {
        let bytes = 0;
        let files = 0;
        for (const path of plan.paths) {
          const cacheDir = await directoryPath(root, path, true);
          const stats = await clearDirectory(cacheDir);
          bytes += stats.bytes;
          files += stats.files;
        }
        return cleanupReceipt(plan, "OPFS:" + name, bytes, files);
      });
    };
    const homeBlob = async (relative, limit = Infinity) => {
      const parts = relativeParts(relative);
      const dir = await directoryPath(home, parts.slice(0, -1), false);
      const handle = await existing(dir, parts[parts.length - 1]);
      if (!handle || handle.kind !== "file") throw Error("Library file not found");
      const file = await handle.getFile();
      if (file.size > limit) throw new HomeFileTooLarge();
      return file;
    };
    const versionPath = async relative => ["system", "home-versions",
      await digest(new TextEncoder().encode(relative)) + ".json"];
    const homeRecord = async relative => readPath(root, await versionPath(relative), undefined, 1024);
    const rememberHome = async (relative, file, sha256, guard, version = crypto.randomUUID()) => {
      const path = await versionPath(relative);
      const record = {version, sha256, bytes:file.size, modified:file.lastModified};
      await writePath(root, path, record, 1024, guard);
      return record;
    };
    const withHomeSelection = async (relative, limit, signal, use, capture, inspectLegacy) => {
      const parts = relativeParts(relative);
      const find = async () => existing(await directoryPath(home, parts.slice(0, -1), false), parts.at(-1));
      const entry = await find();
      if (!entry) throw Error("Home file changed");
      const selected = await entry.getFile();
      if (!selected.size || selected.size > limit) throw new HomeFileTooLarge();
      const saved = await homeRecord(relative);
      if (saved !== undefined && (!validHomeVersion(saved) || saved.bytes !== selected.size ||
          saved.modified !== selected.lastModified)) throw Error("Home file changed");
      const version = saved?.version ?? crypto.randomUUID();
      return use(version, guard => navigator.locks.request(lock, {signal}, async () => {
        const current = await find();
        const metadata = await homeRecord(relative);
        if (saved) {
          checkHomeVersion(metadata, saved, limit);
          if (metadata.modified !== saved.modified) throw Error("Home file changed");
        } else if (metadata !== undefined) throw Error("Home file changed");
        if (!current || !await current.isSameEntry(entry)) throw Error("Home file changed");
        const file = await current.getFile();
        if (file.size !== selected.size || file.lastModified !== selected.lastModified) throw Error("Home file changed");
        requireScopeGuard(guard);
        // Read the snapshot captured by the original selection. An invalidated
        // browser snapshot cannot be substituted with a new File at this path.
        const bytes = new Uint8Array(await selected.arrayBuffer());
        if (bytes.byteLength !== selected.size || bytes.byteLength > limit) throw Error("Home file changed");
        if (!saved) inspectLegacy?.(bytes);
        const sha256 = await digest(bytes);
        requireScopeGuard(guard);
        if (saved && saved.sha256 !== sha256) throw Error("Home file changed");
        const record = saved ?? await rememberHome(relative, file, sha256, guard, version);
        requireScopeGuard(guard);
        capture?.({...record, entry});
        return bytes;
      }));
    };
    const homeVersion = async relative => {
      const record = await homeRecord(relative);
      if (!validHomeVersion(record) || !Number.isSafeInteger(record.modified)) return;
      const parts = relativeParts(relative);
      const dir = await directoryPath(home, parts.slice(0, -1), false);
      const entry = await existing(dir, parts.at(-1));
      if (entry?.kind === "file") return {...record, entry};
    };
    const readVersionedHome = (relative, selected, limit, guard) => navigator.locks.request(lock, async () => {
      requireScopeGuard(guard);
      const current = await homeVersion(relative);
      checkHomeVersion(current, selected, limit);
      if (current.modified !== selected.modified || !await current.entry.isSameEntry(selected.entry)) {
        throw Error("Home file changed");
      }
      requireScopeGuard(guard);
      const file = await current.entry.getFile();
      if (file.size !== selected.bytes || file.lastModified !== selected.modified) throw Error("Home file changed");
      requireScopeGuard(guard);
      return new Uint8Array(await file.arrayBuffer());
    });
    const writeHome = async (relative, bytes, sha256) => {
      const parts = relativeParts(relative);
      await navigator.locks.request(lock, async () => {
        const dir = await directoryPath(home, parts.slice(0, -1), true);
        const leaf = parts[parts.length - 1];
        if (await existing(dir, leaf)) throw Error("conflict: file already exists in Cavetto Home");
        const entry = await writeNew(dir, leaf, bytes);
        if (sha256 !== undefined) {
          try {
            await rememberHome(relative, await entry.getFile(), sha256);
          } catch {
            // Files can still verify its committed copy. Books leaves it unversioned.
          }
        }
      });
    };
    const replaceState = (key, value, limit, validateCurrent, scopeGuard, authority, source) => navigator.locks.request(lock, async () => {
      const current = await readPath(root, statePath(key), undefined, limit);
      validateCurrent(current);
      const checks = Array.isArray(authority) ? authority : authority ? [authority] : [];
      for (const check of checks) {
        const policy=await readPath(root,statePath(check.key),undefined,check.limit);
        requireScopeGuard(()=>check.condition(policy));
      }
      requireScopeGuard(scopeGuard);
      if (source) {
        const {file, pin, contents} = source;
        const current = await homeVersion(file);
        checkHomeVersion(current, pin, contents.length);
        if (current.modified !== pin.modified || !await current.entry.isSameEntry(pin.entry)) throw Error("Home file changed");
        const selected = await current.entry.getFile();
        requireScopeGuard(scopeGuard);
        if (selected.lastModified !== pin.modified || selected.size !== pin.bytes ||
            !sameFileBytes(await selected.arrayBuffer(), contents)) throw Error("Home file changed");
      }
      await writePath(root, statePath(key), value, limit, scopeGuard, key === "board.json" || key === BOARD_FILE_SNAPSHOTS);
    });
    const scanHome = async (extensions, limit, {namesOnly = false} = {}) => {
      const found = [];
      const count = scanLimit(extensions);
      const walk = async (dir, prefix, depth) => {
        if (depth > 3 || found.length >= count) return;
        for await (const [entryName, handle] of dir.entries()) {
          if (found.length >= count) return;
          if (entryName.startsWith(".")) continue;
          const rel = prefix ? prefix + "/" + entryName : entryName;
          if (handle.kind === "directory") {
            await walk(handle, rel, depth + 1);
          } else if (handle.kind === "file") {
            const ext = entryName.split(".").pop().toLowerCase();
            if (extensions.includes(ext) && (namesOnly || (await handle.getFile()).size <= limit)) found.push(rel);
          }
        }
      };
      await walk(home, "", 0);
      return found.sort();
    };
    // Serialize the absence check, creation and rollback across Board writers
    // for this library. Never infer ownership from an empty index on restore.
    const storeBoard = (value, limit = Infinity, expected) => navigator.locks.request("cavetto-board/" + name, async () => {
      const path = statePath("board.json");
      if (expected !== undefined) {
        const saved = await readPath(root, path, [], limit).catch(() => null);
        if (!matchesBoard(saved, expected)) throw new BoardChanged();
      }
      const dir = await directoryPath(root, path.slice(0, -1), true);
      const leaf = path.at(-1);
      if (await existing(dir, leaf)) return writePath(root, path, value, limit);
      const data = new Blob([JSON.stringify(value)], {type:"application/json"});
      if (data.size > limit) throw Error("Saved state exceeds the size limit");
      const created = await dir.getFileHandle(leaf, {create:true});
      const initial = await created.getFile();
      if (initial.size !== 0) throw Error("Board index changed during creation");
      let writer;
      try {
        writer = await created.createWritable();
        await writer.write(data);
        await writer.close();
      } catch (error) {
        await writer?.abort().catch(() => {});
        try {
          const current = await existing(dir, leaf);
          if (current && await current.isSameEntry(created)) {
            const file = await current.getFile();
            if (file.size === 0 && file.lastModified === initial.lastModified) await dir.removeEntry(leaf);
          }
        } catch {
          // Keep an unverifiable entry and surface the original write failure.
        }
        throw error;
      }
    });
    const boardItemDirectory = async (kind, create) => {
      try { return await directoryPath(root, boardItemPath(kind), create); }
      catch (error) {
        if (!create && error.name === "NotFoundError") return null;
        throw error;
      }
    };
    const boardItemIds = async dir => {
      const ids = [];
      if (dir) for await (const [id, handle] of dir.entries()) {
        if (handle.kind !== "file" || !boardSnapshotId(id)) continue;
        ids.push(id);
        if (ids.length > BOARD_ITEM_COUNT) throw Error("Board snapshot collection exceeds its size limit");
      }
      return ids.sort();
    };
    return {
      backend:"OPFS",
      boardItems:{
        async list(kind) { return boardItemIds(await boardItemDirectory(kind, false)); },
        async read(kind, id, capture) {
          if (!boardSnapshotId(id)) return;
          const dir = await boardItemDirectory(kind, false);
          const item = dir && await existing(dir, id);
          if (!item) return;
          const file = await item.getFile();
          if (authority === packages) capture?.({entry:item, modified:file.lastModified});
          return boardItemBlob(kind, file);
        },
        ...(authority === packages && {
          remove({kind, id, entry, modified, size, sha256}, live, signal) {
            return navigator.locks.request(lock, {signal}, async () => {
              if (!entry || !Object.hasOwn(BOARD_ITEM_TYPES, kind) || !boardSnapshotId(id) || !live()) return "denied";
              const dir = await boardItemDirectory(kind, false);
              const selected = async () => {
                const current = dir && await existing(dir, id);
                if (!live()) return {status:"denied"};
                if (!current) return {status:"missing"};
                if (!await current.isSameEntry(entry)) return {status:"changed"};
                const file = await current.getFile();
                if (file.size !== size || file.lastModified !== modified) return {status:"changed"};
                return {blob:boardItemBlob(kind, file)};
              };
              try {
                const first = await selected();
                if (first.status) return first.status;
                const hash = await digest(await first.blob.arrayBuffer());
                if (!live()) return "denied";
                if (hash !== sha256) return "changed";
                // Keep the cooperative writer lock through the final identity
                // check and remove only this leaf of the receiver's sandbox.
                const last = await selected();
                if (last.status) return last.status;
                if (!live()) return "denied";
                await dir.removeEntry(id);
                return "removed";
              } catch (error) {
                if (error?.name === "NotFoundError") return "missing";
                if (error?.name === "TypeMismatchError") return "changed";
                throw error;
              }
            });
          },
        }),
        append(kind, id, data, live, claim, source, pin) {
          const blob = boardItemBlob(kind, data);
          return navigator.locks.request(lock, async () => {
            if (!boardSnapshotId(id) || !live()) return false;
            if (source && !sameFileBytes(await (await homeBlob(source.file, IMAGE_LIMIT)).arrayBuffer(),
              source.contents)) return false;
            const dir = await boardItemDirectory(kind, true);
            if ((await boardItemIds(dir)).length >= BOARD_ITEM_COUNT || await existing(dir, id)) return false;
            let declined = false;
            try {
              const entry = await writeNew(dir, id, blob, live, () => {
                declined = claim() !== true;
                return !declined;
              });
              if (authority === packages && pin) {
                // Keep the entry that was actually committed under this lock.
                // Losing the optional shortcut cannot undo a successful write.
                try { Object.assign(pin, {entry, modified:(await entry.getFile()).lastModified}); }
                catch { /* A missing or unreadable entry offers no shortcut. */ }
              }
              return true;
            } catch (error) {
              if (declined || (!live() && error.message === "Operation scope expired")) return false;
              throw error;
            }
          });
        },
      },
      async [archiveBooks]() {
        // Copy the original file, including malformed JSON and non-UTF-8 bytes.
        const dir = await directoryPath(root, statePath("books.json").slice(0, -1), false);
        const file = await (await dir.getFileHandle("books.json")).getFile();
        // Compare raw bytes in bounded chunks, including non-UTF-8 input.
        async function matches(candidate) {
          if (candidate.size !== file.size) return false;
          const chunk = 1024 * 1024;
          for (let offset = 0; offset < file.size; offset += chunk) {
            const bytes = new Uint8Array(await file.slice(offset, offset + chunk).arrayBuffer());
            const other = new Uint8Array(await candidate.slice(offset, offset + chunk).arrayBuffer());
            if (!bytes.every((byte, i) => byte === other[i])) return false;
          }
          return true;
        }
        const first = "books.damaged.json";
        let name = first;
        for await (const [key, entry] of dir.entries()) {
          if (key === first) name = "books.damaged-" + crypto.randomUUID() + ".json";
          if (entry.kind !== "file" || !/^books\.damaged(?:-[\da-f-]+)?\.json$/.test(key)) continue;
          if (await matches(await entry.getFile())) return;
        }
        const copy = await writeNew(dir, name, file);
        if (!await matches(await copy.getFile())) throw Error("Incomplete Books archive");
      },
      ...(authority === packages && {[packages]:{
        async ids() {
          const system = await existingDirectory(root, "system");
          const dir = system && await existingDirectory(system, "packages");
          const ids = [];
          if (dir) for await (const [id, entry] of dir.entries()) {
            if (entry.kind === "directory") ids.push(id);
          }
          return ids;
        },
        async load(id, slot, limit) {
          const dir = await directoryPath(root, ["system", "packages", id], false);
          const file = await (await dir.getFileHandle(slot)).getFile();
          if (file.size > limit) throw Object.assign(Error("Oversized package"), {code:"OVERSIZED_PACKAGE"});
          return file.arrayBuffer();
        },
        async dropBusiness(id, installation, slot) {
          const path = businessPath(id, installation, slot);
          const dir = await directoryPath(root, path.slice(0, -1), false);
          await dir.removeEntry(path.at(-1));
        },
        // A committed removal may be retried after any of these writes.
        // Never traverse the Home directory or remove the publisher pin.
        async clearSlots(id, installation, removePackages) {
          const remove = async path => {
            try {
              const dir = await directoryPath(root, path.slice(0, -1), false);
              await dir.removeEntry(path.at(-1));
            } catch (error) {
              if (error.name !== "NotFoundError") throw error;
            }
          };
          for (const slot of ["a", "b"]) {
            if (removePackages) await remove(["system", "packages", id, slot]);
            if (installation) await remove(businessPath(id, installation, slot));
          }
          if (removePackages) await remove(["system", "packages", id, "previous"]);
          if (installation) await remove(["sandboxes", id, "business", installation]);
        },
        readBusiness:(id, installation, slot, limit) =>
          readPath(root, businessPath(id, installation, slot), null, limit),
        writeBusiness:(id, installation, slot, data, limit) =>
          writePath(root, businessPath(id, installation, slot), data, limit),
        read:id => readPath(root, ["system", "packages", id, "selection.json"], null, 4096),
        select:(id, record) => writePath(root, ["system", "packages", id, "selection.json"], record, 4096),
        async stage(id, slot, bytes) {
          const dir = await directoryPath(root, ["system", "packages", id], true);
          const handle = await write(dir, slot, bytes);
          return (await handle.getFile()).arrayBuffer();
        },
      }}),
      lock,
      homeBlob,
      async readHome(relative, limit) { return (await homeBlob(relative, limit)).arrayBuffer(); },
      writeHome,
      homeVersion,
      readVersionedHome,
      withHomeSelection,
      scanHome,
      async contents(key, size) {
        const [folder, filename] = key.split("/");
        const dir = await home.getDirectoryHandle(folder);
        const file = await (await dir.getFileHandle(filename)).getFile();
        return file.size === size ? file.arrayBuffer() : null;
      },
      [BOARD_EDIT_SNAPSHOT]:() => navigator.locks.request(lock, {mode:"shared"}, async () =>
        Object.fromEntries(await Promise.all(Object.entries(BOARD_EDIT_READS).map(async ([key,limit]) =>
          [key,await readPath(root,statePath(key),undefined,limit)])))),
      read:(key, fallback, limit) => readPath(root, statePath(key), fallback, limit),
      store:(key, value, limit, expected) => key === "board.json"
        ? storeBoard(value, limit, expected) : writePath(root, statePath(key), value, limit),
      async clearShellPreference() {
        const path = statePath("shell.json");
        const dir = await directoryPath(root, path.slice(0, -1), false);
        const leaf = path.at(-1);
        if (await existing(dir, leaf)) await dir.removeEntry(leaf);
      },
      storeBoard:(expected, next) => replaceState("board.json", next, BOARD_BYTES, current => {
        checkBoard(current === undefined ? [] : current, expected, next);
      }),
      compareAndStore:(key, expected, value, limit = Infinity, scopeGuard) => replaceState(key, value, limit, current => {
        if (JSON.stringify(current) !== JSON.stringify(expected)) throw Error("Saved state changed in another session");
      }, scopeGuard),
      compareAndStoreAuthorized:(key,expected,value,limit,scopeGuard,authority,source) => replaceState(key,value,limit,current=>{
        if (JSON.stringify(current)!==JSON.stringify(expected)) throw Error("Saved state changed in another session");
      },scopeGuard,authority,source),
      list:() => files(home),
      save:(folder, record, verifying) => save(home, folder, record, verifying, rememberHome),
      // startSave owns this backend's writer lock from policy read through
      // publication; the policy writer uses the same cooperative lock.
      async saveAuthorized(folder,record,verifying,authority) {
        const policy=await readPath(root,statePath(authority.key),undefined,authority.limit);
        requireScopeGuard(()=>authority.condition(policy));requireScopeGuard(authority.scopeGuard);
        return save(home,folder,record,verifying,rememberHome,authority.scopeGuard);
      },
      stats:opfsSpaceReport,
      cleanupCaches:cleanupOpfsCaches,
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
  const versionKey = relative => "system/home-versions/" + relative;
  const encodedSize = value => {
    if (value instanceof Blob) return value.size;
    return value instanceof ArrayBuffer || ArrayBuffer.isView(value)
      ? value.byteLength : new TextEncoder().encode(JSON.stringify(value ?? null)).length;
  };
  const idbSpaceReport = async (includeEntries = true) => {
    const keys = await transaction("files", "readonly", t => t.getAllKeys());
    const homeEntries = [];
    let homeBytes = 0;
    // Directory views may inspect keys and existing version records only.
    // Cloning a file to measure it would read the contents before selection.
    const missing = new Set(includeEntries ? [] : keys.map(versionKey));
    if (includeEntries) {
      for (const k of keys.sort()) {
        const buf = await read("files", k);
        const size = buf ? buf.byteLength : 0;
        homeBytes += size;
        homeEntries.push({relative_path:String(k), bytes:size, sha256:await digest(buf)});
      }
    }
    const sum = (a, b) => Number.isSafeInteger(a + b) ? a + b : undefined;
    const sKeys = await transaction("state", "readonly", t => t.getAllKeys());
    let systemBytes = 0;
    let systemCache = 0;
    const sandboxes = new Map(APPS.map(app => [app, {business:0, storage:0, cache:0, files:0}]));
    for (const k of sKeys) {
      let size;
      if (includeEntries) size = encodedSize(await read("state", k));
      else if (missing.has(k)) {
        const record = await read("state", k);
        if (validHomeVersion(record)) {
          homeBytes = sum(homeBytes, record.bytes);
          missing.delete(k);
          size = encodedSize(record);
        }
      }
      const parts = String(k).split("/");
      if (parts[0] === "system") {
        systemBytes = sum(systemBytes, size);
        if (parts[1] === "cache") systemCache = sum(systemCache, size);
      } else if (parts[0] === "sandboxes" && parts.length >= 4) {
        const app = parts[1];
        const area = parts[2];
        const entry = sandboxes.get(app);
        if (!entry) continue;
        if (area === "business" || area === "storage" || area === "cache") entry[area] = sum(entry[area], size);
        entry.files += 1;
      }
    }
    return {
      spaces: [`system:IndexedDB:${name}/system`, `app_sandbox:IndexedDB:${name}/sandboxes`, `cavetto_home:IndexedDB:${name}/home`],
      system: {
        root: `IndexedDB:${name}/system`,
        metadata_bytes: systemBytes === undefined ? undefined : systemBytes - systemCache,
        cache_bytes: systemCache,
        total_bytes: systemBytes,
      },
      app_sandboxes: [...sandboxes.entries()].map(([app, entry]) => ({
        app,
        install_state: "installed",
        sandbox_dir: `IndexedDB:${name}/sandboxes/${app}`,
        business_bytes: entry.business,
        storage_bytes: entry.storage,
        cache_bytes: entry.cache,
        total_bytes: sum(sum(entry.business, entry.storage), entry.cache),
        file_count: entry.files,
      })),
      cavetto_home: {
        root: `IndexedDB:${name}/home`,
        total_bytes: missing.size ? undefined : homeBytes,
        file_count: keys.length,
        ...(includeEntries ? {entries:homeEntries} : {}),
      },
      host_directory_sync_supported: false,
      host_directory_sync_note: "UNSUPPORTED_CAPABILITY: host-directory sync is deferred across all 6 platforms (Web IndexedDB included)",
    };
  };
  const replaceState = (key, value, limit, validateCurrent, scopeGuard, authority, source) => {
    if (Number.isFinite(limit) && encodedSize(value) > limit) throw Error("Saved state exceeds the size limit");
    source?.signal.throwIfAborted();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(source ? ["state", "files"] : "state", "readwrite");
      const state = tx.objectStore("state");
      const path = idbStateKey(key);
      const request = state.get(path);
      const checks = Array.isArray(authority) ? authority : authority ? [authority] : [];
      let failure, dataReady=false, missing=checks.length;
      const policies=[];
      function checked(operation) {
        try { requireScopeGuard(scopeGuard); operation(); }
        catch (error) { failure = error; tx.abort(); }
      }
      const store = () => state.put(value, path);
      const publish=()=>{
        if (!dataReady || missing) return;
        checked(() => {
          validateCurrent(request.result);
          checks.forEach((check,index)=>requireScopeGuard(()=>check.condition(policies[index])));
          if (!source) { store(); return; }
          const {file, pin, contents} = source;
          const meta = state.get(versionKey(file));
          meta.onsuccess = () => checked(() => {
            checkHomeVersion(meta.result, pin, contents.length);
            const raw = tx.objectStore("files").get(file);
            raw.onsuccess = () => checked(() => {
              if (!sameFileBytes(raw.result, contents)) throw Error("Home file changed");
              store();
            });
          });
        });
      };
      request.onsuccess=()=>{dataReady=true;publish();};
      checks.forEach((check,index)=>{
        const policyRequest=state.get(idbStateKey(check.key));
        policyRequest.onsuccess=()=>{
          policies[index]=policyRequest.result;
          if (encodedSize(policies[index]) > check.limit) {failure=Error("Access check exceeds its limit");tx.abort();return;}
          missing--;publish();
        };
      });
      const cancel = () => {
        try { tx.abort(); } catch { /* The transaction has already finished. */ }
      };
      source?.signal.addEventListener("abort", cancel, {once:true});
      const cleanup = () => source?.signal.removeEventListener("abort", cancel);
      tx.oncomplete = () => { cleanup(); resolve(); };
      tx.onabort = () => { cleanup(); reject(failure || tx.error || Error("Library update aborted")); };
    });
  };
  async function saveIdb(record,verifying,authority) {
    const {bytes,sha256,file}=record;
    try {
      await new Promise((resolve, reject) => {
        const tx = db.transaction(["files", "state"], "readwrite");
        const state = tx.objectStore("state");
        let failure;
        function publish() {
          tx.objectStore("files").add(bytes.buffer, file);
          state.put({version:crypto.randomUUID(), sha256, bytes:bytes.byteLength}, versionKey(file));
        }
        tx.oncomplete = resolve;
        tx.onabort = () => reject(failure || tx.error || Error("File publication aborted"));
        if (!authority) publish();
        else {
          const policy = state.get(idbStateKey(authority.key));
          policy.onsuccess = () => {
            try {
              if (encodedSize(policy.result) > authority.limit) throw Error("Access policy exceeds its limit");
              requireScopeGuard(() => authority.condition(policy.result));
              requireScopeGuard(authority.scopeGuard);
              publish();
            } catch (error) { failure = error; tx.abort(); }
          };
        }
      });
    } catch(error) {return {status:error.name==="ConstraintError" ? "conflict" : "failed",file};}
    try {
      verifying();const actual=await read("files",file);
      if(await digest(actual)===sha256)return {status:"saved",file,sha256,bytes:actual.byteLength};
    } catch { /* Published bytes need independent verification before success. */ }
    return {status:"unknown"};
  }
  const cleanupIdbCaches = async (scope, app) => {
    const plan = cleanupPlan(scope, app);
    const prefixes = plan.paths.map(parts => parts.join("/") + "/");
    // Count and delete in one transaction. A failed delete rolls back all
    // matching records and cannot leave a successful cleanup receipt.
    return new Promise((resolve, reject) => {
      let bytes = 0;
      let files = 0;
      const tx = db.transaction("state", "readwrite");
      const request = tx.objectStore("state").openCursor();
      request.onsuccess = () => {
        const cursor = request.result;
        if (!cursor) return;
        if (typeof cursor.key === "string" && prefixes.some(prefix => cursor.key.startsWith(prefix))) {
          bytes += encodedSize(cursor.value);
          files += 1;
          cursor.delete();
        }
        cursor.continue();
      };
      tx.oncomplete = () => resolve(cleanupReceipt(plan, "IndexedDB:" + name, bytes, files));
      tx.onabort = () => reject(tx.error || Error("Library cleanup aborted"));
    });
  };
  // Run each continuation in a live IDB request callback. Querying a key
  // retains the transaction without repeatedly cloning a potentially large
  // value while the browser reads a Blob or the user considers a selection.
  function retainKey(table, key, again) {
    const request = table.getKey(key);
    request.onsuccess = () => {
      if (again(request.result === key)) retainKey(table, key, again);
    };
  }
  const boardItemPrefix = kind => boardItemPath(kind).join("/") + "/";
  const boardItemRange = prefix => IDBKeyRange.bound(prefix, prefix.slice(0, -1) + "0", false, true);
  return {
    backend:"IndexedDB",
    boardItems:{
      async list(kind) {
        const prefix = boardItemPrefix(kind);
        const keys = await transaction("state", "readonly",
          table => table.getAllKeys(boardItemRange(prefix), BOARD_ITEM_COUNT + 1));
        if (keys.length > BOARD_ITEM_COUNT) throw Error("Board snapshot collection exceeds its size limit");
        return keys.map(key => key.slice(prefix.length)).filter(boardSnapshotId);
      },
      async read(kind, id, capture) {
        if (!boardSnapshotId(id)) return;
        const data = await read("state", boardItemPrefix(kind) + id);
        if (authority === packages && data?.name) capture?.({publication:data.name});
        if (data !== undefined) return boardItemBlob(kind, data);
      },
      ...(authority === packages && {
        remove({kind, id, size, sha256, publication}, live, signal) {
          if (!Object.hasOwn(BOARD_ITEM_TYPES, kind) || !boardSnapshotId(id) || !live()) return Promise.resolve("denied");
          const key = boardItemPrefix(kind) + id;
          return new Promise((resolve, reject) => {
            const tx = db.transaction("state", "readwrite");
            const table = tx.objectStore("state");
            const current = table.get(key);
            let outcome = "denied", failure;
            const abort = () => {
              try { tx.abort(); } catch { /* Already committed or aborted. */ }
            };
            signal.addEventListener("abort", abort, {once:true});
            tx.oncomplete = () => {
              signal.removeEventListener("abort", abort);
              resolve(outcome);
            };
            tx.onabort = () => {
              signal.removeEventListener("abort", abort);
              reject(failure || tx.error || Error("Board snapshot removal aborted"));
            };
            current.onsuccess = () => {
              const blob = current.result;
              if (!live()) return;
              if (blob === undefined) { outcome = "missing"; return; }
              if (!(blob instanceof Blob) || blob.size !== size || (publication ?? "") !== (blob.name ?? "")) {
                outcome = "changed";
                return;
              }
              let hash;
              blob.arrayBuffer().then(digest).then(value => { hash = value; }, error => {
                failure = error;
                abort();
              });
              retainKey(table, key, present => {
                if (!live()) return false;
                if (!present) { outcome = "missing"; return false; }
                if (hash === undefined) return true;
                if (hash !== sha256) { outcome = "changed"; return false; }
                table.delete(key);
                outcome = "removed";
                return false;
              });
            };
          });
        },
      }),
      append(kind, id, data, live, claim, source, pin) {
        if (!boardSnapshotId(id) || !live()) return Promise.resolve(false);
        let blob = boardItemBlob(kind, data);
        // IndexedDB stores a File as a Blob with a private publication nonce.
        // Old unnamed Blobs remain readable. No source filename is retained.
        if (authority === packages && typeof File === "function") {
          const publication = crypto.randomUUID();
          blob = new File([blob], publication, {type:blob.type});
          if (pin) pin.publication = publication;
        }
        const prefix = boardItemPrefix(kind), key = prefix + id;
        return new Promise((resolve, reject) => {
          const tx = db.transaction(source ? ["state", "files"] : "state", "readwrite");
          const table = tx.objectStore("state");
          const keys = table.getAllKeys(boardItemRange(prefix), BOARD_ITEM_COUNT);
          let stored = false, failure;
          const abort = error => { failure = error; tx.abort(); };
          const commit = () => {
            if (!live() || claim() !== true) return;
            table.add(blob, key);
            stored = true;
          };
          keys.onsuccess = () => {
            try {
              if (keys.result.length >= BOARD_ITEM_COUNT || keys.result.includes(key) || !live()) return;
              if (!source) { commit(); return; }
              const original = tx.objectStore("files").get(source.file);
              original.onsuccess = () => {
                try { if (sameFileBytes(original.result, source.contents)) commit(); }
                catch (error) { abort(error); }
              };
            } catch (error) { abort(error); }
          };
          tx.oncomplete = () => resolve(stored);
          tx.onabort = () => reject(failure || tx.error || Error("Board snapshot transaction aborted"));
        });
      },
    },
    ...(authority === packages && {[packages]:{
      async ids() {
        const keys = await transaction("state", "readonly",
          t => t.getAllKeys(IDBKeyRange.bound("system/packages/", "system/packages0", false, true)));
        return keys.filter(k => k.endsWith("/selection.json")).map(k => k.split("/")[2]);
      },
      async load(id, slot, limit) {
        const bytes = await read("state", "system/packages/" + id + "/" + slot);
        if (bytes !== undefined && encodedSize(bytes) > limit) {
          throw Object.assign(Error("Oversized package"), {code:"OVERSIZED_PACKAGE"});
        }
        return bytes;
      },
      dropBusiness:(id, installation, slot) => transaction("state", "readwrite",
        t => t.delete(businessPath(id, installation, slot).join("/"))),
      clearSlots:(id, installation, removePackages) => transaction("state", "readwrite", table => {
        let last;
        for (const slot of ["a", "b"]) {
          if (removePackages) last = table.delete("system/packages/" + id + "/" + slot);
          if (installation) last = table.delete(businessPath(id, installation, slot).join("/"));
        }
        if (removePackages) last = table.delete("system/packages/" + id + "/previous");
        return last;
      }),
      readBusiness:(id, installation, slot) =>
        read("state", businessPath(id, installation, slot).join("/")),
      writeBusiness:(id, installation, slot, data, limit) => {
        if (encodedSize(data) > limit) throw Error("Private app data exceeds storage limit");
        return transaction("state", "readwrite",
          t => t.put(data, businessPath(id, installation, slot).join("/")));
      },
      read:id => read("state", "system/packages/" + id + "/selection.json"),
      select:(id, record) => transaction("state", "readwrite",
        t => t.put(record, "system/packages/" + id + "/selection.json")),
      async stage(id, slot, bytes) {
        const path = "system/packages/" + id + "/" + slot;
        await transaction("state", "readwrite", t => t.put(bytes, path));
        return read("state", path);
      },
    }}),
    lock,
    async [archiveBooks]() {
      const value = await read("state", idbStateKey("books.json"));
      if (value === undefined) throw Error("Missing Books index");
      const first = idbStateKey("books.damaged.json");
      // Only reuse a complete match. JSON serialization alone would, for
      // example, discard undefined fields or collapse a Map to {}.
      function sameIndex(a, b, seen = new WeakSet()) {
        if (Object.is(a, b)) return true;
        if (!a || !b || typeof a !== "object" || typeof b !== "object") return false;
        if (seen.has(a) || seen.has(b)) return false;
        seen.add(a);
        seen.add(b);
        if (Array.isArray(a)) {
          if (!Array.isArray(b) || a.length !== b.length) return false;
        } else if (Object.getPrototypeOf(a) !== Object.prototype || Object.getPrototypeOf(b) !== Object.prototype) {
          return false;
        }
        const keys = Object.keys(a);
        const other = Object.keys(b);
        return keys.length === other.length && keys.every((k, i) => k === other[i] && sameIndex(a[k], b[k], seen));
      }
      const prefix = first.slice(0, -".json".length);
      let key = first;
      const match = await transaction("state", "readonly", table => {
        const cursor = table.openCursor(IDBKeyRange.bound(prefix + "-", first));
        cursor.onsuccess = () => {
          const row = cursor.result;
          if (!row) return;
          if (row.key === first) key = prefix + "-" + crypto.randomUUID() + ".json";
          else if (!/^-[\da-f-]+\.json$/.test(row.key.slice(prefix.length))) return row.continue();
          if (!sameIndex(value, row.value)) row.continue();
        };
        return cursor;
      });
      if (!match) await transaction("state", "readwrite", table => table.add(value, key));
    },
    async withHomeSelection(relative, limit, signal, use, capture, inspectLegacy) {
      const key = relativeParts(relative).join("/");
      const saved = await this.homeVersion(key);
      if (saved) {
        if (saved.bytes > limit) throw new HomeFileTooLarge();
        return use(saved.version, async guard => {
          const bytes = await this.readVersionedHome(key, saved, limit, guard);
          if (await digest(bytes) !== saved.sha256) throw Error("Home file changed");
          requireScopeGuard(guard);
          capture?.(saved);
          return bytes;
        });
      }
      // An older entry has no independent version. Keep its key reserved
      // in one transaction while the existing confirmation is open. A key
      // query neither clones the file value nor lets a writer replace it.
      const active = AbortSignal.any([signal, AbortSignal.timeout(60000)]);
      const tx = db.transaction(["files", "state"], "readwrite");
      const files = tx.objectStore("files");
      const state = tx.objectStore("state");
      const metadata = state.get(versionKey(key));
      const version = crypto.randomUUID();
      let failure;
      let step;
      let completed = false;
      let finishing = false;
      const abort = () => {
        try { tx.abort(); } catch { /* The transaction has settled. */ }
      };
      active.addEventListener("abort", abort, {once:true});
      const done = new Promise((resolve, reject) => {
        tx.oncomplete = () => { completed = true; resolve(); };
        tx.onabort = () => reject(failure || tx.error || Error("Home selection expired"));
      });
      function fail(error) {
        failure = error;
        abort();
      }
      function nextRequest(operation = () => {}) {
        return new Promise((resolve, reject) => {
          step = () => {
            try { resolve(operation()); }
            catch (error) { fail(error); }
          };
          void done.catch(reject);
        });
      }
      metadata.onsuccess = () => {
        if (metadata.result !== undefined || active.aborted) fail(Error("Home file changed"));
        else retainKey(files, key, present => {
          if (!present || active.aborted) {
            fail(Error("Home file changed"));
            return false;
          }
          const next = step;
          step = undefined;
          if (next) next();
          return !failure && !finishing;
        });
      };
      try {
        await nextRequest();
        return await use(version, async guard => {
          const check = () => requireScopeGuard(() => !active.aborted && guard());
          const bytes = await nextRequest(() => {
            check();
            return new Promise((resolve, reject) => {
              const request = files.get(key);
              request.onsuccess = () => {
                const data = request.result;
                if (!homeReadBuffer(key, data) || !data.byteLength || data.byteLength > limit) {
                  const error = data?.byteLength > limit ? new HomeFileTooLarge() : Error("Invalid file contents");
                  reject(error);
                  fail(error);
                } else resolve(new Uint8Array(data));
              };
              void done.catch(reject);
            });
          });
          inspectLegacy?.(bytes);
          const sha256 = await digest(bytes);
          await nextRequest(() => {
            check();
            state.add({version, sha256, bytes:bytes.byteLength}, versionKey(key));
            // Let the transaction commit after the last metadata request.
            finishing = true;
          });
          await done;
          requireScopeGuard(guard);
          capture?.({version, sha256, bytes:bytes.byteLength});
          return bytes;
        }, {sizeAfterRead:true});
      } finally {
        if (!completed) abort();
        active.removeEventListener("abort", abort);
      }
    },
    async homeBlob(relative, limit) {
      return new Blob([await this.readHome(relative, limit)]);
    },
    async readHome(relative, limit = Infinity) {
      const key = relativeParts(relative).join("/");
      const data = await read("files", key);
      if (!data) throw Error("Library file not found");
      if (!(data instanceof ArrayBuffer) && !ArrayBuffer.isView(data)) throw Error("Invalid library file");
      if (data.byteLength > limit) throw new HomeFileTooLarge();
      return data;
    },
    async homeVersion(relative) {
      const key = relativeParts(relative).join("/");
      const record = await read("state", versionKey(key));
      if (validHomeVersion(record)) return record;
    },
    readVersionedHome(relative, selected, limit, guard) {
      const key = relativeParts(relative).join("/");
      return new Promise((resolve, reject) => {
        const tx = db.transaction(["files", "state"], "readonly");
        const metadata = tx.objectStore("state").get(versionKey(key));
        let result, failure;
        function fail(error) {
          failure = error;
          tx.abort();
        }
        metadata.onsuccess = () => {
          try {
            requireScopeGuard(guard);
            checkHomeVersion(metadata.result, selected, limit);
            const file = tx.objectStore("files").get(key);
            file.onsuccess = () => {
              try {
                requireScopeGuard(guard);
                if (file.result?.byteLength > limit) throw new HomeFileTooLarge();
                if (!homeReadBuffer(key, file.result) || file.result.byteLength !== selected.bytes) {
                  throw Error("Home file changed");
                }
                result = new Uint8Array(file.result);
              } catch (error) { fail(error); }
            };
          } catch (error) { fail(error); }
        };
        tx.oncomplete = () => resolve(result);
        tx.onabort = () => reject(failure || tx.error || Error("Home read aborted"));
      });
    },
    async writeHome(relative, bytes, sha256) {
      const key = relativeParts(relative).join("/");
      try {
        if (sha256 === undefined) await transaction("files", "readwrite", t => t.add(bytes, key));
        else await new Promise((resolve, reject) => {
          const tx = db.transaction(["files", "state"], "readwrite");
          tx.oncomplete = resolve;
          tx.onabort = () => reject(tx.error || Error("Home copy aborted"));
          tx.objectStore("files").add(bytes, key);
          tx.objectStore("state").put({version:crypto.randomUUID(), sha256, bytes:bytes.byteLength}, versionKey(key));
        });
      } catch (error) {
        if (error?.name === "ConstraintError") throw Error("conflict: file already exists in Cavetto Home");
        throw error;
      }
    },
    async scanHome(extensions, limit, {namesOnly = false} = {}) {
      const keys = await transaction("files", "readonly", t => t.getAllKeys());
      const count = scanLimit(extensions);
      const result = [];
      for (const key of keys.sort()) {
        const rel = String(key);
        const parts = rel.split("/");
        if (parts.length > 4 || parts.some(part => part.startsWith("."))) continue;
        const ext = rel.split(".").pop().toLowerCase();
        if (!extensions.includes(ext)) continue;
        if (namesOnly || (await read("files", key))?.byteLength <= limit) result.push(rel);
        if (result.length >= count) break;
      }
      return result;
    },
    [BOARD_EDIT_SNAPSHOT]:() => new Promise((resolve,reject) => {
      const tx=db.transaction("state","readonly"), table=tx.objectStore("state");
      const snapshot={};
      let failure;
      for (const [key,limit] of Object.entries(BOARD_EDIT_READS)) {
        const get=table.get(idbStateKey(key));
        get.onsuccess=()=>{
          if (encodedSize(get.result) > limit) {failure=Error("Board editing state exceeds its limit");tx.abort();return;}
          snapshot[key]=get.result;
        };
      }
      tx.oncomplete=()=>resolve(snapshot);
      tx.onabort=()=>reject(failure || tx.error || Error("Board editing read aborted"));
    }),
    contents:key => read("files", key),
    close:() => db.close(),
    async read(key, fallback, limit = Infinity) {
      const value = await read("state", idbStateKey(key));
      if (value === undefined) return fallback;
      if (Number.isFinite(limit) && encodedSize(value) > limit) throw Error("Saved state exceeds the size limit");
      return value;
    },
    async store(key, value, limit = Infinity, expected) {
      if (Number.isFinite(limit) && encodedSize(value) > limit) throw Error("Saved state exceeds the size limit");
      if (key === "board.json" && expected !== undefined) {
        // Keep the comparison and replacement inside a single write transaction.
        return transaction("state", "readwrite", table => {
          const path = idbStateKey(key);
          const request = table.get(path);
          request.onsuccess = () => {
            const saved = request.result === undefined ? [] : request.result;
            if (matchesBoard(saved, expected)) table.put(value, path);
          };
          return request;
        }).then(saved => {
          if (!matchesBoard(saved === undefined ? [] : saved, expected)) throw new BoardChanged();
        });
      }
      return transaction("state", "readwrite", t => t.put(value, idbStateKey(key)));
    },
    clearShellPreference:() => transaction("state", "readwrite", t => t.delete(idbStateKey("shell.json"))),
    storeBoard:(expected, next) => replaceState("board.json", next, BOARD_BYTES, current => {
      checkBoard(current === undefined ? [] : current, expected, next);
    }),
    compareAndStore:(key, expected, value, limit = Infinity, scopeGuard) => replaceState(key, value, limit, current => {
      if (JSON.stringify(current) !== JSON.stringify(expected)) throw Error("Saved state changed in another session");
    }, scopeGuard),
    compareAndStoreAuthorized:(key,expected,value,limit,scopeGuard,authority,source) => replaceState(key,value,limit,current=>{
      if (JSON.stringify(current)!==JSON.stringify(expected)) throw Error("Saved state changed in another session");
    },scopeGuard,authority,source),
    list:() => transaction("files", "readonly", t => t.getAllKeys()),
    stats:idbSpaceReport,
    cleanupCaches:cleanupIdbCaches,
    save:(folder,record,verifying)=>saveIdb(record,verifying),
    saveAuthorized:(folder,record,verifying,authority)=>saveIdb(record,verifying,authority),
  };
}

// Read one provider at a time. A damaged or oversized index cannot make the
// other seven applications unavailable, and must never be replaced by an
// empty writable collection on the next import.
const MEDIA_LIMITS = {
  "images.json": 2 * 1024 * 1024,
  "books.json": BOOK_INDEX_LIMIT,
  "videos.json": 64 * 1024 * 1024,
};
const mediaString = value => typeof value === "string" && value.length <= 4096;
const mediaMap = value => value && typeof value === "object" && !Array.isArray(value);
const imageCollectionName = name => typeof name === "string" && name.length > 0 &&
  name.length <= 32 && name.trim() === name && !/[\p{Cc}\p{Cs}]/u.test(name) &&
  new TextEncoder().encode(name).length <= 32;
function validMediaIndex(key, value) {
  if (!mediaMap(value) || !mediaString(value.status)) return false;
  // Images and Books check their export independently of the browsable index.
  if (key === "videos.json" && value.receipt != null && (!mediaMap(value.receipt) ||
      !["saved", "failed", "conflict"].includes(value.receipt.status))) return false;
  const images = key === "images.json";
  const books = key === "books.json";
  const list = images ? value.items : books ? value.shelf : value.playlist;
  const active = images ? value.selected : value.current;
  if (!Array.isArray(list) || list.length > (images ? IMAGE_COUNT : 64)) return false;
  const records = new Map();
  for (const item of list) {
    if (!mediaMap(item) || !mediaString(item.id) || !/^[0-9a-f]{16}$/.test(item.id) ||
        records.has(item.id) || !mediaString(item.name)) return false;
    records.set(item.id, item);
    if (!books) {
      if (!mediaString(item.path)) return false;
      relativeParts(item.path);
    }
    if (images) {
      const edit = item.edits;
      if (!mediaMap(edit) || !mediaString(item.meta) || ![0, 1, 2, 3].includes(edit.rotation) ||
          !Number.isInteger(edit.brightness) || Math.abs(edit.brightness) > 90 ||
          ![edit.mirror,edit.monochrome,edit.square,item.favorite,item.hidden].every(x => typeof x === "boolean") ||
          !Array.isArray(item.tags) || item.tags.length > 16 ||
          !item.tags.every(tag => mediaString(tag) && tag.length <= 32)) return false;
      if (item.collections !== undefined &&
          (!Array.isArray(item.collections) || item.collections.length > 16 ||
           !item.collections.every(imageCollectionName) || new Set(item.collections).size !== item.collections.length)) return false;
    } else if (!mediaString(item.title)) return false;
    else if (books) {
      const epub = /\.epub$/i.test(item.name);
      if (item.author !== undefined && !mediaString(item.author)) return false;
      if ((item.context !== undefined && (typeof item.context !== "string" || (item.context !== "" && !/^[0-9a-f]{64}$/.test(item.context)))) ||
          !mediaString(item.revision) || !/^[0-9a-f]{64}$/.test(item.revision) ||
          !item.revision.startsWith(item.id) || !Array.isArray(item.passages) ||
          item.passages.length < 1 || item.passages.length > 120000 ||
          !item.passages.every(line => mediaString(line) && (epub || line.length <= 900))) return false;
      // The original text importer wrote books without chapter metadata.
      if (item.chapters !== undefined && (!Array.isArray(item.chapters) || item.chapters.length > 4096 ||
          !item.chapters.every(pair => Array.isArray(pair) && pair.length === 2 &&
            Number.isSafeInteger(pair[0]) && pair[0] >= 0 && pair[0] < item.passages.length &&
            mediaString(pair[1])))) return false;
    }
  }
  if (active != null && !records.has(active)) return false;
  if (images) return true;
  const validPage = (id, page) => records.has(id) && Number.isSafeInteger(page) &&
    page >= 0 && page < records.get(id).passages.length;
  if (!mediaMap(value.positions) || !Object.entries(value.positions).every(([id, position]) =>
    books ? validPage(id, position) : records.has(id) && Number.isFinite(position) && position >= 0 && position <= 86400)) {
    return false;
  }
  if (books) {
    if (value.annotations !== undefined && (!mediaMap(value.annotations) ||
        !Object.entries(value.annotations).every(([id, slots]) => value.shelf.some(record => record.id === id || record.context === id) && mediaMap(slots) &&
          Object.entries(slots).every(([position, data]) => /^(0|[1-9][0-9]*)$/.test(position) &&
            value.shelf.some(record => (record.id === id || record.context === id) && Number(position) < record.passages.length) && mediaMap(data) && new TextEncoder().encode(JSON.stringify(data)).length <= 8192)))) return false;
    return mediaMap(value.bookmarks) && Object.entries(value.bookmarks).every(([id, marks]) =>
      records.has(id) && Array.isArray(marks) && marks.every(page => validPage(id, page))) &&
      Array.isArray(value.excerpts) && value.excerpts.length <= BOOK_EXCERPT_LIMIT &&
      value.excerpts.every(item => mediaMap(item) && mediaString(item.title) && mediaString(item.chapter) &&
        mediaString(item.text) && Number.isSafeInteger(item.passage) && item.passage > 0 &&
        mediaString(item.revision) && /^[0-9a-f]{64}$/.test(item.revision));
  }
  return mediaMap(value.subtitles) && Object.entries(value.subtitles).every(([id, text]) =>
    records.has(id) && typeof text === "string" && text.length <= 512 * 1024);
}

// Binding includes both byte integrity and the text actually projected by
// this parser. Same bytes in TXT and Markdown are not interchangeable sources.
export async function bookRenderedContext(record) {
  const extension = record.name.split(".").pop().toLowerCase();
  const format = ["md", "markdown"].includes(extension) ? "markdown" : ["htm", "html"].includes(extension) ? "html" : extension;
  return digest(new TextEncoder().encode(JSON.stringify(["cavetto-book-rendered-v1", record.revision, format,
    record.title, record.author || "", record.chapters || [], record.passages])));
}

// A bounded view of the existing parsed publication, never a second parser.
export function bookReadChunk(record, id, revision, offset, within = 0) {
  if (!record || record.id !== id || record.context !== revision ||
      !Number.isSafeInteger(offset) || offset < 0 || offset >= record.passages.length ||
      !Number.isSafeInteger(within) || within < 0) throw Error("stale book read");
  const passages = [];
  let bytes = 0, position = offset, cursor = within, encoded;
  const encoder = new TextEncoder();
  // Fragments are already parsed text. U+FEFF at a cut belongs to the
  // passage and must count toward both ends of the UTF-8 read cursor.
  const decoder = new TextDecoder("utf-8", {fatal:true, ignoreBOM:true});
  while (position < record.passages.length && passages.length < 16 && bytes < 16 * 1024) {
    encoded ??= encoder.encode(record.passages[position]);
    if (cursor >= encoded.length || (cursor > 0 && (encoded[cursor] & 0xc0) === 0x80)) throw Error("invalid book read cursor");
    let end = Math.min(cursor + Math.min(4096, 16 * 1024 - bytes), encoded.length);
    while (end < encoded.length && end > cursor && (encoded[end] & 0xc0) === 0x80) end--;
    if (end === cursor) break;
    const finished = end === encoded.length;
    passages.push({position, offset:cursor, text:decoder.decode(encoded.subarray(cursor, end)), end:finished});
    bytes += end - cursor;
    cursor = end;
    if (finished) { position++; cursor = 0; encoded = undefined; }
  }
  return {offset, within, total:record.passages.length, next:position, nextWithin:cursor, passages};
}

export function builtinAccessStore(library) {
  return {
        read:()=>library.read(BUILTIN_ACCESS_KEY,undefined,BUILTIN_ACCESS_LIMIT),
        readDenials:()=>library.read(BUILTIN_DENIAL_KEY,undefined,BUILTIN_ACCESS_LIMIT),
        async writeDenial(capability,denied,guard) {
          const previous=await library.read(BUILTIN_DENIAL_KEY,undefined,BUILTIN_ACCESS_LIMIT);
          const entries=new Set(readBuiltinDenials(previous));
          if (denied) entries.add(capability); else entries.delete(capability);
          await library.compareAndStore(BUILTIN_DENIAL_KEY,previous,{version:1,denied:[...entries]},BUILTIN_ACCESS_LIMIT,guard);
        },
        transact:(expected,next,guard)=>library.compareAndStore(BUILTIN_ACCESS_KEY,expected,next,BUILTIN_ACCESS_LIMIT,guard),
      };
}

export async function foundation(boot, open, wake, validate, resources, localFiles, media) {
  const [name, profile] = JSON.parse(boot.manifest).artifact_id.split(":");
  if (name !== "shell" || !["dev", "debug", "release"].includes(profile)) {
    throw Error("Unexpected shell artifact");
  }
  const suffix = profile === "release" ? ".js" : "." + profile + ".js";
  const library = await openLibrary(boot.installation, packages);
  let entries = new Map(boot.feed.map(item => [item.reader.id, item]));
  let feedTask = null, feedStatus = "", feedSource = boot.feedSource;
  // A session-local marker. Reordering or cancelling a selection must not
  // reset the current article, even when two feeds share article ids.
  let feedRevision = 0;
  let opmlTask = null, opmlPreview = null, opmlStatus = "", opmlUnavailable = false, opmlBusy = false;
  let opmlSaved, opmlCatalog = {version:1,entries:[]};
  const OPML_KEY = "reader-subscriptions.json";
  const OPML_LIMIT = 256 * 1024;
  let readerSite, readerSiteRetired = false;
  const canOpenFeed = feedSource === "welcome" && !boot.installation && localFiles &&
    resources.canSelectFeed;
  if (canOpenFeed) {
    try {
      const saved = await library.read(READER_SOURCE, undefined, READER_LIMIT);
      if (saved !== undefined) {
        if (saved?.version !== 1) throw Error("Unexpected saved feed format");
        entries = await checkedArticles(saved.records);
        feedSource = "local";
      }
    } catch {
      feedStatus = "Could not read the saved feed. Open a valid file to replace it.";
    }
  }
  const vms = [];
  const changes = APPS.map(() => []);
  let task = null, snapshot = null, sequence = 0;
  let importTask = null, importStatus = "", importChanged = false, recentImport = null;
  const workspaceLifetime = new AbortController();
  let filesRead, filesFrame, filesPreview, filesPreviewStatus, filesOperation, filesPreviewPin;
  let filesBoard, filesShare, filesShareReceipt, filesPolicy, filesPolicyStatus, boardSnapshotRows;
  let filesRequest = 0;
  let filesDownloadActor, filesDownload, filesDownloadOperation, filesDownloadStatus;
  let boardRecipient, openBoardSnapshot, boardItemError, boardItemRemovalStatus, imageSharing;
  const imagePublications = new WeakMap();
  let boardSharingChanged = false;

  function wakeBoardSharing() {
    if (closed) return;
    boardSharingChanged = true;
    wake();
  }

  function liveBoardRecipient() {
    return !closed && boardRecipient && boardRecipient.image.instance === vms[2] &&
      !vms[2].signal.aborted ? boardRecipient : undefined;
  }

  function imagesVisible() {
    return !closed && section === "home" && (active === 5 || companionFor(active) === 5) && !stopped(5);
  }

  function attachImageSharing(intake) {
    const actor = vms[5];
    let operation, shortcut;
    const selectedImage = () => imagesVisible() && !unavailable.has(indexes.images) &&
      images.items.find(item => item.id === images.selected);
    function readSelection() {
      const target = liveBoardRecipient(), item = selectedImage();
      if (!target || !item || actor !== vms[5]) return;
      return {id:item.id, version:JSON.stringify([item.id, item.path, item.edits]), recipient:target.image,
        authorizationGeneration:target.image.generation};
    }
    const bridge = intake.bindImage({
      lifetime:actor.signal,
      gesture:() => operation?.gesture() === true,
      current() {
        const selected = readSelection();
        if (selected && operation?.id === selected.id) return {...selected,
          selectionId:operation.offer.selectionId, selectionGeneration:operation.offer.selectionGeneration};
      },
      async capture(offer, signal) {
        const item = selectedImage();
        if (!item || readSelection()?.version !== offer.version) return;
        signal.throwIfAborted();
        const bytes = await readImage(item);
        const image = await renderImage(bytes, item.edits, "export");
        signal.throwIfAborted();
        return {version:offer.version, image, source:{file:item.path, contents:new Uint8Array(bytes)}};
      },
    });
    const adapter = resources.createImageShareAdapter({
      lifetime:actor.signal,
      readSelection,
      async selectImage(id) {
        if (id === null) {
          if (images.selected !== null) {
            images = await persistMedia(indexes.images, images, {...images, selected:null, receipt:null});
            if (images.selected === null) cachedPreview = undefined;
          }
          return;
        }
        images = await updateMedia(indexes.images, images, applyImages, {action:"images_select", id});
      },
      async confirm(offer, signal, {id, gesture}) {
        const pending = {offer, id, gesture};
        shortcut = undefined;
        operation = pending;
        const finish = () => { if (operation === pending) operation = undefined; };
        signal.addEventListener("abort", finish, {once:true});
        const approved = await bridge.confirm(offer, signal);
        if (!approved) finish();
        return approved;
      },
      async deliver(offer, item, claim, signal) {
        const current = operation, recipient = liveBoardRecipient();
        const pin = {kind:item.kind, id:item.snapshotId, size:item.image.size};
        imagePublications.set(item.image, pin);
        try {
          const stored = await bridge.deliver(offer, item, claim, signal);
          if (stored && (pin.entry || pin.publication)) {
            try {
              pin.sha256 = await digest(await item.image.arrayBuffer());
              if (!signal.aborted && current?.offer === offer && operation === current &&
                  recipient && liveBoardRecipient() === recipient && readSelection()?.version === offer.version) {
                shortcut = {id:crypto.randomUUID(), pin, recipient, selectionId:offer.selectionId};
              }
            } catch { /* A receipt is still valid without a shortcut. */ }
          }
          return stored;
        } finally {
          imagePublications.delete(item.image);
        }
      },
      wake:wakeBoardSharing,
    });
    function current(receipt, projection) {
      return document.visibilityState === "visible" && projection?.outcome === "sent" && !projection.selection?.requestId &&
        projection.selection?.selectionId === receipt.selectionId && liveBoardRecipient() === receipt.recipient &&
        !stopped(2) && !stopped(5) && imagesVisible();
    }
    return {
      dispatch:adapter.dispatch,
      invalidate() { shortcut = undefined; adapter.invalidate(); },
      projection() {
        const projection = adapter.projection();
        return shortcut && !shortcut.used && current(shortcut, projection) ? {...projection, openId:shortcut.id} : projection;
      },
      take(id) {
        const receipt = shortcut;
        if (!receipt || receipt.used || receipt.id !== id || !current(receipt, adapter.projection())) return;
        // A second share of the same selection retires an unfinished read.
        receipt.used = true;
        return {pin:receipt.pin, live:() => shortcut === receipt && current(receipt, adapter.projection())};
      },
    };
  }

  async function boardItemRemoval(owner, events, action, gesture) {
    const first = events[0], recipient = liveBoardRecipient(), selected = openBoardSnapshot;
    const review = action.action === "review_board_item_removal";
    const cancel = action.action === "cancel_board_item_removal";
    const button = review ? "board-item-remove" : cancel ? "board-item-remove-cancel" : "board-item-remove-confirm";
    if (!recipient?.remove || owner !== 2 || events.length !== 1 || first.phase !== "target" ||
        first.origin_node_id != null || first.event_type !== "click" || first.public_id !== button) {
      throw Error("Choose the removal action directly in Board.");
    }
    if (selected?.recipient !== recipient || selected.value.kind !== action.kind ||
        selected.value.snapshotId !== action.id || (review ? selected.epoch !== action.epoch :
          !selected.token || selected.token !== action.token)) return;
    boardItemRemovalStatus = undefined;
    selected.token = undefined;
    if (cancel || selected.readable === false) return;
    boardItemError = undefined;
    const permitted = () => liveBoardRecipient() === recipient && !stopped(2) &&
      section === "home" && (active === 2 || companionFor(active) === 2) &&
      document.visibilityState === "visible" && openBoardSnapshot === selected;
    if (!permitted()) {
      openBoardSnapshot = undefined;
      boardItemRemovalStatus = "denied";
      return;
    }
    if (!gesture?.()) {
      boardItemRemovalStatus = "gesture";
      return;
    }
    if (review) {
      selected.token = crypto.randomUUID();
      return;
    }
    // Only the selected Board copy is eligible, under the same foreground
    // recipient and authority. The sender is independent of this transaction.
    const removal = selected.removing = new AbortController();
    const signal = AbortSignal.any([removal.signal, vms[2].signal, AbortSignal.timeout(6500)]);
    const live = () => !signal.aborted && permitted();
    let outcome;
    try {
      outcome = await library.boardItems.remove(selected.pin, live, signal);
      // Only an interrupted guard can mean timeout. Explicit access errors
      // below and a committed deletion keep their authoritative result.
      if (outcome === "denied" && signal.reason?.name === "TimeoutError" && permitted()) outcome = "failed";
    } catch (error) {
      outcome = removal.signal.aborted || !permitted() ? "denied" : boardStorageFailure(error);
    } finally {
      selected.removing = undefined;
    }
    if (openBoardSnapshot !== selected || liveBoardRecipient() !== recipient) return;
    boardItemRemovalStatus = outcome;
    // Only a committed change or expired authority retires the verified pin.
    if (outcome !== "failed") openBoardSnapshot = undefined;
  }

  function boardStorageFailure(error) {
    return error?.name === "NotAllowedError" || error?.name === "SecurityError" ? "denied" : "failed";
  }

  async function openBoardItem(kind, id, recipient, focus) {
    let received = false;
    try {
      const pin = {kind, id};
      const snapshot = await library.boardItems.read(kind, id, file => Object.assign(pin, file));
      if (!snapshot) return {error:"missing"};
      const bytes = await snapshot.arrayBuffer();
      received = true;
      if (recipient.remove || focus) Object.assign(pin, {size:bytes.byteLength, sha256:await digest(bytes)});
      if (focus) {
        const expected = focus.pin;
        const same = expected.entry ? pin.entry && pin.modified === expected.modified &&
          await pin.entry.isSameEntry(expected.entry) : expected.publication && expected.publication === pin.publication;
        if (!same || expected.size !== pin.size || expected.sha256 !== pin.sha256) return {error:"changed"};
      }
      const value = kind === "image-item"
        ? {kind, snapshotId:id, bytes:snapshot.size,
          preview:await previewUri(await renderImage(bytes, {rotation:0, brightness:0}, "preview"))}
        : readBoardHistorySnapshot(JSON.parse(new TextDecoder("utf-8", {fatal:true}).decode(bytes)));
      if (kind === "history-text" && value?.snapshotId !== id) return {error:"changed"};
      return {opened:{recipient, value, pin, epoch:crypto.randomUUID()}};
    } catch (error) {
      return {error:boardStorageFailure(error), interrupted:!received};
    }
  }

  async function boardItemProjection(payload) {
    const recipient = liveBoardRecipient();
    if (!recipient) return payload;
    const next = {...payload};
    for (const [kind, field] of [["image-item", "boardImages"], ["history-text", "boardHistory"]]) {
      try { next[field] = await library.boardItems.list(kind); }
      catch (error) {
        delete next[field];
        (next.boardListErrors ??= {})[kind] = boardStorageFailure(error);
      }
      if (liveBoardRecipient() !== recipient) return payload;
    }
    const selected = openBoardSnapshot;
    if (selected) {
      const {kind, snapshotId:id} = selected.value;
      const ids = kind === "image-item" ? next.boardImages : next.boardHistory;
      // An absent list cannot invalidate a file identity. It does invalidate
      // outstanding approval, and the receiver decides how to show the copy.
      if (selected.recipient !== recipient || next.boardListErrors?.[kind] === "denied") {
        openBoardSnapshot = undefined;
      } else if (ids && !ids.includes(id)) {
        openBoardSnapshot = undefined;
        boardItemError = "missing";
        boardItemRemovalStatus = undefined;
      } else {
        selected.readable = !!ids;
        if (!ids) selected.token = undefined;
        next.boardSnapshot = selected.value;
        if (recipient.remove) {
          next.boardItemEpoch = selected.epoch;
          if (selected.token) next.boardItemRemoval = {kind, id, token:selected.token};
        }
      }
    }
    if (boardItemError) next.boardItemReadError = boardItemError;
    if (boardItemRemovalStatus) next.boardItemRemovalStatus = boardItemRemovalStatus;
    if (vms[2].fitsMailbox({message:stateMessage(next)})) return next;
    openBoardSnapshot = undefined;
    delete next.boardSnapshot;
    delete next.boardItemEpoch;
    delete next.boardItemRemoval;
    next.boardItemReadError = "limit";
    return vms[2].fitsMailbox({message:stateMessage(next)}) ? next : payload;
  }

  function liveFilesBoard() {
    return liveBoardCopies() && filesBoard.sender && filesBoard.sender === vms[3] &&
      !filesBoard.sender.signal.aborted;
  }

  function liveBoardCopies() {
    return !closed && filesBoard && filesBoard.recipient === vms[2] && !filesBoard.recipient.signal.aborted;
  }

  // Only the displayed release Board owns its copies. The Files grant
  // controls new delivery, never deletion of the source or its exports.
  let removalView, removalReview, removalStatus;
  function retireRemoval(status) {
    removalView = removalReview = undefined;
    removalStatus = status;
  }
  function removalProjection(previous) {
    if (!liveBoardCopies() || !filesBoard.remove || filesOperation || filesShare ||
        document.visibilityState !== "visible") {
      retireRemoval();
      return {};
    }
    const contents = JSON.stringify(previous);
    if (!removalView || removalView.owner !== filesBoard || removalView.contents !== contents) {
      if (removalView) retireRemoval(removalReview ? "changed" : undefined);
      removalView = {owner:filesBoard, contents, epoch:crypto.randomUUID()};
    }
    return {fileSnapshotEpoch:removalView.epoch, fileSnapshotRemoval:removalReview,
      fileSnapshotRemovalStatus:removalStatus};
  }
  async function handleRemoval(request, gesture) {
    const view = removalView;
    const current = () => Boolean(view && view === removalView && view.owner === filesBoard &&
      liveBoardCopies() && document.visibilityState === "visible" && !filesOperation && !filesShare &&
      section === "home" && (active === 2 || companionFor(active) === 2));
    const {id, action} = request;
    if (!current() || typeof id !== "string" || Object.keys(request).length !== 3) return;
    if (action === "review_shared_text_removal") {
      if (request.epoch !== view.epoch || !gesture?.()) return;
      const matches = boardSnapshotRows.filter(row => row.snapshotId === id);
      if (matches.length !== 1) return retireRemoval("changed");
      // Publish reads the private document again before exposing the token.
      removalReview = {id, token:crypto.randomUUID()};
      removalStatus = undefined;
      return;
    }
    if (!removalReview || removalReview.id !== id || request.token !== removalReview.token || !gesture?.()) return;
    removalReview = undefined;
    if (action === "cancel_shared_text_removal") return;
    try {
      const previous = JSON.parse(view.contents);
      const candidate = resources.prepareBoardRemoval(previous, id);
      if (candidate.status !== "removed") return retireRemoval("changed");
      // Compare under the existing writer lock or IndexedDB transaction.
      // Any intervening append, replacement or reordering invalidates review.
      await library.compareAndStore(BOARD_FILE_SNAPSHOTS, previous, candidate.next, BOARD_FILE_LIMIT, current);
      const saved = await library.read(BOARD_FILE_SNAPSHOTS, undefined, BOARD_FILE_LIMIT);
      if (current()) retireRemoval(JSON.stringify(saved) === JSON.stringify(candidate.next) ? "removed" : "changed");
    } catch (error) {
      if (!current()) return;
      if (error?.cleanupIncomplete) return retireRemoval("failed");
      let status = "failed";
      try {
        const latest = await library.read(BOARD_FILE_SNAPSHOTS, undefined, BOARD_FILE_LIMIT);
        if (JSON.stringify(latest) !== view.contents) status = "changed";
      } catch { /* An unreadable document does not establish removal. */ }
      if (current()) retireRemoval(status);
    }
  }

  async function refreshSharedReceipt() {
    const receipt = sharedTextReceipt();
    if (!receipt || !filesBoard.remove || typeof resources.sharedTextOrdinal !== "function" ||
        filesShareReceipt?.status !== "received") return;
    let ordinal;
    try {
      const previous = await library.read(BOARD_FILE_SNAPSHOTS, undefined, BOARD_FILE_LIMIT);
      if (receipt !== sharedTextReceipt()) return;
      ordinal = resources.sharedTextOrdinal(resources.readBoardFiles(previous), receipt.id, filesPreviewPin.preview.text);
    } catch { /* An unverified shortcut must not display a stale number. */ }
    if (receipt !== sharedTextReceipt()) return;
    if (ordinal) filesShareReceipt = {status:"received", ordinal};
    else {
      filesPreviewPin.shared = undefined;
      filesShareReceipt = undefined;
    }
  }

  function cancelFilesShare() {
    filesShare?.controller.abort();
    filesShare = undefined;
  }

  function startFilesShare(selection, gesture) {
    const source = filesPreviewPin;
    if (!liveFilesBoard() || !filesVisible() || !source || typeof gesture !== "function" || filesShare ||
        task || picker || importTask || source.selection !== selection || source.requestId !== filesRequest) return;
    const controller = new AbortController();
    const endpoints = filesBoard;
    const signal = AbortSignal.any([controller.signal, endpoints.sender.signal, endpoints.recipient.signal]);
    const op = {source, endpoints, controller, snapshotId:crypto.randomUUID()};
    retireRemoval();
    filesShare = op;
    source.shared = undefined;
    filesShareReceipt = undefined;
    filesPolicyStatus = undefined;
    const live = () => filesShare === op && !signal.aborted && liveFilesBoard() && filesBoard === endpoints &&
      filesVisible() && !task && !picker && !importTask && filesPreviewPin === source && filesRequest === source.requestId;
    async function share() {
      const policy = fileSharePolicy(await library.read(FILE_SHARE_POLICY, undefined, FILE_SHARE_POLICY_LIMIT));
      if (!live() || policy.blocked) throw Error("Files to Board access expired");
      return resources.confirmFilesBoardShare({name:source.file, gesture, signal}, async approved => {
        const guard = () => Boolean(live() && !approved.aborted && document.visibilityState === "visible");
        requireScopeGuard(guard);
        const previous = await library.read(BOARD_FILE_SNAPSHOTS, undefined, BOARD_FILE_LIMIT);
        requireScopeGuard(guard);
        const candidate = resources.prepareBoardShare(previous, op.snapshotId, source.preview.text);
        if (candidate.status !== "received") return {status:candidate.status};
        await library.compareAndStoreAuthorized(BOARD_FILE_SNAPSHOTS, previous, candidate.next,
          BOARD_FILE_LIMIT, guard, {key:FILE_SHARE_POLICY, limit:FILE_SHARE_POLICY_LIMIT, condition(value) {
            const current = fileSharePolicy(value);
            return !current.blocked && current.generation === policy.generation;
          }}, {...source, signal:approved});
        requireScopeGuard(guard);
        const saved = await library.read(BOARD_FILE_SNAPSHOTS, undefined, BOARD_FILE_LIMIT);
        requireScopeGuard(guard);
        if (JSON.stringify(saved) !== JSON.stringify(candidate.next)) throw Error("Board snapshot verification failed");
        source.shared = {id:op.snapshotId, generation:policy.generation, endpoints};
        return {status:"received", ordinal:candidate.ordinal};
      });
    }
    void share().then(result => {
      if (live()) filesShareReceipt = result;
    }).catch(error => {
      if (live()) filesShareReceipt = {status:error?.code === "DENIED" ? "denied" : "failed"};
    }).finally(() => {
      if (filesShare !== op) return;
      filesShare = undefined;
      filesPreviewChanged = true;
      if (!closed) wake();
    });
  }

  function sharedTextReceipt() {
    const source = filesPreviewPin;
    const receipt = source?.shared;
    if (receipt && receipt.endpoints === filesBoard && liveFilesBoard() && filesVisible() &&
        !filesShare && !filesOperation && !task && !picker && !importTask &&
        source.requestId === filesRequest && source.preview === filesPreview &&
        filesPolicy && !filesPolicy.blocked && filesPolicy.generation === receipt.generation) return receipt;
  }

  async function locateSharedText(id, gesture) {
    const receipt = sharedTextReceipt();
    if (!receipt?.endpoints.openShared || receipt.id !== id || !gesture?.()) return;
    try {
      const policy = fileSharePolicy(await library.read(FILE_SHARE_POLICY, undefined, FILE_SHARE_POLICY_LIMIT));
      if (receipt === sharedTextReceipt() && !policy.blocked && policy.generation === receipt.generation) {
        return {id, text:filesPreviewPin.preview.text, endpoints:filesBoard, generation:receipt.generation};
      }
    } catch { /* A missing policy cannot confirm the shortcut. */ }
  }

  async function confirmSharedText(focus, rows) {
    const matches = rows?.filter(item => item.snapshotId === focus.id);
    if (matches?.length !== 1 || matches[0].text !== focus.text) return false;
    // Navigation may have retired the Files preview by the time Board loads.
    // Recheck the original endpoints and policy after the snapshot read.
    try {
      const policy = fileSharePolicy(await library.read(FILE_SHARE_POLICY, undefined, FILE_SHARE_POLICY_LIMIT));
      return Boolean(liveFilesBoard() && focus.endpoints === filesBoard &&
        !policy.blocked && policy.generation === focus.generation);
    } catch { return false; }
  }

  async function setFilesSharePolicy(generation, gesture) {
    if (!liveFilesBoard() || !filesVisible() || !gesture?.()) return;
    cancelFilesShare();
    if (filesPreviewPin) filesPreviewPin.shared = undefined;
    filesShareReceipt = undefined;
    filesPolicyStatus = undefined;
    try {
      const raw = await library.read(FILE_SHARE_POLICY, undefined, FILE_SHARE_POLICY_LIMIT);
      const policy = fileSharePolicy(raw);
      if (policy.generation !== generation || generation >= Number.MAX_SAFE_INTEGER) throw Error("Files sharing policy changed");
      await library.compareAndStore(FILE_SHARE_POLICY, raw,
        {version:1, generation:generation + 1, blocked:!policy.blocked}, FILE_SHARE_POLICY_LIMIT,
        () => Boolean(liveFilesBoard() && filesVisible()));
      filesPolicyStatus = policy.blocked ? "Files can request permission to share with Board." : "Files sharing with Board blocked.";
    } catch { filesPolicyStatus = "Could not change Files sharing. Reopen Files and try again."; }
  }
  let filesPreviewChanged = false;
  let filesStorage, filesStorageError;

  function filesVisible(layout = skin) {
    return section === "home" && (active === 3 || companionFor(active, layout) === 3) && !stopped(3);
  }

  function cancelFilesDownload() {
    const op = filesDownloadOperation;
    filesDownloadOperation = undefined;
    filesDownload = undefined;
    filesDownloadStatus = undefined;
    op?.controller.abort();
  }

  function filesDownloadAvailable() {
    return filesDownloadActor && filesDownloadActor === vms[3] && !filesDownloadActor.signal.aborted;
  }

  function currentFilesDownload(source) {
    return source && filesDownload === source && source.actor === filesDownloadActor &&
      source.actor === vms[3] && !source.actor.signal.aborted && !closed && filesRead &&
      source.frame === filesFrame && source.requestId === filesRequest && source.preview === filesPreview &&
      !filesOperation && !task && !picker && !importTask;
  }

  function startFilesDownload(id, gesture) {
    const source = filesDownload;
    if (!currentFilesDownload(source) || !source.published || source.selection !== id ||
        !filesVisible() || typeof gesture !== "function" || filesDownloadOperation) return;
    const controller = new AbortController();
    const signal = AbortSignal.any([controller.signal, source.actor.signal]);
    const op = {controller};
    filesDownloadOperation = op;
    filesDownloadStatus = undefined;
    const current = () => filesDownloadOperation === op && !signal.aborted && currentFilesDownload(source) &&
      source.published && filesVisible() ? source.bytes ?? source.preview.text : undefined;
    async function download() {
      if (current() === undefined) return;
      const name = source.preview.file.split("/").at(-1);
      const requested = await resources.confirmFilesDownload({name, gesture, signal, current});
      if (current() !== undefined) filesDownloadStatus = requested === true
        ? "Download requested. Check your browser." : "Download not requested.";
    }
    void download().catch(() => {
      if (current() !== undefined) filesDownloadStatus = "Could not request the download.";
    }).finally(() => {
      if (filesDownloadOperation !== op) return;
      filesDownloadOperation = undefined;
      filesPreviewChanged = true;
      if (!closed) wake();
    });
  }

  function clearFilesPreview() {
    cancelFilesDownload();
    cancelFilesShare();
    filesPreviewPin = undefined;
    filesShareReceipt = undefined;
    filesOperation?.controller.abort();
    filesOperation = undefined;
    filesPreview = undefined;
    filesPreviewStatus = undefined;
  }

  function bindFilesRead(identity, actor) {
    if (!identity || !(actor.signal instanceof AbortSignal) || typeof library.withHomeSelection !== "function" ||
        typeof resources.bindHomeFileRead !== "function" || !globalThis.isSecureContext || self !== top ||
        typeof globalThis.HTMLDialogElement?.prototype.showModal !== "function") return;
    const subject = identity.artifact + "@" + identity.digest;
    const generation = crypto.randomUUID();
    const current = (candidateId, requestId) => {
      const op = filesOperation;
      if (!op || !op.version || op.frame !== filesFrame || op.candidateId !== candidateId ||
          op.requestId !== requestId || op.signal.aborted || closed || !filesVisible() || task || picker || importTask) return;
      return {subject, generation, candidateId, requestId, version:op.version,
        name:op.file.split("/").at(-1), location:op.file, gesture:op.gesture, sizeAfterRead:op.sizeAfterRead};
    };
    filesRead = resources.bindHomeFileRead({subject, appName:"Files", generation, lifetime:actor.signal, current,
      read({subject:caller, generation:epoch, candidateId, requestId, version, maxBytes, signal}) {
        const op = filesOperation;
        if (!op || caller !== subject || epoch !== generation || !op.read || version !== op.version ||
            maxBytes !== op.limit || signal.aborted || !current(candidateId, requestId)) throw Error("Home read expired");
        const read = op.read;
        op.read = undefined;
        return read(() => !signal.aborted && Boolean(current(candidateId, requestId)));
      }});
    if (filesRead && !boot.installation && profile === "release" && actor === vms[3] &&
        typeof resources.confirmFilesDownload === "function") filesDownloadActor = actor;
  }

  let filesPngWork;
  function startFilesPreview(candidateId, gesture) {
    if (!filesRead || !filesFrame || !filesVisible() || task || picker || importTask ||
        typeof candidateId !== "string" || typeof gesture !== "function") return;
    const [epoch, index, extra] = candidateId.split(":");
    if (epoch !== filesFrame.epoch || !/^(0|[1-9]\d{0,3})$/.test(index ?? "") || extra !== undefined) return;
    const file = filesFrame.files[Number(index)];
    const markdown = bookMarkdown(file), png = imagePng(file);
    const binary = markdown || png;
    if (!file || !(readableExport(file) || (binary && filesDownloadAvailable()))) return;
    clearFilesPreview();
    const controller = new AbortController();
    const signal = AbortSignal.any([controller.signal, vms[3].signal, AbortSignal.timeout(65000)]);
    const op = {frame:filesFrame, file, candidateId, controller, signal, gesture, requestId:++filesRequest,
      limit:png ? FILE_PNG_LIMIT : FILE_PREVIEW_LIMIT, cancelId:png ? crypto.randomUUID() : undefined};
    filesOperation = op;
    const current = () => filesOperation === op && !signal.aborted && filesVisible() && !closed &&
      op.frame === filesFrame && op.requestId === filesRequest && !task && !picker && !importTask &&
      (!binary || filesDownloadAvailable());
    async function preview() {
      // A cancelled bitmap decode may still hold browser memory. Keep only
      // one full-size PNG in flight and let newer selections supersede waiters.
      if (png && filesPngWork) await filesPngWork;
      if (!current()) return;
      let pin, checked;
      const inspect = png ? bytes => {
        checkFilesPng(bytes);
        checked = bytes;
      } : undefined;
      const bytes = await library.withHomeSelection(file, op.limit, signal, (version, read, storage) => {
        if (!current()) throw Error("File selection expired");
        op.sizeAfterRead = png && storage?.sizeAfterRead === true;
        op.version = version;
        op.read = read;
        return filesRead({candidateId, requestId:op.requestId, maxBytes:op.limit, signal});
      }, selected => { pin = selected; }, inspect);
      if (!current()) return;
      if (binary) {
        // Original image slots use a source ID. Only Markdown always uses the
        // digest prefix. Both require this exact approved Home version.
        if (!validHomeVersion(pin) || pin.version !== op.version || pin.bytes !== bytes.byteLength ||
            pin.bytes > op.limit || (markdown && file !== excerptExportPath(pin.sha256)) ||
            await digest(bytes) !== pin.sha256) throw Error("Home file changed");
        if (!current()) return;
      }
      if (png) {
        if (checked !== bytes) checkFilesPng(bytes);
        const thumbnail = await renderImage(bytes, {rotation:0, brightness:0}, "preview");
        if (!current()) return;
        const image = await previewUri(thumbnail);
        if (!current()) return;
        filesPreview = {file, image, text:"", closeId:op.cancelId};
      } else {
        const text = new TextDecoder("utf-8", {fatal:true, ignoreBOM:true}).decode(bytes);
        filesPreview = {file, text};
      }
      if (filesDownloadAvailable()) {
        filesDownload = {actor:filesDownloadActor, frame:op.frame, requestId:op.requestId,
          preview:Object.freeze(filesPreview), bytes:binary ? bytes : undefined,
          selection:crypto.randomUUID(), published:false};
      }
      if (!binary && pin && liveFilesBoard()) filesPreviewPin = {file, pin, contents:bytes, preview:filesPreview,
        requestId:op.requestId, selection:crypto.randomUUID()};
    }
    const work = preview().catch(error => {
      if (filesOperation !== op || !filesVisible()) return;
      filesPreviewStatus = error?.code === "DENIED" ? "File preview cancelled." :
        png && error instanceof HomeFileTooLarge
          ? "PNG exceeds the preview limit. Choose up to 32 MiB, 16,384 pixels per side and 33,554,432 pixels total."
          : "Could not preview this file. Select it again.";
    }).finally(() => {
      if (filesPngWork === work) filesPngWork = undefined;
      if (filesOperation !== op) return;
      filesOperation = undefined;
      filesPreviewChanged = true;
      if (!closed) wake();
    });
    if (png) filesPngWork = work;
  }
  let epubRead, epubImport, bookNotice, epubRequest = 0;
  let epubOffers = new Map();
  let closed = false, player;
  const packageReview = profile === "release" && !boot.installation
    ? resources.packageReview?.(library[packages], digest, open, () => vms[0]?.initial.installedPickerProtocol) : null;
  const canOpenOpml = Boolean(canOpenFeed && boot.opmlAvailable === true && resources.canSelectOpml && resources.previewOpml && resources.exportOpml && typeof library.compareAndStore === "function");
  async function validateOpml(catalog) {
    if (catalog?.version !== 1 || !Array.isArray(catalog.entries) || catalog.entries.length > 32
        || Object.keys(catalog).sort().join() !== "entries,version"
        || !catalog.entries.every(entry => entry && typeof entry.url === "string" && typeof entry.title === "string" && typeof entry.folder === "string")) throw Error("Invalid subscriptions");
    if (catalog.entries.length) await resources.exportOpml(catalog,"validation.opml",AbortSignal.timeout(6500));
  }
  async function restoreOpml() {
    try {
      const saved = await library.read(OPML_KEY,undefined,OPML_LIMIT);
      const catalog = saved === undefined ? {version:1,entries:[]} : saved;
      await validateOpml(catalog);
      opmlSaved=saved; opmlCatalog=catalog; opmlUnavailable=false;
    } catch { opmlUnavailable=true; opmlStatus="Could not read subscriptions. Restore the directory and try Preview again."; }
  }
  if (canOpenOpml) await restoreOpml();
  let catalogChanged = false, remote = null;
  if (packageReview) {
    packageReview.onchange = () => { if (!closed) { catalogChanged = true; wake(); } };
    await packageReview.recover();
  }
  let builtinAccess, builtinBundles, boardEditing, builtinWakeReady=false;
  const close = () => {
    if (closed) return;
    closed = true;
    workspaceLifetime.abort();
    cancelEpubImport();
    clearFilesPreview();
    builtinAccess?.close();
    packageReview?.close();
    remote?.dispose();
    task?.stop(sequence);
    importTask?.cancel();
    feedTask?.cancel();
    opmlTask?.cancel();
    readerSite?.close();
    retireRemoval();
    player?.close();
    vms.forEach(vm => vm.close());
    library.close?.();
  };
  let skin = "columns";
  const sections = ["home", "apps", "activity", "control", "settings"];
  let section = "home", theme = "dark", prefsError = false, workspace = false;
  let manifests = [];
  async function readTheme() {
    const value = await library.read("workspace.json", {theme:"dark"}, 1024);
    if (!value || Object.keys(value).length !== 1 || !["dark","light"].includes(value.theme)) {
      throw Error("Invalid appearance preferences");
    }
    return value.theme;
  }
  async function appearance(next) {
    if (!workspace || section !== "settings" || !["dark","light"].includes(next)) {
      throw Error("Unexpected appearance request");
    }
    try {
      if (await readTheme() !== theme) throw Error("Preferences changed");
      await library.store("workspace.json", {theme:next}, 1024);
    } catch {
      prefsError = true;
      status = "Appearance could not be saved. Check the browser profile.";
      return;
    }
    prefsError = false;
    theme = next;
    status = "Appearance saved";
    // Reader owns its current position. A visual change must not reset it
    // or replay the source feed and a stale reading checkpoint.
    if (!stopped(1)) await message(1, {type:"appearance", theme});
  }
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
  // A signed installation may omit the optional independent skin. In that
  // case the standard Shell itself provides both slots, just as on native.
  const shellFor = layout => layout === "deck" && boot.hasDeck !== false ? "shell-deck" : "shell";
  let currentShell = shellFor(skin);
  const boardLimit = BOARD_LIMIT;
  let board = [], boardEntries=[], boardSaved, boardExcerpt=null, boardFocus, boardView, boardPagingVm, boardPaging=false, boardReferenceVm, boardReferenceSnapshot, boardReferenceIds;
  let boardUnavailable = false;
  async function restoreBoard() {
    try {
      const saved = await library.read("board.json", undefined, 512 * 1024);
      if (vms[2]) {
        const document=await boardDocumentOperation(saved);
        boardEntries=document.entries;
      } else {
        const legacy=saved===undefined ? [] : saved;
        if(!validBoard(legacy))throw Error("Invalid board data");
        boardEntries=legacy.map(id=>({kind:"article",id}));
      }
      boardSaved=saved;
      board=boardEntries.filter(entry=>entry.kind==="article").map(entry=>entry.id);
      boardUnavailable = false;
    } catch {
      // An unreadable index must never be treated as an empty writable board.
      boardUnavailable = true;
    }
    return !boardUnavailable;
  }
  await restoreBoard();
  async function changeBoard(change, lease) {
    // Reduce against the current durable collection; CAS still rejects a writer
    // racing between this bounded read and publication.
    const current=await library.read("board.json",undefined,524288);
    const next=await boardDocumentOperation(current,change);
    if (lease) {
      await builtinAccess.check(lease);
      await library.compareAndStoreAuthorized("board.json",current,next,524288,()=>builtinAccess.valid(lease),
        {key:BUILTIN_ACCESS_KEY,limit:BUILTIN_ACCESS_LIMIT,condition:builtinAccess.condition(lease)});
    } else await library.compareAndStore("board.json",current,next,524288);
    boardSaved=next;boardEntries=next.entries;board=boardEntries.filter(entry=>entry.kind==="article").map(entry=>entry.id);
    boardExcerpt=null;
    if (change.type === "collect") boardFocus=change.entry.kind === "article" ? change.entry.id : "excerpt:"+change.entry.id;
  }
  async function boardPageContext() {
    const vm=vms[2], snapshot=boardSaved;
    if(boardReferenceVm!==vm || boardReferenceSnapshot!==snapshot || !boardReferenceIds) {
      const references=await boardDocumentOperation(snapshot,undefined,undefined,undefined,true);
      if(vms[2]!==vm || boardSaved!==snapshot)throw Error("Board references changed");
      boardReferenceVm=vm;boardReferenceSnapshot=snapshot;boardReferenceIds=references.articles;
    }
    // The application chooses its real references before the Host joins the
    // corresponding Reader titles. Uncollected feed titles never enter Board.
    return {articles:boardReferenceIds.map(id=>entries.get(id)).filter(Boolean).map(entry=>({id:entry.reader.id,title:entry.reader.title})),
      canSave:builtinAccess ? builtinAccess.allowed("save") : true,readableExcerpts:"all"};
  }
  async function boardPage(intent={kind:"refresh"}, preparedContext) {
    const context=preparedContext ?? await boardPageContext();
    boardView=await boardDocumentOperation(boardSaved,undefined,undefined,{context,intent});
    return boardView;
  }
  function editingSource() {
    const selected=boardView?.selected;
    if (boardUnavailable || section !== "home" || selected?.kind !== "article" ||
        selected.canRead !== true || !boardEntries.some(entry=>entry.kind === "article" && entry.id === selected.id)) return;
    const entry=entries.get(selected.id);
    if (entry) return {id:selected.id, entry, vm:vms[2], feedRevision, board:boardSaved};
  }
  function validProgress(progress) {
    const article = entries.get(progress?.id)?.reader;
    return Boolean(article && Number.isSafeInteger(progress.page) && progress.page >= 0 &&
      progress.page < (article.pages?.length ?? 1));
  }
  let progress = null, titleAnchor = null;
  // A session feed can contain the same article IDs as the saved feed.
  const persistProgress = feedSource !== "override";
  if (persistProgress) {
    try {
      const saved = await library.read("reader-progress.json", null, 4096);
      if (validProgress(saved)) progress = {id:saved.id, page:saved.page};
    } catch {
      // Progress is optional and a damaged checkpoint cannot block reading.
    }
    if (feedSource) {
      try {
        const id = await library.read("reader-titles.json", null, 4096);
        if (typeof id === "string" && entries.has(id)) titleAnchor = id;
      } catch {
        // A broken list position must not discard a valid article page.
      }
    }
  }
  if (profile === "release" && resources.open && !boot.installation) {
    remote = resources.filesWebDAV?.(() => {
      if (!closed) { catalogChanged = true; wake(); }
    });
  }
  let receipt = await lastSave(library, remote);
  // Dismissing a picker changes the Files result, but never starts a task.
  // Preserve the last admitted save separately, without its path or stop ID.
  let historySequence = 0;
  const reminder = profile === "release" && resources.open && !boot.installation ? activityReminder() : null;
  const historyId = () => "h" + (++historySequence).toString(36).padStart(7, "0");
  let lastTask = receipt ? {id:historyId(), revision:1, phase:receipt.status, bytes:receipt.bytes} : null;
  const olderSaves = [];
  let activityWatch = {selected:null, updated:false, error:false};
  function archiveLastTask() {
    // One session label follows the admitted task through progress, its
    // terminal outcome and archival. It is never a stop or storage handle.
    reminder?.discard();
    delete activityWatch.review;
    task.activityId = historyId();
    if (!lastTask) return;
    olderSaves.unshift(lastTask);
    if (olderSaves.length > 49 && olderSaves.pop().id === activityWatch.selected) {
      activityWatch = {selected:null, updated:false, error:true};
    }
  }
  let active = 1, picker = null, revision = 0, lastFrameWithoutHome = 0;
  let frameProof, published = [];
  // Only the last committed Shell and mounted slots may wake. A hidden
  // provider retains its deadline without running a browser heartbeat.
  let timed = [];
  function enableTimers(enabled) {
    timed = [];
    vms.forEach((vm, index) => {
      if (!vm.enableTimers) return;
      const live = enabled && !closed && (index === 0 || published.includes(index));
      vm.enableTimers(live);
      if (live) timed.push([index, vm]);
    });
  }
  // Session-only launcher history. Passive mounts and automatic transitions
  // after collecting an article or saving a file do not count as launches.
  let recent = [];
  let status = receipt?.status === "recovered" ? "Recovered file. Check Files." :
    receipt?.status === "unknown" ? "Save result unknown. Check Files." : "Ready";
  const shellBundleCache = new Map([["shell", {manifest:boot.manifest, source:boot.source, builtinIntegrity:boot.builtinIntegrity}]]);

  const NAMES = ["", "reader", "board", "files", "home", "images", "books", "video"];
  const BOOK_IMPORT_EXT = ["txt", "md", "markdown", "htm", "html"];
  // Files may copy the File returned by its own picker. Books Home reads
  // require separate authorization for the selected Home object.
  const epubCandidates = () => library.scanHome(["epub"], BOOK_LIMIT, {namesOnly:true});
  const importExtensions = [...IMAGE_EXT, ...BOOK_IMPORT_EXT,
    ...(typeof resources.parseLocalEpub === "function" ? ["epub"] : []),
    ...VIDEO_EXTENSIONS, ...CAPTION_EXTENSIONS];
  function defaultHome() {
    return {
      version:1, next_id:3,
      placements:[
        {id:1, provider:"Files", contract:1, size:"Standard", hidden:false},
        {id:2, provider:"News", contract:1, size:"Standard", hidden:false},
      ],
    };
  }
  // A known placement with a different widget contract can be removed in
  // the editor. It must never become a saved layout or a recovery backup.
  function validHome(value, allowIncompatible = false) {
    if (!value || value.version !== 1 || !Number.isInteger(value.next_id) ||
        !Array.isArray(value.placements) || value.placements.length > 20 ||
        value.next_id <= 1 || value.next_id >= 0xffffffff) return false;
    const seen = new Set();
    for (const p of value.placements) {
      if (!p || !Number.isInteger(p.id) || p.id <= 0 || p.id >= value.next_id || seen.has(p.id) ||
          !["News","Files"].includes(p.provider) || !Number.isInteger(p.contract) ||
          p.contract < 0 || p.contract > 65535 || (!allowIncompatible && p.contract !== 1) ||
          !["Compact","Standard","Wide"].includes(p.size) || typeof p.hidden !== "boolean") return false;
      seen.add(p.id);
    }
    return true;
  }
  async function readHomeLayout(key) {
    try {
      return await library.read(key);
    } catch (error) {
      if (!(error instanceof SyntaxError)) throw error;
      // Only a missing file returns undefined. Truncated JSON needs recovery.
      return null;
    }
  }
  let home = defaultHome(), homeNotice = "";
  const savedHome = await readHomeLayout("home.json");
  if (validHome(savedHome, true)) home = savedHome;
  else if (savedHome !== undefined) {
    const previous = await readHomeLayout("home.previous.json");
    if (validHome(previous)) {
      home = previous;
      homeNotice = "Could not load this layout. Showing the previous one.";
    } else homeNotice = "Could not load this layout. Showing the built-in layout.";
  }
  const unavailable = new Set();
  const indexes = {images:"images.json", books:"books.json", video:"videos.json"};
  // Keep the original image slot. Explicit copies use the rendered PNG digest.
  const imageExportPath = id => "Documents/images/image-" + id + ".png";
  const imageCopyPath = sha256 => imageExportPath(sha256.slice(0, 16));
  const canCopyImage = profile === "release" && Boolean(resources.open) && !boot.installation;
  const excerptExportPath = sha256 => "Documents/books/excerpt-" + sha256.slice(0, 12) + ".md";
  const unconfirmed = "Export unconfirmed.";
  async function mediaExportReceipt(key, state, {file, bytes, sha256, copyOf}, compareConflict = false) {
    const image = key === indexes.images;
    // Allow for PNG overhead on a 32-megapixel RGBA canvas. An excerpt
    // contains three bounded strings and a passage number.
    const limit = image ? 32 * 1024 * 1024 * 5 : 64 * 1024;
    if (!Number.isSafeInteger(bytes) || bytes <= 0 || bytes > limit ||
        typeof sha256 !== "string" || !/^[0-9a-f]{64}$/.test(sha256)) {
      return {status:"unknown"};
    }
    const matches = image ? state.items.some(item => copyOf === undefined
      ? file === imageExportPath(item.id)
      : copyOf === item.id && file === imageCopyPath(sha256))
      : file === excerptExportPath(sha256);
    if (!matches) return {status:"unknown"};
    // Only the original PNG conflict can offer a copy. A length mismatch
    // is conclusive without reading past the expected byte count.
    const mismatch = {status:compareConflict ? "different" : "unknown"};
    try {
      const actual = await library.readHome(file, bytes);
      if (actual.byteLength !== bytes || await digest(actual) !== sha256) return mismatch;
      const result = {status:"saved", file, bytes, sha256};
      if (image && copyOf !== undefined) result.copyOf = copyOf;
      return result;
    } catch (error) {
      // Permission, I/O and digest failures cannot establish a difference.
      return error instanceof HomeFileTooLarge ? mismatch : {status:"unknown"};
    }
  }
  const mediaSnapshots = new Map();
  // Keep each fallback in its provider's sandbox. Only a verified export
  // whose index commit failed needs a separate record.
  const mediaRecoveryKeys = new Map([[indexes.images, "images.export.json"]]);
  const snapshotDigest = key => digest(new TextEncoder().encode(JSON.stringify(mediaSnapshots.get(key))));
  async function rememberMediaExport(key, receipt) {
    const destination = mediaRecoveryKeys.get(key);
    if (!destination || receipt?.status !== "saved" || !mediaSnapshots.get(key)) return false;
    try {
      const {file, bytes, sha256, copyOf} = receipt;
      await library.store(destination, {index:await snapshotDigest(key), file, bytes, sha256, copyOf}, 1024);
      return true;
    } catch {
      // Storage can also reject this small record. Leave the export untouched.
      return false;
    }
  }
  async function recoverMediaExport(key, value) {
    const source = mediaRecoveryKeys.get(key);
    if (!source) return;
    try {
      const proof = await library.read(source, null, 1024);
      if (proof === null) return;
      if (!mediaMap(proof) || typeof proof.index !== "string" || !/^[a-f0-9]{64}$/.test(proof.index)) {
        return {...value, receipt:{status:"unknown"}, status:unconfirmed};
      }
      if (proof.index !== await snapshotDigest(key)) return;
      const checked = await mediaExportReceipt(key, value, proof);
      if (checked.status === "saved") {
        return {...value, receipt:{...checked, status:"recovered", warning:"index_update_failed"},
          status:"Content verified. Original export unconfirmed."};
      }
    } catch {
      // An unreadable proof must not disable the library or revive an old success.
    }
    return {...value, receipt:{status:"unknown"}, status:unconfirmed};
  }
  async function loadMedia(key) {
    const empty = key === "images.json" ? {items:[], selected:null, status:"", receipt:null} :
      key === "books.json" ? {shelf:[], current:null, positions:{}, bookmarks:{}, annotations:{}, excerpts:[], status:"", receipt:null} :
      {playlist:[], current:null, positions:{}, playing:false, subtitles:{}, status:"", receipt:null};
    try {
      const value = await library.read(key, undefined, MEDIA_LIMITS[key]);
      if (value === undefined || validMediaIndex(key, value)) {
        mediaSnapshots.set(key, value === undefined ? undefined : structuredClone(value));
        if (key === "books.json" && value) {
          for (const record of value.shelf) {
            const context = await bookRenderedContext(record);
            if (record.context && record.context !== context) throw Error("Book rendering context changed");
            record.context = context;
          }
        }
        unavailable.delete(key);
        if (key === "videos.json" && value) {
          value.playing = false;
          if (value.status === "Playing") value.status = "Paused";
        } else if (value) {
          const recovered = await recoverMediaExport(key, value);
          if (recovered) return recovered;
          const prior = value.receipt;
          if (prior?.status === "saved") {
            value.receipt = await mediaExportReceipt(key, value, prior);
          } else if ((prior != null && !["failed", "conflict"].includes(prior.status)) ||
              value.status === "Excerpt exported" || value.status.startsWith("Exported · ")) {
            value.receipt = {status:"unknown"};
          }
          if (value.receipt?.status === "unknown") value.status = unconfirmed;
        }
        return value ?? empty;
      }
    } catch {
      // Keep both unreadable and structurally invalid indexes on disk.
    }
    unavailable.add(key);
    return {...empty, status:"Could not open the saved library. Restore the index and reload."};
  }
  function unchangedExportConflict(key, previous, next) {
    if (next.receipt?.status !== "conflict" || previous.receipt?.status !== "conflict" ||
        next.receipt.file !== previous.receipt.file || next.status !== previous.status) return false;
    const saved = mediaSnapshots.get(key);
    if (!saved) return false;
    // Images stamps commits with an internal revision. Compare the complete
    // result before allocating a new revision or updating a Books checkpoint.
    const committed = key === indexes.images ? {...saved,indexRevision:next.indexRevision} : saved;
    const result = JSON.stringify(next);
    return result === JSON.stringify(previous) && result === JSON.stringify(committed);
  }
  async function persistMedia(key, previous, next,
      failureStatus = "Could not save changes. Check available storage and try again.", bookGuard) {
    try {
      if (key === "books.json") {
        await library.compareAndStore(key, mediaSnapshots.get(key), next, MEDIA_LIMITS[key], bookGuard);
        mediaSnapshots.set(key, structuredClone(next));
      } else if (key === indexes.images) {
        // Identical edits made later must not resurrect an earlier recovery.
        const committed = {...next, indexRevision:crypto.randomUUID()};
        await library.compareAndStore(key, mediaSnapshots.get(key), committed, MEDIA_LIMITS[key]);
        mediaSnapshots.set(key, committed);
      } else await library.store(key, next, MEDIA_LIMITS[key]);
      return next;
    } catch {
      // A Home export is an independent commit. Report it without claiming
      // that the index was updated or attempting to delete a user file.
      const exported = next.receipt?.status === "saved";
      if (exported && mediaRecoveryKeys.has(key) && !await rememberMediaExport(key, next.receipt)) {
        return {...previous, receipt:next.receipt,
          status:"Export saved. Could not update the library index or keep the receipt."};
      }
      if (next.receipt?.status === "unknown") {
        return {...previous, receipt:next.receipt, status:unconfirmed + " Could not update the library index."};
      }
      return {...previous, receipt:exported ? next.receipt : null,
        status:exported ? "Export saved. Could not update the library index." : failureStatus};
    }
  }
  async function updateMedia(key, previous, apply, request) {
    if (unavailable.has(key)) return previous;
    try {
      return await apply(previous, request);
    } catch (error) {
      const message = error?.name === "Error" ? error.message : "Could not read the selected file.";
      return {...previous, status:message, receipt:null};
    }
  }
  let images = await loadMedia(indexes.images);
  if (typeof mediaRecoveryKeys !== "undefined") mediaRecoveryKeys.set(indexes.books, "books.export.json");
  let books = await loadMedia(indexes.books);
  let bookScan = null;
  let videos = await loadMedia(indexes.video);
  let videoCatalog, playbackChanged = false;
  player = createBrowserPlayer({media, engine:boot.videoEngine, owner:7, wake, async open(item) {
    const extension = item.path.split(".").pop().toLowerCase();
    if (!VIDEO_EXTENSIONS.includes(extension) || relativeParts(item.path).length > 4 ||
        (await digest(new TextEncoder().encode(item.path))).slice(0, 16) !== item.id) {
      throw Error("Choose a video in Home");
    }
    // Use the OPFS File as a bounded, seekable Blob. No full movie copy is
    // needed on the main thread. The fallback wraps the stored IDB value.
    return library.homeBlob(item.path, VIDEO_LIMIT);
  }});

  // Older records only needed an arrow in the text. A malformed legacy
  // track remains available to clear or replace, but must not block the
  // movie or invalidate unrelated records. Validate the selected track once.
  let checkedTrack;
  function invalidTrack(state, id) {
    const text = state.subtitles[id];
    if (!player.captions || text === undefined) {
      checkedTrack = null;
      return false;
    }
    if (checkedTrack?.text !== text) {
      try {
        player.checkedCaptions(text);
        checkedTrack = {text, invalid:false};
      } catch {
        checkedTrack = {text, invalid:true};
      }
    }
    return checkedTrack.invalid;
  }

  async function consumePlayback(previous) {
    const sample = player.take();
    if (!sample || sample.id !== previous.current) return previous;
    const next = {...previous, receipt:null, status:sample.status,
      positions:{...previous.positions, [sample.id]:sample.position}};
    if (sample.save) {
      try {
        await library.store(indexes.video, player.active ? {...next, status:"Paused"} : next,
          MEDIA_LIMITS[indexes.video]);
      } catch {
        next.status = "Could not save the viewing position. Check the browser’s storage.";
      }
    }
    return next;
  }

  async function checkpointVideo() {
    player.checkpoint();
    videos = await consumePlayback(videos);
  }

  // One ephemeral preview. Do not serialize it into the application index.
  let cachedPreview;
  async function readImage(item) {
    const bytes = await library.readHome(item.path, IMAGE_LIMIT);
    if (bytes.byteLength > IMAGE_LIMIT || (await digest(bytes)).slice(0, 16) !== item.id) {
      throw new Error("Image changed since import. Remove the entry and import it again.");
    }
    return bytes;
  }
  async function previewImage(item, source) {
    const key = JSON.stringify([item.id, item.edits]);
    if (cachedPreview?.key !== key) {
      const png = await renderImage(source ?? await readImage(item), item.edits, "preview");
      cachedPreview = {key, uri:await previewUri(png)};
    }
    return cachedPreview.uri;
  }
  async function chooseFile(path, extensions, limit) {
    if (!(await library.scanHome(extensions, limit)).includes(path)) {
      throw new Error("Choose an available file in Home");
    }
  }

  // Only the standalone site owns recovery of its installed generation.
  // A stopped VM retains its surface namespace until a full reload.
  function stopped(index) {
    return Boolean(resources.open && vms[index]?.signal?.aborted);
  }
  function recoverStopped(error) {
    if (closed || !workspace || stopped(0) ||
        !vms.some((vm, index) => stopped(index) && vm.signal.reason === error)) return null;
    // Publish the live shell's pending mutations together with the corrected
    // projection. Never replay the user action or send it to a replacement VM.
    changeSection("control");
    return publish();
  }
  function companionFor(primary, layout = skin) {
    if (section !== "home") return null;
    if (workspace && primary === 4) return 2;
    if (layout !== "deck") return null;
    if (primary === 1) return 2;
    if (primary === 2) return 3;
    if (primary === 3) return 2;
    if (primary === 4) return 5;
    if (primary === 5) return 4;
    if (primary === 6) return 3;
    if (primary === 7) return 4;
    return 2;
  }

  function collectBatches(index, result) {
    changes[index].push(...result.batches);
    vms[index].revision = result.revision;
    vms[index].nodes = result.nodes;
  }
  function collect(index, result) {
    collectBatches(index, result);
    return result.reply ? JSON.parse(result.reply) : null;
  }
  async function message(index, message) {
    if (stopped(index)) throw vms[index].signal.reason;
    return collect(index, await vms[index].dispatch({message}));
  }
  const boardVmGenerations=new WeakMap();
  let boardGeneration=0, boardTransaction=0, boardQueue=Promise.resolve();
  function boardDocumentOperation(snapshot, change, renderKey, viewRequest, references=false) {
    const operation=async()=>{
      const vm=vms[2];
      if (!vm || stopped(2)) throw Error("Board unavailable");
      if (!boardVmGenerations.has(vm)) boardVmGenerations.set(vm,"web-board-"+(++boardGeneration));
      const generation=boardVmGenerations.get(vm), transaction=++boardTransaction, deadline=performance.now()+5000;
      const encoder=new TextEncoder();
      const bytes=text=>encoder.encode(text).length;
      const send=async value=>{
        if (closed || vms[2]!==vm || stopped(2) || performance.now()>deadline) throw Error("Board transaction expired");
        const reply=await message(2,{type:"board_document",value:{...value,generation,transaction,now:Math.floor(performance.now())}});
        if (closed || vms[2]!==vm || stopped(2) || performance.now()>deadline) throw Error("Board transaction expired");
        return reply;
      };
      const chunks=async text=>{
        let part="",size=0,offset=0;
        for (const character of text) {
          const length=bytes(character);
          if (size+length>16384) {const response=await send({op:"chunk",offset,text:part});offset+=size;if(response?.next!==offset)throw Error("Board chunk rejected");part="";size=0;}
          part+=character;size+=length;
        }
        if (part) {const response=await send({op:"chunk",offset,text:part});if(response?.next!==offset+size)throw Error("Board chunk rejected");}
      };
      const input=snapshot===undefined ? "" : JSON.stringify(snapshot);
      if (bytes(input)>524288) throw Error("Board exceeds its storage limit");
      const descriptor=snapshot===undefined ? "missing" : await digest(encoder.encode(input));
      await send({op:"begin",bytes:bytes(input),snapshot:descriptor});
      try {
        await chunks(input);await send({op:"finish"});
        let output;
        if (change) {const encoded=JSON.stringify(change);await send({op:"change",bytes:bytes(encoded)});await chunks(encoded);output=await send({op:"finish"});}
        else if (viewRequest) {const encoded=JSON.stringify(viewRequest);await send({op:"view",bytes:bytes(encoded)});await chunks(encoded);output=await send({op:"finish"});}
        else output=await send(references ? {op:"references"} : renderKey ? {op:"render_excerpt",key:renderKey} : {op:"read"});
        if (!Number.isSafeInteger(output?.bytes) || output.bytes<0 || output.bytes>524288 || output.snapshot!==descriptor) throw Error("Invalid Board output descriptor");
        let result="",offset=0;
        do {
          const chunk=await send({op:"pull",offset});
          if (typeof chunk?.text!=="string" || bytes(chunk.text)>16384 || chunk.snapshot!==descriptor || chunk.next!==offset+bytes(chunk.text) || chunk.next>output.bytes || (!chunk.done&&!chunk.text)) throw Error("Invalid Board output chunk");
          result+=chunk.text;offset=chunk.next;
          if(chunk.done)break;
        } while(true);
        if(offset!==output.bytes)throw Error("Incomplete Board output");
        await send({op:"complete"});return renderKey ? result : JSON.parse(result);
      } catch(error) {try{await send({op:"abort"});}catch{}throw error;}
    };
    const result=boardQueue.then(operation,operation);boardQueue=result.catch(()=>{});return result;
  }
  const stateMessage = value => ({type:"state", value:workspace ? {...value, theme} : value});
  const state = (index, value) => message(index, stateMessage(value));
  let readerSaveBusy = false;
  let opmlRemoval;
  function removableDirectory() {
    return !closed && canOpenOpml && !opmlUnavailable && !opmlPreview && !opmlTask &&
      !feedTask && !task && !readerSite?.busy && opmlSaved === opmlCatalog && opmlCatalog.entries.length &&
      vms[1]?.signal && !vms[1].signal.aborted && typeof vms[1].fitsMailbox === "function";
  }
  function currentOpmlRemoval(binding) {
    return !!binding && opmlRemoval === binding && removableDirectory() && binding.actor === vms[1] &&
      opmlCatalog === binding.catalog && JSON.stringify(opmlCatalog) === binding.exact;
  }
  function offerOpmlRemoval() {
    if (!canOpenOpml || opmlBusy) return;
    if (!removableDirectory()) opmlRemoval = undefined;
    else if (!currentOpmlRemoval(opmlRemoval)) {
      opmlRemoval = {actor:vms[1], catalog:opmlCatalog, exact:JSON.stringify(opmlCatalog), token:crypto.randomUUID()};
    }
    return opmlRemoval?.token;
  }
  function readerValue(openArticle, registration) {
    const saveBusy = Boolean(task);
    const value = {articles:Array.from(entries.values(), item => item.reader), trackProgress:true, progress};
    if (openArticle) value.openArticle = openArticle;
    if (feedSource) {
      const notice = feedSource === "override" ? "This session uses the specified feed. Saved articles are unchanged." :
        canOpenFeed ? "Choose one RSS or Atom file (up to 2 MiB). This computer processes it locally. This browser saves a copy of the articles." :
        boot.installation ? "Local feed selection is not granted to this installed package." :
        "Open a local Web Preview on this computer to choose files.";
      value.feed = {source:feedSource, revision:feedRevision, titleAnchor, canOpen:Boolean(canOpenFeed), saveBusy,
        pending:Boolean(feedTask || opmlTask || opmlBusy), status:feedStatus, notice,
        opml:{available:canOpenOpml, catalog:opmlCatalog, preview:opmlPreview, unavailable:opmlUnavailable, status:opmlStatus},
        ...registration};
    }
    return value;
  }
  async function updateReader(openArticle) {
    if (readerSite) await readerSite.sync();
    let value = readerValue(openArticle, readerSite?.project());
    // A large local source or OPML preview has priority. Keep the private
    // snapshot intact and offer it again when the entire state fits.
    if (value.feed?.resourceRecords && !vms[1].fitsMailbox({message:stateMessage(value)})) {
      value = readerValue(openArticle);
      value.feed.status = "Saved subscriptions do not fit alongside this source. Choose a smaller local feed.";
    }
    const removalToken = offerOpmlRemoval();
    if (value.feed && removalToken) {
      value.feed.opml.removalToken = removalToken;
      if (!vms[1].fitsMailbox({message:stateMessage(value)})) {
        delete value.feed.opml.removalToken;
        opmlRemoval = undefined;
      }
    }
    await state(1, value);
    readerSaveBusy = Boolean(task);
  }
  function bindReaderSite() {
    const site = resources.siteFeed, vm = vms[1];
    if (!site || !canOpenOpml || !resources.registerSiteFeed ||
        !vm.fitsMailbox || !library.compareAndStoreAuthorized) return;
    const key = "reader-site-feed.json";
    const signal = AbortSignal.any([vm.signal, site.signal]);
    site.signal.addEventListener("abort", () => {
      if (!closed && !stopped(1)) { readerSiteRetired = true; wake(); }
    }, {once:true});
    readerSite = resources.registerSiteFeed(site, {
      signal, wake,
      catalog:() => !closed && !opmlUnavailable && vms[1] === vm ? opmlSaved : undefined,
      directory:() => library.read(OPML_KEY, undefined, OPML_LIMIT),
      async reload() {
        opmlPreview = null;
        await restoreOpml();
        if (!opmlUnavailable) {
          opmlStatus = "Rechecked saved subscriptions. Review access again before refreshing.";
        }
      },
      restore:limit => library.read(key, undefined, limit),
      commit:(prior, next, limit, guard, condition) => library.compareAndStoreAuthorized(
        key, prior, next, limit, guard, {key:OPML_KEY, limit:OPML_LIMIT, condition}),
      async parse(text, cancellation) {
        const deadline = AbortSignal.any([cancellation, AbortSignal.timeout(6500)]);
        const records = await checkedArticles(await resources.parseFeed(text, deadline));
        return Array.from(records.values(), item => item.reader);
      },
      prepare(value) {
        const request = {type:"prepare_resource", value};
        if (signal.aborted || vms[1] !== vm || !vm.fitsMailbox({message:request})) return null;
        return message(1, request);
      },
      fits:registration => vm.fitsMailbox({message:stateMessage(readerValue(undefined, registration))}),
    });
  }
  async function readSelection(selection) {
    const {file, code} = await selection.result;
    if (!file) return {code};
    const signal = AbortSignal.timeout(6500);
    const source = await readBeforeDeadline(localFiles.readLocalFeed(file), signal);
    if (!source) return {code:"READER_TIMEOUT"};
    if (!source.ok) return {code:source.code};
    if (closed || selection !== feedTask) return {code:"CANCELLED"};
    let records;
    try {
      records = await resources.parseFeed(source.text, signal);
    } catch (error) {
      // Trusted parser adapters distinguish invalid input from service failure.
      if (error?.code === "INVALID_FILE") return {code:"INVALID_FILE"};
      if (error?.code === "READER_UNAVAILABLE") return {code:"READER_UNAVAILABLE"};
      if (error?.status === 400) return {code:"INVALID_FILE"};
      if (error?.status === 429) return {code:"READER_BUSY"};
      // Transport failures do not make the chosen, already decoded file invalid.
      if (signal.aborted || error?.name === "TimeoutError" || error?.status === 408 || error?.status === 504) {
        return {code:"READER_TIMEOUT"};
      }
      if (error?.name === "AbortError") return {code:"READER_CANCELLED"};
      if (error?.name === "TypeError" && error.message === "Failed to fetch") return {code:"READER_DISCONNECTED"};
      return {code:"READER_UNAVAILABLE"};
    }
    return {records:await checkedArticles(records)};
  }
  // The file chooser's timer ends before the browser reads the selected file.
  async function readBeforeDeadline(pending, signal) {
    let onTimeout;
    const timeout = new Promise(resolve => {
      onTimeout = () => resolve(null);
      signal.addEventListener("abort", onTimeout, {once:true});
    });
    try {
      return await Promise.race([pending, timeout]);
    } finally {
      signal.removeEventListener("abort", onTimeout);
    }
  }
  function selectFeed(gesture) {
    if (task || feedTask || opmlTask || opmlBusy || readerSite?.busy || !canOpenFeed) return;
    const selection = localFiles.chooseLocalFile(gesture);
    feedTask = selection;
    feedStatus = "";
    readSelection(selection).catch(() => ({code:"READER_UNAVAILABLE"})).then(outcome => {
      if (closed || selection !== feedTask) return;
      selection.outcome = outcome;
      wake();
    });
    return updateReader();
  }
  async function pollBookScan() {
    const scan = bookScan;
    if (!scan) return false;
    if (scan.actor !== vms[6] || stopped(6)) {
      bookScan = null;
      return false;
    }
    let chunk;
    try {
      if (closed || section !== "home" || (active !== 6 && companionFor(active) !== 6) || scan.snapshot !== books || unavailable.has("books.json") || books.current !== scan.id) {
        throw Error("book read cancelled");
      }
      const record = books.shelf.find(item => item.id === scan.id);
      chunk = {...bookReadChunk(record, scan.id, scan.revision, scan.offset, scan.within),
        id:scan.id, revision:scan.revision, token:scan.token, query:scan.query};
      if (new TextEncoder().encode(JSON.stringify(chunk)).length > 128 * 1024) throw Error("book response too large");
    } catch {
      chunk = {id:scan.id, revision:scan.revision, token:scan.token, query:scan.query, error:"book read unavailable"};
    }
    const accepted = await message(6, {type:"book_passages", value:chunk});
    if (closed || bookScan !== scan) return false;
    scan.offset = chunk.next;
    scan.within = chunk.nextWithin;
    if (accepted !== true || chunk.error || scan.offset >= chunk.total) bookScan = null;
    if (bookScan) requestAnimationFrame(() => { if (!closed && bookScan === scan) wake(); });
    return true;
  }
  function selectOpml(gesture) {
    if (feedTask || opmlTask || opmlBusy || !canOpenOpml) return;
    const selection=localFiles.chooseLocalFile(gesture,["opml"]);
    opmlTask=selection; opmlPreview=null; opmlStatus="Choose one local OPML file.";
    (async () => {
      await restoreOpml();
      if (opmlUnavailable) {selection.cancel();return {code:"DIRECTORY_UNAVAILABLE"};}
      const {file,code}=await selection.result;
      if (!file) return {code};
      if (!file.name.toLowerCase().endsWith(".opml") || file.size < 1 || file.size > (2 << 20)) throw Error("Invalid OPML file");
      const signal = AbortSignal.timeout(6500);
      const bytes = await readBeforeDeadline(file.arrayBuffer(), signal).catch(() => null);
      if (!bytes || bytes.byteLength !== file.size) return {code:signal.aborted ? "READER_TIMEOUT" : "IO_ERROR"};
      if (closed || selection !== opmlTask) return {code:"CANCELLED"};
      const text=new TextDecoder("utf-8",{fatal:true}).decode(bytes);
      const parsed=await resources.previewOpml(text,opmlCatalog,signal);
      if (!parsed || !Array.isArray(parsed.entries) || !Number.isSafeInteger(parsed.skipped)) throw Error("Invalid preview");
      return {preview:{...parsed,token:crypto.randomUUID()}};
    })().catch(error => ({code:error?.name === "TimeoutError" ? "READER_TIMEOUT" : "INVALID_FILE"})).then(outcome => {
      if (closed || selection !== opmlTask) return;
      selection.outcome=outcome; wake();
    });
    return updateReader();
  }
  async function applyOpml(request, gesture) {
    if (!canOpenOpml || task || feedTask || opmlTask || opmlBusy || readerSite?.busy) return;
    if (request.action === "open_opml") return selectOpml(gesture);
    // Only an in-flight removal needs its original binding during the busy view.
    if (request.action !== "remove_opml") opmlRemoval = undefined;
    opmlBusy=true;
    try {
      await updateReader();
    if (request.action === "cancel_opml") {opmlPreview=null;opmlStatus="Import cancelled. Subscriptions unchanged.";}
    else if (request.action === "remove_opml") {
      const binding = opmlRemoval, {token, index} = request;
      const current = () => opmlBusy && currentOpmlRemoval(binding);
      if (!current() || token !== binding.token || !Number.isSafeInteger(index) ||
          index < 0 || index >= binding.catalog.entries.length || Object.keys(request).length !== 3) {
        opmlStatus = "The selection changed. Choose a subscription again.";
      } else {
        // Rebuild from the displayed directory. The app never supplies a replacement list.
        const expected = JSON.parse(binding.exact);
        const next = {version:1, entries:expected.entries.filter((_, position) => position !== index)};
        try {
          await validateOpml(next);
          if (!current()) throw Error("Reader directory expired");
          await library.compareAndStore(OPML_KEY, expected, next, OPML_LIMIT, current);
          if (!current()) throw Error("Reader directory expired");
          opmlSaved = opmlCatalog = next;
          opmlStatus = "Subscription removed. Your current article is unchanged.";
        } catch {
          opmlUnavailable = true;
          opmlStatus = "Could not confirm removal. Preview again to recheck saved subscriptions.";
        } finally {
          if (opmlRemoval === binding) opmlRemoval = undefined;
        }
      }
    }
    else if (request.action === "confirm_opml") {
      try {
        if (opmlUnavailable || !opmlPreview || request.token !== opmlPreview.token) throw Error("Preview retired");
        await validateOpml(request.catalog);
        // As on native, the app may reorder or select a subset of new rows,
        // but the preview cannot remove or relabel a saved subscription.
        const includes = (rows, entry) => rows.some(row => row.url === entry.url
          && row.title === entry.title && row.folder === entry.folder);
        const proposed = request.catalog.entries, saved = opmlCatalog.entries;
        if (!saved.every(row => includes(proposed, row))
            || !proposed.every(row => includes(saved, row) || includes(opmlPreview.entries, row))) {
          throw Error("Subscriptions do not match the selected file");
        }
        await library.compareAndStore(OPML_KEY,opmlSaved,request.catalog,OPML_LIMIT);
        opmlSaved=opmlCatalog=JSON.parse(JSON.stringify(request.catalog)); opmlPreview=null;
        opmlStatus="Subscriptions saved. No feeds were fetched; your current article is unchanged.";
      } catch {opmlUnavailable=true;opmlStatus="Could not confirm the save. Preview again to recheck saved subscriptions before retrying.";}
    } else if (request.action === "export_opml") {
      let verified = false;
      try {
        if (opmlUnavailable) throw Error("Directory unavailable");
        const saved=await library.read(OPML_KEY,undefined,OPML_LIMIT);
        if (JSON.stringify(saved) !== JSON.stringify(opmlSaved)) throw Error("Directory changed");
        verified = true;
        const exported=await resources.exportOpml(opmlCatalog,request.name,AbortSignal.timeout(6500));
        if (typeof exported.text !== "string" || !Number.isSafeInteger(exported.count)) throw Error("Invalid export");
        await library.writeHome(request.name,new TextEncoder().encode(exported.text).buffer);
        opmlStatus="Exported "+exported.count+" subscriptions. Open Files to find "+request.name+".";
      } catch {
        if (!verified) opmlUnavailable = true;
        opmlStatus = verified ? "Could not export. Choose a new .opml filename and check Files."
          : "Could not verify saved subscriptions. Preview again to recheck the directory.";
      }
    }
    } finally {opmlBusy=false;}
    return updateReader();
  }
  async function poll() {
    // A timer carries no gesture, capability grant or workspace action.
    // Collect local mutations once, in the same publication as other wakes.
    let timerChanged = false;
    for (const [index, vm] of timed) {
      if (closed || vms[index] !== vm || vm.signal.aborted) continue;
      const result = await vm.poll();
      if (closed) return null;
      if (!result || vms[index] !== vm || vm.signal.aborted) continue;
      collectBatches(index, result);
      if (result.batches.length) timerChanged = true;
    }
    // Several providers may complete under one coalesced Worker wake.
    const readerChanged = readerSite && !stopped(1) && (readerSiteRetired || await readerSite.poll());
    if (readerChanged) {
      readerSiteRetired = false;
      await updateReader();
    }
    // Any early publish below also carries this update. A later completion
    // gets its own wake and is left for the next poll.
    const sharingChanged = boardSharingChanged;
    boardSharingChanged = false;
    if (filesPreviewChanged) {
      filesPreviewChanged = false;
      return publish(skin, {filesPreviewOnly:true});
    }
    if (epubImport?.outcome) {
      await finishEpubImport(epubImport);
      return publish();
    }
    const bookChanged = await pollBookScan();
    if (opmlTask?.outcome) {
      const outcome=opmlTask.outcome; opmlTask=null;
      if (outcome.preview) {opmlPreview=outcome.preview;opmlStatus="Review the proposed subscriptions. Nothing has been imported or fetched.";}
      else opmlStatus = {
        DIRECTORY_UNAVAILABLE:"Saved subscriptions are unavailable. Restore the directory and retry.",
        CANCELLED:"Selection cancelled. Subscriptions unchanged.",
        DENIED:"Select Preview OPML file directly in the browser to allow file access.",
        BUSY:"Finish choosing the other file first.",
        TIMEOUT:"Selection timed out. Choose a file again.",
        READER_TIMEOUT:"OPML preview timed out. Choose a file again.",
        IO_ERROR:"Could not read that OPML file. Choose a file again.",
      }[outcome.code] ?? "Could not preview OPML. Choose a UTF-8 .opml file up to 2 MiB and retry.";
      await updateReader(); return publish();
    }
    const refreshApps = catalogChanged;
    catalogChanged = false;
    const videoChanged = playbackChanged || player.pending;
    playbackChanged = false;
    if (videoChanged) videos = await consumePlayback(videos);
    if (!feedTask?.outcome) return observe() || timerChanged || readerChanged || refreshApps || bookChanged || sharingChanged || (videoChanged && section === "home" && active === 7)
      ? publish() : null;
    const {records, code} = feedTask.outcome;
    if (records) {
      try {
        await library.store(READER_SOURCE, {version:1, records:[...records.values()]}, READER_LIMIT);
        entries = records;
        feedSource = "local";
        feedRevision++;
        if (!validProgress(progress)) progress = null;
        if (!entries.has(titleAnchor)) titleAnchor = null;
        feedStatus = "Local feed saved.";
      } catch {
        feedStatus = "Could not save the new feed. Check browser storage and try again.";
      }
    } else {
      feedStatus = {
        CANCELLED:"Selection cancelled.", TIMEOUT:"Selection timed out. Choose a file again.",
        DENIED:"Select Open feed directly in the browser to allow file access.",
        BUSY:"Finish choosing the other file first.", IO_ERROR:"Could not read that file.",
        TOO_LARGE:"Choose a feed up to 2 MiB.",
        READER_BUSY:"Reader is busy. Wait a moment and choose the file again.",
        READER_TIMEOUT:"Reader request timed out. Choose the file again.",
        READER_DISCONNECTED:"Reader connection failed. Check the connection and choose the file again.",
        READER_CANCELLED:"Reader request was cancelled. Choose the file again.",
        READER_UNAVAILABLE:"Reader service is temporarily unavailable. Choose the file again.",
      }[code] ?? "Could not load that file. Choose a UTF-8 RSS or Atom feed with 1–64 articles.";
    }
    feedTask = null;
    await updateReader();
    return publish();
  }
  async function loadShellBundle(targetApp) {
    if (shellBundleCache.has(targetApp)) return shellBundleCache.get(targetApp);
    const bundle = await resources.bundle(targetApp + suffix, AbortSignal.timeout(vms.length ? 3000 : 15000));
    if (bundle.installation !== boot.installation) throw Error("Mixed installation");
    if (JSON.parse(bundle.manifest).artifact_id !== targetApp + ":" + profile) {
      throw Error("Unexpected shell skin package");
    }
    shellBundleCache.set(targetApp, bundle);
    return bundle;
  }
  function observe() {
    const changed = importChanged;
    importChanged = false;
    if (changed) videoCatalog = null;
    if (!task || task.snapshot === snapshot) return changed;
    snapshot = task.snapshot;
    if (task.result) {
      receipt = task.result;
      lastTask = {id:task.activityId, revision:snapshot.revision, phase:receipt.status, bytes:receipt.bytes};
      if (activityWatch.selected === lastTask.id) {
        activityWatch.updated = true;
        if (section !== "activity") reminder?.remember(confirmedLocal.get(receipt));
      }
      task = null;
      status = receipt.status === "saved" ? "Saved. Open Files for the receipt." :
        receipt.status === "recovered" ? "Content verified. Original save unconfirmed." :
        receipt.status === "conflict" ? "Already exists. Existing file unchanged." :
        receipt.status === "cancelled" ? "Save cancelled" :
        receipt.status === "unknown" ? "Save result unknown. Check Files." : "Save failed";
      return true;
    }
    return showsSaves() || (section === "home" && (active === 3 || companionFor(active) === 3));
  }
  function failedProviders() {
    return Object.keys(indexes).filter(name => unavailable.has(indexes[name]));
  }
  function showsSaves() {
    return section === "activity" || (workspace && section === "home" && active === 4);
  }
  function activity() {
    // Files keeps the full receipt. Older rows live only in this session.
    if (!showsSaves()) return [];
    const older = olderSaves.slice(0, section === "home" ? 2 : 49);
    if (task) {
      // Use the observed frame. The writer can finish during other provider
      // reads, before observe() has published its actual receipt.
      const { revision, phase, totalBytes, preparedBytes } = snapshot;
      return [{id:task.activityId, revision, phase, bytes:totalBytes, prepared:preparedBytes}, ...older];
    }
    return lastTask ? [lastTask, ...older] : [];
  }
  function canFollowActivity(owner, events, request) {
    const event = events[0];
    const {id, revision} = request;
    if (owner !== 0 || !workspace || section !== "activity" || stopped(3) || events.length !== 1 ||
        event.phase !== "target" || event.origin_node_id != null || event.event_type !== "click" ||
        typeof id !== "string" || event.public_id !== "activity-follow-" + id ||
        !Number.isSafeInteger(revision) || Object.keys(request).length !== 3) return false;
    const row = activity().find(item => item.id === id);
    if (!row || row.revision !== revision || (task?.activityId === id && task.snapshot !== snapshot)) {
      activityWatch.error = true;
      return false;
    }
    return activityWatch.selected !== id;
  }
  function followActivity(owner, events, request) {
    if (!canFollowActivity(owner, events, request)) return false;
    const {id} = request;
    // A terminal selection is already seen, except for an explicitly
    // requested reminder of a completion missed on this same page.
    reminder?.discard();
    activityWatch = {selected:id, updated:activityWatch.review === id, error:false};
    return true;
  }
  function confirmActivityPaint(packet, projected) {
    const shown = projected.activityWatch;
    if (shown.review || shown.error || !shown.selected ||
        lastTask?.id !== shown.selected || lastTask.phase !== "saved" || task ||
        !reminder || typeof resources.whenPainted !== "function") return;
    const tag = confirmedLocal.get(receipt);
    if (!reminder.owns(tag)) return;
    // The status can be visible while the selected row is on another page.
    // Request one frame check only when the row itself enters the Shell.
    const row = "activity-follow-" + shown.selected;
    if (!packet.surfaces[0].some(batch => batch.some(op =>
      op[0] === "attr" && op[2] === "id" && op[3] === row))) return;
    const watch = activityWatch;
    const targets = [{id:"activity-watch-update"}, {id:row, withParent:true}];
    resources.whenPainted(packet, "workspace-activity", targets, () => {
      if (!closed && section === "activity" && revision === projected.revision &&
          watch === activityWatch && watch.updated && !watch.error && !stopped(3) &&
          confirmedLocal.get(receipt) === tag && reminder.owns(tag)) reminder.discard();
    });
  }
  function projection(mounted, shell, shellManifest, shellVm) {
    const access=builtinAccess?.projection(shellVm);
    if (access) {
      access.links=access.links.filter(link => link.capability !== "collect");
      if (boardEditing) access.links.push(boardEditing.projection(shellVm));
    }
    const apps = vms.map((vm, index) => {
      const manifest = index === 0 ? shellManifest : manifests[index];
      return {
        name:index === 0 ? shell : NAMES[index],
        bundled:profile === "release" && Boolean(resources.open) && !boot.installation &&
          manifest.build_profile === "release" && manifest.artifact_format === "source_js",
        version:Number.isSafeInteger(manifest.version) ? manifest.version : 0,
        codeRevision:manifest.code_revision, running:!stopped(index), visible:index === 0 || mounted.includes(index),
      };
    });
    return {
      section, platform:"web", theme, prefsError, revision:revision + 1,
      access,
      managerAvailable:Boolean(packageReview), installed:packageReview?.installed ?? [],
      catalogIncomplete:packageReview?.incomplete ?? false, controlAvailable:boot.controlAvailable === true,
      engine:vms[0].initial.engine, apps, tasks:activity(),
      activityWatch:section === "activity" && !stopped(3) ? {...activityWatch} : null,
      latestSave:section === "activity" && !task && receipt
        ? {status:receipt.status, bytes:receipt.bytes} : null,
    };
  }
  function homePayload(layout) {
    const primary = workspace && active === 4;
    return {placements:home.placements, next_id:home.next_id, status:status.startsWith("Home") ? status : homeNotice,
      primary, visit:String(lastFrameWithoutHome), ...(primary ? {skin:layout, recent} : {}),
      unavailable:[], disabled:[], failed:failedProviders(),
      notice:homeNotice, providers:["news","files"]};
  }
  async function imagePayload() {
    if (unavailable.has("images.json")) return {...images, available:[]};
    const chosen = images.items.find(item => item.id === images.selected);
    let preview = null;
    let status = images.status;
    if (chosen) {
      try {
        preview = await previewImage(chosen);
      } catch (error) {
        status = error?.name === "Error" ? "Preview unavailable · " + error.message : "Preview unavailable";
      }
    } else {
      cachedPreview = undefined;
    }
    let available;
    try {
      available = await library.scanHome(IMAGE_EXT, IMAGE_LIMIT);
    } catch (error) {
      // A revoked destination may also block enumeration of import candidates.
      if (error?.name !== "NotAllowedError" && error?.name !== "SecurityError") throw error;
      available = [];
      status = images.receipt?.status === "unknown" ? unconfirmed : "Check access to images in Home.";
    }
    const sharing = imageSharing?.projection();
    if (sharing?.outcome === "sent") status = "Image shared with Board.";
    else if (sharing?.outcome === "cancelled") status = "Image was not shared.";
    else if (sharing?.outcome === "unconfirmed") status = "Image share could not be confirmed. Check Board.";
    return {
      items:images.items.map(item => ({
        id:item.id, name:item.name, meta:item.meta, edits:item.edits,
        preview:item === chosen ? preview : null,
        favorite:item.favorite, hidden:item.hidden, tags:item.tags, collections:item.collections ?? [],
        labels:[item.favorite && "Favorite", item.hidden && "Hidden",
          ...(item.collections ?? []).map(name => "Collection · " + name),
          ...item.tags.map(t => "Tag · " + t)].filter(Boolean).join("    "),
      })),
      available, canOrganizeCollections:true,
      selected:images.selected, status, receipt:images.receipt,
      imageSharing:sharing,
    };
  }
  function bookPayload(books) {
    const record = books.shelf.find(book => book.id === books.current);
    let current = null;
    if (record) {
      const position = Math.min(books.positions[record.id] || 0, record.passages.length - 1);
      const marks = books.bookmarks[record.id] || [];
      current = {
        id:record.id, revision:record.context, title:record.title, author:record.author || "", chapter:chapterAt(record, position),
        position, passages:record.passages.length, text:record.passages[position] || "",
        bookmarks:marks, annotation:books.annotations?.[record.context]?.[position] ??
          (books.annotations?.[record.id]?.[position] ? {legacyContextUnavailable:true} : null),
        annotationLegacy:!books.annotations?.[record.context]?.[position] && Boolean(books.annotations?.[record.id]?.[position]),
      };
    }
    return {
      shelf:books.shelf.map(book => ({id:book.id, context:book.context, name:book.name, title:book.title, author:book.author || "", revision:book.revision, passages:book.passages.length})),
      available:[], importFormats:BOOK_IMPORT_EXT, current, excerpts:books.excerpts.map((e, index) => ({
        ...e, index, matchesCurrent:record?.context === e.revision ? record.passages[e.passage - 1] === e.text : null,
      })),
      status:books.status, receipt:books.receipt,
    };
  }
  const bookCopyLimit = BOOK_INDEX_LIMIT + 128; // JSON envelope with version and SHA-256.
  const bookLock = task => navigator.locks ? navigator.locks.request(library.lock + "/books", task) : task();
  const bookDigest = value => digest(new TextEncoder().encode(JSON.stringify(value)));
  // Host edits replace the shelf snapshot. Typing in a field or receiving
  // another search chunk does not change it. Never cache storage reads,
  // recovery checks, Home candidates or the result of mailbox admission.
  const shelfProjections = new WeakMap();
  async function checkedBooks(value, projections) {
    let payload = projections?.get(value);
    if (!payload) {
      if (!validMediaIndex(indexes.books, value)) return null;
      payload = bookPayload(value);
      projections?.set(value, payload);
    }
    let supported = [], epubs = [];
    try {
      const files = library.scanHome(BOOK_IMPORT_EXT, BOOK_LIMIT);
      // A live view can enumerate names while checking ordinary import
      // sizes. Join both reads and preserve the original failure priority.
      // Recovery and checkpoint admission keep their ordered checks.
      if (projections) {
        const [sizes, names] = await Promise.allSettled([files, epubCandidates()]);
        if (sizes.status === "rejected") throw sizes.reason;
        supported = sizes.value;
        if (names.status === "rejected") throw names.reason;
        epubs = names.value;
      } else {
        supported = await files;
        epubs = await epubCandidates();
      }
    } catch (error) {
      // A denied Home candidate must not block an already validated private shelf.
      if (!["NotAllowedError", "SecurityError", "NotReadableError"].includes(error?.name)) throw error;
    }
    function project(available) {
      const state = {...payload, available};
      // Optional fields below belong to this publication's mailbox budget.
      if (state.current) state.current = {...state.current};
      if (recentImport && available.includes(recentImport)) state.recentImport = recentImport;
      return vms[6].fitsMailbox({message:stateMessage(state)}) ? state : null;
    }
    // Name-only candidates get their own scan allowance and cannot displace importable files.
    const full = (epubs.length ? project([...supported, ...epubs].sort()) : null) ?? project(supported);
    return !full && projections && supported.length ? project([]) : full;
  }
  // Read before committing the main index. If a different session changes
  // either file, do not replace its recovery copy with our older selection.
  async function captureBookCopy() {
    const key = "books.previous.json";
    try { return {key, expected:await library.read(key, undefined, bookCopyLimit)}; }
    catch { return null; }
  }
  async function updateBookCopy(checkpoint, index, guard, prepared) {
    if (!guard()) return;
    try {
      if (!checkpoint || (!prepared && !await checkedBooks(index))) throw Error("Recovery copy unavailable");
      const copy = prepared ?? {version:1, sha256:await bookDigest(index), index};
      await library.compareAndStoreAuthorized(checkpoint.key, checkpoint.expected, copy, bookCopyLimit, guard, {
        key:indexes.books, limit:BOOK_INDEX_LIMIT,
        condition:current => JSON.stringify(current) === JSON.stringify(index),
      });
    } catch {
      // Keep both the committed object and any independent export outcome.
      if (guard() && bookNotice === undefined) {
        bookNotice = (index.receipt ? index.status + " " : "") + "Books saved. Could not update the recovery copy.";
      }
    }
  }
  async function previousBooks() {
    try {
      const copy = await library.read("books.previous.json", null, bookCopyLimit);
      if (copy?.version === 1 && typeof copy.sha256 === "string" &&
          await bookDigest(copy.index) === copy.sha256 && await checkedBooks(copy.index)) return copy;
    } catch {
      // A failed read must not authorize replacing the original.
    }
    return null;
  }
  let offeredBooks, recoveryError = "";
  let excerptKeys = [], excerptRemoval;
  // A newly saved copy can have the same key at the same position. Keep
  // confirmation local to one live projection of the private index.
  function offerExcerptRemoval(payload) {
    if (!payload.excerpts.length || epubImport || !mediaSnapshots.get(indexes.books) ||
        shelfProjections.get(books)?.excerpts !== payload.excerpts) {
      excerptRemoval = undefined;
      return;
    }
    const snapshot = books, actor = vms[6];
    if (excerptRemoval?.snapshot !== snapshot || excerptRemoval.actor !== actor) {
      const saved = mediaSnapshots.get(indexes.books);
      excerptRemoval = {snapshot, actor, epoch:crypto.randomUUID(),
        current:() => !closed && !stopped(6) && booksVisible() && !epubImport && !unavailable.has(indexes.books) &&
          books === snapshot && vms[6] === actor && mediaSnapshots.get(indexes.books) === saved};
    }
    return {epoch:excerptRemoval.epoch};
  }
  const fitsBooks = state => vms[6].fitsMailbox({message:stateMessage(state)});
  function oversizedBookView(shelf) {
    // A presentation limit is not evidence of a damaged index. Keep the
    // shelf navigable when a single open publication does not fit.
    const status = "This view is too large to display. Your saved library is unchanged.";
    const list = {shelf, status};
    if (fitsBooks(list)) return list;
    const notice = {shelf:[], status};
    if (fitsBooks(notice)) return notice;
    throw Error("Books mailbox cannot receive a status message");
  }
  function readBookView() {
    return Promise.allSettled([
      checkedBooks(books, shelfProjections), library.read("books.view.json", undefined, 4096),
    ]);
  }
  async function bookStatePayload(reads) {
    epubOffers = new Map();
    if (!unavailable.has(indexes.books)) {
      // Home and the opaque view preference are independent reads. A
      // transient settings failure must not hide a healthy publication.
      const [listing, preferences] = await (reads ?? readBookView());
      if (listing.status === "rejected") throw listing.reason;
      const payload = listing.value;
      if (payload) {
        const previousKeys = excerptKeys, nextKeys = [];
        const excerpts = await Promise.all(payload.excerpts.map(async (excerpt, index) => {
          const {title, chapter, passage, revision, text} = excerpt;
          const cached = previousKeys[index];
          if (cached && cached.title === title && cached.chapter === chapter &&
              cached.passage === passage && cached.revision === revision && cached.text === text) {
            nextKeys[index] = cached;
            return {...excerpt, key:cached.key};
          }
          const key = await digest(new TextEncoder().encode(JSON.stringify({title, chapter, passage, revision, text})));
          nextKeys[index] = {title, chapter, passage, revision, text, key};
          return {...excerpt, key};
        }));
        if (excerptKeys === previousKeys) excerptKeys = nextKeys;
        const state = {...payload, excerpts, status:bookNotice ?? payload.status, epubImportBusy:Boolean(epubImport),
          excerptRemoval:offerExcerptRemoval(payload),
          canCollect:builtinAccess?.allowed("books_collect") === true,
          ...(builtinAccess ? {sharingSetup:{sharing:builtinAccess.allowed("books_collect") ? "allowed" : "review", status:"Review Books to Board in Apps. Only selected excerpts are shared."}} : {})};
        // Try one complete projection before sizing individual additions.
        // Each mailbox check serializes the entire message, even for a keystroke.
        const current = state.current;
        const starts = books.shelf.find(item => item.id === books.current)?.chapters?.map(pair => pair[0]);
        const value = preferences.status === "fulfilled" ? preferences.value : null;
        const viewPreferences = value === undefined || typeof value === "string"
          ? {version:1, value:value ?? null} : undefined;
        let offers, epubVersions;
        if (epubRead && !stopped(6)) {
          const candidates = await Promise.all(payload.available.filter(path => supportedImport(path, ["epub"]))
            .map(async path => [path, await library.homeVersion(path).catch(() => undefined)]));
          offers = candidates.filter(([, value]) => value && value.bytes <= BOOK_LIMIT);
          epubVersions = Object.fromEntries(offers.map(([path, value]) => [path, value.version]));
        }
        let annotationWindow;
        if (current?.revision && books.annotations && Object.hasOwn(books.annotations, current.revision)) {
          const slots = books.annotations[current.revision];
          let previous = null, next = null;
          for (const key in slots) {
            if (!Object.hasOwn(slots, key)) continue;
            const page = Number(key);
            if (!Number.isSafeInteger(page) || page < 0 || page >= current.passages) continue;
            if (page < current.position && (previous === null || page > previous)) previous = page;
            if (page > current.position && (next === null || page < next)) next = page;
          }
          if (previous !== null || next !== null) annotationWindow = {previous, next};
        }
        const complete = {...state, viewPreferences, epubVersions,
          current:current && {...current, chapterStarts:starts, annotationWindow}};
        if (fitsBooks(complete)) {
          if (offers) epubOffers = new Map(offers);
          return complete;
        }
        // Import suggestions and derived sharing keys must not crowd out
        // a saved passage, its receipts or the user's draft. Never offer
        // an EPUB version without its filename, or share keyless quotations.
        if (!fitsBooks(state)) {
          state.available = [];
          delete state.recentImport;
          offers = undefined;
          // A removal offer must never displace existing Board actions.
          if (state.excerptRemoval && !fitsBooks(state)) {
            delete state.excerptRemoval;
            excerptRemoval = undefined;
          }
          if (!fitsBooks(state)) {
            state.excerpts = excerpts.map(({key, ...excerpt}) => excerpt);
            if (state.sharingSetup) delete state.sharingSetup.status;
            if (!fitsBooks(state)) return oversizedBookView(state.shelf);
          }
        }
        // Preserve the original priority when only some additions fit.
        if (starts && current && fitsBooks({...state, current:{...current, chapterStarts:starts}})) current.chapterStarts = starts;
        if (viewPreferences && fitsBooks({...state, viewPreferences})) state.viewPreferences = viewPreferences;
        if (offers && fitsBooks({...state, epubVersions})) {
          state.epubVersions = epubVersions;
          epubOffers = new Map(offers);
        }
        if (annotationWindow && fitsBooks({...state, current:{...current, annotationWindow}})) current.annotationWindow = annotationWindow;
        return state;
      }
      excerptRemoval = undefined;
      // checkedBooks stores only structurally valid snapshots.
      const valid = shelfProjections.get(books);
      if (valid) return oversizedBookView(valid.shelf);
      unavailable.add(indexes.books);
    }
    status = "Books needs attention.";
    offeredBooks = (await previousBooks())?.sha256;
    return {shelf:[], available:[], current:null, recovery:{
      available:Boolean(offeredBooks), error:recoveryError,
    }};
  }
  async function restoreBooks() {
    try {
      await bookLock(async () => {
        const copy = await previousBooks();
        if (!copy || copy.sha256 !== offeredBooks) throw Error("Books copy changed");
        let current;
        try {
          current = await library.read(indexes.books, undefined, BOOK_INDEX_LIMIT);
        } catch (error) {
          if (!(error instanceof SyntaxError)) throw error;
        }
        // A valid shelf can exceed this view's mailbox or Home listing budget.
        // A stale recovery offer must never replace it with an older copy.
        if (validMediaIndex(indexes.books, current)) throw Error("Books already repaired");
        // Restoring a quotation must never reauthorize a pending deletion
        // of its identical predecessor in another tab.
        const restored = copy.index.excerpts.length ? {...copy.index, indexRevision:crypto.randomUUID()} : copy.index;
        if (new TextEncoder().encode(JSON.stringify(restored)).byteLength > BOOK_INDEX_LIMIT) {
          throw Error("Recovered Books index would exceed its size limit");
        }
        await library[archiveBooks]();
        await library.store(indexes.books, restored, BOOK_INDEX_LIMIT);
        mediaSnapshots.set(indexes.books, structuredClone(restored));
        books = restored;
        unavailable.delete(indexes.books);
        offeredBooks = undefined;
        recoveryError = "";
        status = "Books restored. The damaged index was kept.";
      });
    } catch {
      recoveryError = "Could not restore Books. Retry Books to check the index again.";
    }
  }
  async function videoPayload() {
    if (unavailable.has("videos.json")) return {...videos, available:[], position:0, playback:"unsupported"};
    const current = videos.current;
    // A playback update should not re-read the entire IndexedDB library.
    // Refresh when returning from Files, and validate each selected file.
    videoCatalog ??= {
      available:await library.scanHome(VIDEO_EXTENSIONS, VIDEO_LIMIT),
      subtitle_files:player.captions ? await library.scanHome(CAPTION_EXTENSIONS, CAPTION_LIMIT) : [],
    };
    return {
      playlist:videos.playlist.map(item => ({id:item.id, name:item.name, title:item.title})),
      ...videoCatalog, current, position:videos.positions[current] || 0, ...player.state,
      playback:player.supported ? "browser" : "unsupported", surface:player.supported,
      subtitle_capable:player.captions,
      ...(player.captions ? {subtitle_hidden:Boolean(current && player.subtitlesHidden(current))} : {}),
      subtitle_loaded:Boolean(current && Object.hasOwn(videos.subtitles, current)),
      subtitle_invalid:invalidTrack(videos, current), status:videos.status, receipt:videos.receipt,
    };
  }
  async function providerPayload(index, layout, filesPreviewOnly, bookReads) {
    if (index === 2) {
      if (boardUnavailable) return {items:[], unavailable:true};
      if (boardPagingVm !== vms[2]) {
        const vm=vms[2];
        boardPagingVm=vm;boardPaging=false;boardView=undefined;
        try {const protocol=await message(2,{type:"board_list_protocol"});if(vms[2]===vm)boardPaging=protocol?.version===1;}
        catch { /* Earlier genuine Board artifacts keep their bounded legacy display. */ }
      }
      if (boardPaging) {
        try {
          const context=await boardPageContext();
          if(context.articles.length<=64) {
            const view=await boardPage({kind:"refresh",...(boardFocus ? {focus:boardFocus} : {})},context);boardFocus=undefined;
            const payload={items:view.items,view,excerpt:boardExcerpt};
            const articleEdit=boardEditing?.payload();
            const editing=articleEdit && {...payload,articleEdit};
            return editing && vms[2].fitsMailbox({message:stateMessage(editing)}) ? editing : payload;
          }
        } catch {return {items:[],unavailable:true,displayError:"Could not display this collection. Saved entries are unchanged. Check the current Board release."};}
      }
      boardView=undefined;
      const items=boardEntries.map(entry=>entry.kind==="article" ? {id:entry.id,kind:"article",canRead:entries.has(entry.id),canSave:builtinAccess ? builtinAccess.allowed("save") : undefined,title:entries.get(entry.id)?.reader.title ?? "Article unavailable"}
        : {id:"excerpt:"+entry.id,kind:"excerpt",canRead:true,canSave:builtinAccess?.allowed("save")===true,title:entry.snapshot.title.slice(0,512),chapter:entry.snapshot.chapter.slice(0,256),passage:entry.snapshot.passage,metadataTruncated:entry.snapshot.title.length>512 || entry.snapshot.chapter.length>256});
      const payload={items,excerpt:boardExcerpt};
      if (resources.open && !vms[2].fitsMailbox({message:stateMessage(payload)})) return {items:[],displayError:"This collection is too large to display. Saved entries remain unchanged."};
      return payload;
    }
    if (index === 3) {
      const data = {files:[], picker:picker?.displayTitle ?? picker?.title, task:snapshot, receipt, backend:library.backend,
        // A Board excerpt has a separate local filename. Never offer an
        // article upload or a previous receipt check while choosing it.
        ...remote?.project(picker?.sourceRecord ? null : picker, picker ? null : receipt, task || importTask),
        canImportFiles:!importTask && !task && !picker, canOpenHome:false,
        importCancelId:importTask?.cancelId, importStatus};
      if (filesPreviewOnly && filesFrame) data.files = filesFrame.files;
      else {
        try {
          const names = fileManagerNames(await library.list(), importExtensions);
          if (names) data.files = names;
          else data.listError = "The file list is too large to display. Your files are still saved.";
        } catch { data.listError = "Could not list library files. Try opening Files again."; }
        // Preview publication must not re-read IndexedDB values for sizes.
        filesStorage = undefined;
        filesStorageError = undefined;
        try { filesStorage = await library.stats(false); }
        catch { filesStorageError = "Storage summary unavailable."; }
      }
      data.storage = filesStorage;
      data.storageError = filesStorageError;
      if (filesRead && !data.listError && !task && !picker && !importTask) {
        if (!filesFrame || filesFrame.files.length !== data.files.length ||
            data.files.some((file, i) => file !== filesFrame.files[i])) {
          clearFilesPreview();
          filesFrame = {epoch:crypto.randomUUID(), files:data.files};
        }
        if (liveFilesBoard() && !filesOperation) {
          try { filesPolicy = fileSharePolicy(await library.read(FILE_SHARE_POLICY, undefined, FILE_SHARE_POLICY_LIMIT)); }
          catch { filesPolicy = undefined; }
        }
        await refreshSharedReceipt();
        const shared = sharedTextReceipt();
        const result = filesShareReceipt?.status === "received" && !shared ? undefined : filesShareReceipt;
        const sharing = liveFilesBoard() && filesPolicy && {generation:filesPolicy.generation,
          blocked:filesPolicy.blocked, selection:filesPolicy.blocked ? undefined : filesPreviewPin?.selection,
          shared:shared?.endpoints.openShared ? shared.id : undefined, receipt:result,
          // Older Files releases read only status. Both versions use the
          // app's own rendering of the result from the committed operation.
          status:result ? resources.filesBoardMessage(result) : filesPolicyStatus};
        const projected = {...data, filePreviewEpoch:filesFrame.epoch, filePreview:filesPreview,
          filePreviewStatus:filesPreviewStatus, fileSharing:sharing || undefined};
        if (filesDownloadAvailable()) {
          if (data.files.some(bookMarkdown)) projected.fileMarkdownPreview = true;
          if (data.files.some(imagePng)) projected.filePngPreview = true;
          if (filesOperation?.cancelId) projected.filePreviewCancelId = filesOperation.cancelId;
        }
        if (currentFilesDownload(filesDownload) && filesVisible(layout)) {
          const offered = {...projected, fileDownload:filesDownload.selection};
          if (filesDownloadStatus) {
            const notified = {...offered, filePreviewStatus:filesDownloadStatus};
            if (vms[3].fitsMailbox({message:stateMessage(notified)})) return notified;
          }
          if (vms[3].fitsMailbox({message:stateMessage(offered)})) return offered;
        }
        if (vms[3].fitsMailbox({message:stateMessage(projected)})) return projected;
        if (filesPreview) {
          const bounded = {...data, filePreviewEpoch:filesFrame.epoch, filePreviewStatus:"This preview exceeds the display limit."};
          if (vms[3].fitsMailbox({message:stateMessage(bounded)})) return bounded;
        }
      } else if (filesFrame) {
        clearFilesPreview();
        filesFrame = undefined;
      }
      return data;
    }
    if (index === 4) return homePayload(layout);
    if (index === 6) return bookStatePayload(bookReads);
    const media = index === 5 ? await imagePayload() : index === 7 ? await videoPayload() : null;
    // A verified copy is a hint only within this provider's own scan.
    if (recentImport && media && (media.available.includes(recentImport) ||
        (index === 7 && "subtitle_capable" in media && media.subtitle_capable === true &&
         "subtitle_files" in media && Array.isArray(media.subtitle_files) &&
         media.subtitle_files.includes(recentImport)))) media.recentImport = recentImport;
    return media;
  }
  async function saveHome(next) {
    if (!validHome(next)) throw Error("Invalid Home layout");
    try {
      if (!homeNotice && validHome(home)) await library.store("home.previous.json", home);
      await library.store("home.json", next);
    } catch {
      // Do not reject the shared dispatch queue. Keep the displayed projection
      // and recovery notice until a write is confirmed; later input may retry.
      status = "Home · Could not confirm layout save. The displayed layout is unchanged. Retry when storage is available.";
      return false;
    }
    home = next;
    homeNotice = "";
    return true;
  }
  // A Worker may exit after replying while a sibling, bundle read or
  // replacement VM is still pending. No retired provider can join this boot.
  function checkDeckBoot() {
    resources.providerSignal?.()?.throwIfAborted();
    for (const vm of vms) vm.signal?.throwIfAborted();
  }
  // The optional shell and every mounted provider have delivered their
  // first state. Only Rune can identify a missing or occupied layout slot.
  async function restoreDeck(packet, mounted, value) {
    const deck = vms[0];
    checkDeckBoot();
    try {
      validate([packet], true);
      return;
    } catch (error) {
      if (error !== "invalid candidate scene: missing surface slot" &&
          error !== "invalid candidate scene: surface slot is occupied" &&
          error !== "invalid candidate scene: missing shell root") throw error;
    }
    checkDeckBoot();
    const bundle = await loadShellBundle("shell");
    const manifest = JSON.parse(bundle.manifest);
    if (manifest.artifact_id !== "shell:" + profile || (builtinAccess && !builtinIdentity("shell", bundle))) {
      throw Error("Unexpected standard Shell package");
    }
    // Both shells support two slots. Keep the user's layout and the exact
    // batches already produced by each provider. This is still preparation,
    // so the active workspace and persistent preference have not changed.
    checkDeckBoot();
    deck.close();
    const standard = await open(bundle);
    vms[0] = standard;
    checkDeckBoot();
    if (Boolean(hasButton(standard, "nav-apps")) !== workspace) throw Error("Incompatible workspace skin");
    currentShell = "shell";
    manifests[0] = manifest;
    builtinBundles[0] = bundle;
    changes[0].length = 0;
    collect(0, standard.initial);
    const notice = "Split layout opened in the standard Shell.";
    status = status === "Ready" ? notice : status + " · " + notice;
    value.status = status;
    if (workspace) value.workspace = projection(mounted, currentShell, manifest, standard);
    await state(0, value);
    checkDeckBoot();
    packet.surfaces[0] = [...changes[0]];
    validate([packet], true);
  }

  // A Files-local review click changes the app's own scene. Re-sending the
  // identical picker state would replace its confirmation before it can be
  // used. A new request, a grant change or a remount must still invalidate it.
  let lastOfferFrame = null;
  // A controlled editor sends its own value and inputEpoch. An opted-in
  // Books VM does not need an identical second state round trip for that
  // edit. Keep every provider read, access check and Shell publication.
  async function publish(layout = skin, {resetLayout = false, filesPreviewOnly = false, bookEdit, boardFileFocus,
    initialDeck = false} = {}) {
    const draftEcho = vms[6]?.bookDraftEcho;
    const priorBookFrame = draftEcho?.frame;
    if (draftEcho) draftEcho.frame = null;
    const changed = observe();
    if (!VALID_SKINS.has(layout)) throw Error("Unknown shell layout");
    const shellOnly = section !== "home";
    if (!shellOnly && stopped(active)) throw vms[active].signal.reason;
    const companion = companionFor(active, layout);
    const aux = stopped(companion) ? null : companion;
    const mounted = shellOnly ? [] : aux && aux !== active ? [active, aux] : [active];
    if (!mounted.includes(2) || boardFileFocus || !liveBoardCopies()) retireRemoval();
    if (!mounted.includes(2) && openBoardSnapshot) openBoardSnapshot.token = undefined;
    if (boardEditing) {
      if (!mounted.includes(2)) boardEditing.retire();
      if (section !== "apps") boardEditing.cancel();
      if (mounted.includes(2) || section === "apps") await boardEditing.refresh();
    }
    // Reader may return while Files is saving, or stay open through the completion wake.
    if (mounted.includes(1) && feedSource && readerSaveBusy !== Boolean(task)) await updateReader();
    if (!mounted.includes(7)) {
      videoCatalog = null;
      player.stop();
      if (player.pending) videos = await consumePlayback(videos);
    }
    const mounts = shellOnly ? [] : [{slot:"app-surface", surface:active}];
    if (mounted.length === 2) mounts.push({slot:"aux-surface", surface:aux});
    if (!mounted.includes(3) && filesFrame) {
      clearFilesPreview();
      filesFrame = undefined;
    }
    if (!imagesVisible()) imageSharing?.invalidate();
    const previousDownload = filesDownload;
    const bookReads = !changed && bookEdit && bookEdit.frame === priorBookFrame &&
      priorBookFrame.snapshot === books && mounted.length === 1 && !epubImport && !bookScan
      ? bookEdit.reads : undefined;
    const providerStates = await Promise.all(mounted.map(async index => {
      let payload = await providerPayload(index, layout, filesPreviewOnly, bookReads);
      if (index !== 2) return payload;
      if (liveBoardCopies()) {
        try {
          let previous;
          if (!filesOperation) {
            previous = await library.read(BOARD_FILE_SNAPSHOTS, undefined, BOARD_FILE_LIMIT);
            if (!liveBoardCopies()) return payload;
            boardSnapshotRows = resources.readBoardFiles(previous);
          }
          const withSnapshots = {...payload, fileSnapshots:boardSnapshotRows, ...removalProjection(previous)};
          // Reserve space for the shortcut before sizing the other Board
          // items. Only the final dispatch can authorize this selection.
          if (boardFileFocus) withSnapshots.fileSnapshotFocus = boardFileFocus.id;
          if (!vms[2].fitsMailbox({message:stateMessage(withSnapshots)})) throw Error("Board mailbox full");
          payload = withSnapshots;
        } catch {
          retireRemoval();
          payload = {...payload, fileSnapshotError:"Shared text could not be displayed. Saved snapshots are unchanged."};
        }
      }
      return boardItemProjection(payload);
    }));
    let nextStatus = layout === skin ? status : "Skin · " + layout;
    if (resetLayout) nextStatus = "Shell layout reset";
    const failed = failedProviders();
    recent = recent.filter(name => !failed.includes(name));
    const nextShell = layout === skin ? currentShell : shellFor(layout);
    const bundle = layout === skin ? null : await loadShellBundle(nextShell);
    const candidate = bundle ? await open(bundle, {signal:workspaceLifetime.signal}) : null;
    // open() observes cancellation only through its startup turn. Until
    // handoff, close() cannot find this Worker in the active provider list.
    const retireCandidate = () => candidate.close();
    try {
      if (candidate) {
        workspaceLifetime.signal.throwIfAborted();
        workspaceLifetime.signal.addEventListener("abort", retireCandidate, {once:true});
      }
      const manifest = bundle ? JSON.parse(bundle.manifest) : manifests[0];
      const shellState = {rail:layout === "rows", skin:layout, selected:NAMES[active],
        status:nextStatus, failed};
      if (candidate && Boolean(hasButton(candidate, "nav-apps")) !== workspace) {
        throw Error("Incompatible workspace skin");
      }
      if (workspace) {
        shellState.workspace = projection(mounted, nextShell, manifest, candidate ?? vms[0]);
      }
      // Listing Board images and history, loading a companion, or opening
      // a shell can outlive the original Files delegation. Check the actual
      // projected rows and policy here, with no more I/O before dispatch.
      const boardState = providerStates[mounted.indexOf(2)];
      if (boardState?.fileSnapshotFocus && !await confirmSharedText(boardFileFocus, boardState.fileSnapshots)) {
        delete boardState.fileSnapshotFocus;
        // Fits the space reserved for the 36-character snapshot ID.
        boardState.fileSnapshotError = "Choose a saved item on Board.";
      }
      if (boardState?.fileSnapshotEpoch && (boardState.fileSnapshotEpoch !== removalView?.epoch ||
          removalView.owner !== filesBoard || !liveBoardCopies() || filesOperation || filesShare ||
          document.visibilityState !== "visible")) {
        delete boardState.fileSnapshotEpoch;
        delete boardState.fileSnapshotRemoval;
        delete boardState.fileSnapshotRemovalStatus;
        retireRemoval();
      }
      if (initialDeck) checkDeckBoot();
      const pending = [candidate
        ? candidate.dispatch({message:{type:"state", value:shellState}})
        : state(0, shellState)];
      let nextOfferFrame = null, nextBookFrame;
      for (const [i, payload] of providerStates.entries()) {
        if (mounted[i] === 6 && mounted.length === 1 && draftEcho && !stopped(6) &&
            !candidate && payload?.current && !epubImport && !bookScan) {
          nextBookFrame = {snapshot:books, value:JSON.stringify(stateMessage(payload))};
          if (bookReads && priorBookFrame.snapshot === books &&
              priorBookFrame.value === nextBookFrame.value) continue;
        }
        // Listing files or preparing another surface can outlive the
        // cancel window. Drop the button before dispatch. The completion
        // wake carries the refreshed list and the matching final receipt.
        if (mounted[i] === 3 && payload?.importCancelId && payload.importCancelId !== importTask?.cancelId) {
          delete payload.importCancelId;
          payload.importStatus = importTask ? importStatus : "Refreshing Files…";
        }
        if (mounted[i] === 3 && payload?.remoteOffer) {
          nextOfferFrame = {vm:vms[3], value:JSON.stringify(payload)};
          if (!candidate && lastOfferFrame?.vm === vms[3] &&
              lastOfferFrame.value === nextOfferFrame.value) continue;
        }
        if (payload) pending.push(state(mounted[i], payload));
      }
      const results = await Promise.allSettled(pending);
      const failure = results.find(result => result.status === "rejected");
      if (failure) throw failure.reason;
      const surfaces = changes.map(batches => [...batches]);
      const packet = shellOnly ? {shellOnly:true, active:0, mounts, surfaces} : {active, mounts, surfaces};
      if (initialDeck) await restoreDeck(packet, mounted, shellState);
      if (candidate) {
        // The new VM starts local node numbering from one. Both its initial
        // render and the first host state must reach a fresh private root.
        const first = results[0].value;
        surfaces[0] = [...candidate.initial.batches, ...first.batches];
        candidate.revision = first.revision;
        candidate.nodes = first.nodes;
        packet.replaceShell = true;
      }
      if (layout !== skin || resetLayout) {
        validate([packet], false);
        workspaceLifetime.signal.throwIfAborted();
        candidate?.signal.throwIfAborted();
        if (resetLayout) await library.clearShellPreference();
        else await library.store("shell.json", {skin:layout});
        workspaceLifetime.signal.throwIfAborted();
        if (candidate) {
          candidate.signal.throwIfAborted();
          const previous = vms[0];
          vms[0] = candidate;
          manifests[0] = manifest;
          if (builtinBundles) builtinBundles[0] = bundle;
          currentShell = nextShell;
          // Only after handoff, cancel reviews and refresh Apps for its new trusted Shell.
          boardEditing?.cancel();
          if (builtinAccess && section === "apps") catalogChanged = true;
          builtinAccess?.cancel();
          previous.close();
        }
        skin = layout;
        status = nextStatus;
      }
      lastOfferFrame = nextOfferFrame;
      for (const batches of changes) batches.length = 0;
      const nodeTotal = mounted.reduce((sum, idx) => sum + vms[idx].nodes, vms[0].nodes) - mounts.length;
      // Home keeps its VM when absent. A shell-only frame ends the prior reset confirmation.
      if (!mounted.includes(4)) lastFrameWithoutHome = revision + 1;
      if (filesDownload) {
        const displayed = providerStates[mounted.indexOf(3)];
        if (currentFilesDownload(filesDownload) && filesVisible(layout) &&
            displayed?.filePreview === filesDownload.preview && displayed.fileDownload === filesDownload.selection) {
          filesDownload.published = true;
        } else if (filesDownload === previousDownload) cancelFilesDownload();
      }
      published = mounted;
      frameProof = {revision:++revision, engine:vms[0].initial.engine,
        nodes:nodeTotal, instances:vms.filter((_, index) => !stopped(index)).length, storage:library.backend};
      if (draftEcho) draftEcho.frame = nextBookFrame;
      if (shellState.workspace?.activityWatch?.updated) confirmActivityPaint(packet, shellState.workspace);
      return {...frameProof, batches:[packet]};
    } catch (error) {
      if (candidate && !candidate.signal.aborted) candidate.close();
      throw error;
    } finally {
      if (candidate) workspaceLifetime.signal.removeEventListener("abort", retireCandidate);
    }
  }
  function cancel() {
    picker = null;
    receipt = {status:"cancelled"};
    status = "Save cancelled";
  }
  function changeSection(next) {
    // Opening a built-in app leaves Apps even without a section command.
    if (section === "apps" && next !== "apps") builtinAccess?.cancel();
    // A completion observed while away must survive until the next visit.
    if (section === "activity" && next !== section) {
      if (activityWatch.review) reminder?.discard();
      delete activityWatch.review;
      activityWatch.updated = false;
      activityWatch.error = false;
    }
    section = next;
  }
  function previewSaveScope() {
    return resources.localSavePreview === true && !boot.installation && !builtinAccess && workspace;
  }
  // The task row is historical. Only the live Files receipt attests to a
  // local copy. Never contact a remote destination while navigating.
  async function checkLocalCopy(reopen = false) {
    const prior = receipt;
    if (task || picker || closed) return;
    const target = localRecovery.get(prior);
    if (target) {
      // Only reopening Files can upgrade an unconfirmed result. Once shown,
      // revalidate that same copy on every ordinary receipt check as well.
      if (prior.status === "unknown" && !reopen) return;
      const admitted = lastTask;
      const current = () => !closed && !task && !picker && receipt === prior &&
        lastTask === admitted && admitted?.phase === "unknown" && sequence === target.id &&
        vms[2] === target.sender && vms[3] === target.receiver &&
        target.sender?.signal?.aborted === false && target.receiver?.signal?.aborted === false &&
        (target.preview ? previewSaveScope() : builtinAccess?.valid(target.lease) === true);
      const verified = current() && await lastSave(library, null, {...target, current});
      if (receipt !== prior || task || picker || closed) return;
      if (current() && verified?.status === "recovered") {
        if (prior.status === "unknown") {
          receipt = verified;
          localRecovery.set(receipt, target);
          status = "Content verified. Original save unconfirmed.";
        }
        return;
      }
      if (prior.status === "unknown") return;
    } else {
      if (!prior?.file || !["saved", "recovered"].includes(prior.status)) return;
      // Another window can replace this local journal with a WebDAV save.
      // Only startup may adopt that entry as a remote check candidate.
      const current = await lastSave(library, null);
      if (receipt !== prior || task || picker || closed) return;
      if (current?.file === prior.file && current.sha256 === prior.sha256 &&
          current.bytes === prior.bytes && current.status === prior.status) {
        // Another publication can contain identical bytes. Keep its receipt
        // semantics, but never acknowledge the old page's marker from it.
        const tag = confirmedLocal.get(prior), checked = confirmedLocal.get(current);
        if (tag?.board && (tag.nonce !== checked?.nonce || tag.generation !== checked?.generation)) {
          confirmedLocal.delete(prior);
        }
        return current;
      }
    }
    receipt = {status:"unknown"};
    status = "Save result unknown. Check Files.";
  }
  async function canReviewUpdate(checked) {
    const marker = reminder?.pending, tag = confirmedLocal.get(checked);
    const row = lastTask, original = receipt;
    const same = value => value?.nonce === marker.nonce && value?.generation === marker.generation;
    if (!marker || !tag || !same(tag) || !same(confirmedLocal.get(original)) ||
        row?.phase !== "saved" || !builtinAccess || activityWatch.selected || stopped(3) ||
        !await builtinAccess.reviewSaveAllowed(tag.generation, marker.board, marker.files)) return false;
    return !closed && !task && !picker && receipt === original && row === lastTask &&
      reminder.pending === marker && marker.entry === globalThis.navigation?.currentEntry?.key;
  }
  async function reopenFiles() {
    // Cancelling a destination choice replaces the visible receipt, not the
    // previous task or its journal. Only Files can offer that check again.
    const prior = receipt;
    if (!remote || prior?.status !== "cancelled" || lastTask?.phase !== "unknown") {
      if (prior?.status !== "unknown" || !localRecovery.has(prior)) return checkLocalCopy();
      const ops = vms[3]?.initial?.batches?.flat() ?? [];
      const root = ops.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "files");
      const requested = !!root && ops.some(op => op[0] === "attr" && op[1] === root[1] &&
        op[2] === "data-files-local-check" && op[3] === "reopen");
      return checkLocalCopy(requested);
    }
    if (task || picker || closed) return;
    let record;
    try { record = await library.read(LAST_SAVE, null); }
    catch { return; } // Keep the cancellation visible if storage is unavailable.
    if (receipt !== prior || task || picker || closed) return;
    receipt = remote.resumeCheck(record) ?? prior;
  }
  async function apply(owner, request, gesture) {
    const {action, id, edit, provider} = request;
    if (owner === 0 && workspace && action === "workspace" && sections.includes(request.section)) {
      if (picker) cancel();
      if (request.section === "activity" || request.section === "home") {
        const checked = await checkLocalCopy();
        if (request.section === "activity" && reminder?.pending) {
          if (await canReviewUpdate(checked)) activityWatch.review = lastTask.id;
          else { reminder.discard(); delete activityWatch.review; }
        }
      }
      changeSection(request.section);
      if (section === "home") active = 4;
    } else if (owner === 0 && action === "appearance") {
      await appearance(request.theme);
    } else if (owner === 4 && workspace && active === 4 && section === "home" &&
        action === "open_workspace_app" && NAMES.includes(request.app) && request.app && request.app !== "home") {
      if (failedProviders().includes(request.app)) changeSection("apps");
      else {
        if (request.app === "files") await reopenFiles();
        active = NAMES.indexOf(request.app);
        return request.app;
      }
    } else if (owner === 0 && action === "retry_bundled" && Object.hasOwn(indexes, request.app) &&
        unavailable.has(indexes[request.app])) {
      const key = indexes[request.app];
      const value = await loadMedia(key);
      if (request.app === "images") images = value;
      if (request.app === "books") {
        books = value;
        recoveryError = "";
      }
      if (request.app === "video") {
        videos = value;
        if (!unavailable.has(key)) player.resetSubtitleVisibility();
      }
      if (unavailable.has(key) && key !== indexes.books) {
        status = "Could not open the saved library. Restore the index and retry.";
      } else {
        if (picker) cancel();
        changeSection("home");
        active = NAMES.indexOf(request.app);
        status = "Library recovered.";
      }
    } else if (owner === 0 && NAMES.includes(action) && action) {
      if (picker) cancel();
      changeSection("home");
      if (action === "files") await reopenFiles();
      else if (action === "home") await checkLocalCopy();
      active = NAMES.indexOf(action);
      if (action !== "home") return action;
    } else if (owner === 1 && ["open_opml","confirm_opml","cancel_opml","export_opml","remove_opml"].includes(action)) {
      await applyOpml(request,gesture);
    } else if (owner === 1 && action === "open_feed") {
      await selectFeed(gesture);
    } else if (owner === 1 && action === "title_anchor") {
      if (!feedSource || !entries.has(id) || id === titleAnchor) return;
      titleAnchor = id;
      // Reader reports a changed visible range, never a raw scroll offset.
      // Keep session feeds and the current article's page independent.
      if (persistProgress) {
        try { await library.store("reader-titles.json", id, 4096); }
        catch { /* The list still resumes in this workspace. */ }
      }
    } else if (owner === 1 && action === "read_progress" && validProgress(request)) {
      const saveError = "Could not save the reading position.";
      try {
        if (persistProgress) await library.store("reader-progress.json", {id, page:request.page}, 4096);
        progress = {id, page:request.page};
        if (status === saveError) status = "Ready";
      } catch {
        status = saveError;
      }
    } else if (owner === 2 && action === "board_window") {
      if (!boardPaging || boardUnavailable) {status="Board paging is unavailable for this release.";return;}
      try {const view=await boardPage(request.intent);if(!view.accepted)status="Board view changed. Check the selected entry and retry.";}
      catch {status="Could not change the Board view. Saved entries are unchanged.";}
    } else if (owner === 2 && action === "retry_board") {
      status = await restoreBoard() ? "Board recovered" : "Board unavailable. Check the saved collection.";
    } else if (boardUnavailable && ((owner === 1 && action === "collect") || owner === 2)) {
      active = 2;
      status = "Board unavailable. Check the saved collection and retry.";
    } else if (owner === 2 && action === "read_collected"
      && board.includes(id) && entries.has(id)) {
      await updateReader(id);
      if (picker) cancel();
      changeSection("home");
      active = 1;
      return "reader";
    } else if (owner === 1 && action === "collect" && entries.has(id)) {
      if (board.length >= boardLimit && !board.includes(id)) {
        status = "The board is full. Remove an article and try again.";
        return;
      }
      try {
        await changeBoard({type:"collect",entry:{kind:"article",id}});
      } catch {
        await restoreBoard();
        active = 2;
        status = "Board changed or is unreadable. Check the saved collection and retry.";
        return;
      }
      status = "Added to board";
      if (skin !== "deck") active = 2;
    } else if (owner === 2 && action === "remove" && board.includes(id)) {
      try {
        await changeBoard({type:"remove",key:"article:"+id});
      } catch {
        await restoreBoard();
        active = 2;
        status = "Board changed or is unreadable. Check the saved collection and retry.";
        return;
      }
      if (picker?.id === id) cancel();
      status = "Removed from board";
    } else if (owner === 2 && action === "remove" && typeof id==="string" && id.startsWith("excerpt:")) {
      try {await changeBoard({type:"remove",key:id});status="Removed from board";}
      catch {await restoreBoard();status="Board changed or is unreadable. Check the saved collection and retry.";}
    } else if (owner === 2 && action === "board_read_excerpt") {
      const entry=boardEntries.find(entry=>entry.kind==="excerpt" && "excerpt:"+entry.id===id);
      const offset=request.offset;
      if (!entry || !Number.isSafeInteger(offset) || offset<0 || offset>entry.snapshot.text.length ||
          (offset>0 && /[\uDC00-\uDFFF]/.test(entry.snapshot.text[offset] || ""))) throw Error("Excerpt snapshot changed");
      let text="",used=0;
      for(const character of entry.snapshot.text.slice(offset)) {
        const length=new TextEncoder().encode(character).length;
        if(used+length>16384)break;text+=character;used+=length;
      }
      boardExcerpt={id,offset,next:offset+text.length,total:entry.snapshot.text.length,text};
    } else if (owner === 2 && action === "save_as" && typeof id==="string" && id.startsWith("excerpt:")) {
      if (task || importTask) {active=3;status=importTask ? "Import already in progress" : "Save already in progress";return;}
      if(picker)cancel();
      try {
        if(!builtinAccess)throw Error("Files connection unavailable");
        const lease=await builtinAccess.capture("save");
        const saved=await library.read("board.json",undefined,524288);
        const document=await boardDocumentOperation(saved);
        const entry=document.entries.find(entry=>entry.kind==="excerpt" && "excerpt:"+entry.id===id);
        const current=boardEntries.find(entry=>entry.kind==="excerpt" && "excerpt:"+entry.id===id);
        if(!entry || !current || JSON.stringify(entry)!==JSON.stringify(current))throw Error("Excerpt snapshot changed");
        const text=await boardDocumentOperation(saved,undefined,id);
        const bytes=new TextEncoder().encode(text);
        if(bytes.length>256*1024)throw Error("Excerpt plus source metadata exceeds the 256 KiB Files limit. The complete snapshot is still on Board.");
        const sha256=await digest(bytes);
        await builtinAccess.check(lease);
        picker={id,title:entry.snapshot.title,sourceRecord:{kind:"excerpt",text,reader:{id:sha256,title:entry.snapshot.title}},
          sourceEntry:entry,sourceLease:lease,expires:performance.now()+300000};
        receipt=null;snapshot=null;active=3;status="Choose a destination for this complete source excerpt";
      } catch(error) {status=error?.message || "Save access expired or revoked";}
    } else if (owner === 2 && action === "save_as" && board.includes(id)) {
      if (task || importTask) {
        active = 3;
        status = importTask ? "Import already in progress" : "Save already in progress";
        return;
      }
      if(picker)cancel();
      const source = entries.get(id);
      if (!source) {
        status = "Source changed or missing. Reopen the article in Reader.";
        return;
      }
      let sourceLease;
      if(builtinAccess) {
        try {sourceLease=await builtinAccess.capture("save");}
        catch {status="Review Board to Files in Apps before saving this article.";return;}
      }
      // Capture the accepted Board label once. Later page changes must not
      // relabel an open Files confirmation or change the exported article.
      const selected = boardView?.selected;
      // Only a matching digest label may precede the Host's own source title.
      const label = selected?.id === id && selected.kind === "article" && selected.canRead
        ? /^([0-9a-f]{16,24})(?: #[1-9][0-9]?)? · /.exec(selected.title) : null;
      const displayTitle = label && id.startsWith(label[1]) && selected.title === label[0] + source.reader.title
        ? selected.title : source.reader.title;
      picker = {id, title:source.reader.title, displayTitle, sourceLease, expires:performance.now() + 300_000};
      receipt = null;
      snapshot = null;
      active = 3;
      status = "Choose a destination";
    } else if (owner === 3 && action === "import_files" && !task && !picker) {
      if (importTask) return;
      // Keep the VM and host event loop live while the user decides. Only
      // the active generation can deliver the resulting Files update.
      const selection = chooseImport(library, importExtensions, localFiles, gesture, () => {
        if (closed || importTask !== selection) return;
        importStatus = "Copying to Home and verifying…";
        importChanged = true;
        wake();
      });
      recentImport = null;
      importTask = selection;
      importStatus = "Choose a file to copy to Home.";
      selection.result.then(result => {
        if (closed || importTask !== selection) return;
        importTask = null;
        importStatus = typeof result === "string" ? result : result.message;
        recentImport = typeof result === "string" ? null : result.destination;
        importChanged = true;
        wake();
      });
    } else if (owner === 3 && action === "cancel_import") {
      if (!id || importTask?.cancelId !== id || !importTask.cancel()) return;
      // The browser may still be resolving arrayBuffer() or a digest. They
      // cannot write or replace the result of a later selection.
      importTask = null;
      importStatus = "Selection cancelled.";
    } else if (owner === 3 && picker && action === "cancel") {
      cancel();
      active = 2;
    } else if (owner === 3 && task && action === "stop") {
      if (task.stop(id)) status = "Cancelling…";
    } else if (owner === 3 && remote && action === "webdav_access") {
      remote.setAccess(id, gesture);
    } else if (owner === 3 && remote && !task && !importTask && !picker && action === "check_remote") {
      const transfer = remote.claim(id, null, receipt, gesture);
      if (!transfer?.verify) return;
      task = startSave(library, null, null, ++sequence, wake, remote, transfer);
      archiveLastTask();
      status = "Checking remote copy…";
    } else if (owner === 3 && picker && !task && !importTask &&
        (Object.hasOwn(FOLDERS, action) || action === "save_remote")) {
      const offer = picker;
      const transfer = action === "save_remote" && !offer.sourceRecord && remote?.claim(id, offer, receipt, gesture);
      if (action === "save_remote" && !transfer) return;
      picker = null;
      const source=offer.sourceRecord || entries.get(offer.id);
      let authority;
      if (offer.sourceLease) {
        try {
          await builtinAccess.check(offer.sourceLease);
          if (offer.sourceRecord) {
            const document=await boardDocumentOperation(await library.read("board.json",undefined,524288));
            const entry=document.entries.find(entry=>entry.kind==="excerpt" && "excerpt:"+entry.id===offer.id);
            if(!entry || JSON.stringify(entry)!==JSON.stringify(offer.sourceEntry))throw Error("Excerpt changed");
          }
          authority={key:BUILTIN_ACCESS_KEY,limit:BUILTIN_ACCESS_LIMIT,scopeGuard:()=>builtinAccess.valid(offer.sourceLease),condition:builtinAccess.condition(offer.sourceLease)};
        } catch {status="Save access expired or revoked";receipt={status:"failed",reason:status};return;}
      }
      if (!source || (!offer.sourceRecord && !board.includes(offer.id)) || performance.now() >= offer.expires) {
        status = "Save access expired or revoked";
        receipt = {status:"failed", reason:status};
        return;
      }
      const preview = !offer.sourceLease && previewSaveScope();
      const recoveryScope = !transfer && (authority || preview) ? {
        sender:vms[2], receiver:vms[3], lease:offer.sourceLease, condition:authority?.condition, preview,
        reminders:Boolean(reminder),
      } : null;
      task = startSave(library, FOLDERS[action], source, ++sequence, wake, remote, transfer, authority, recoveryScope);
      archiveLastTask();
      status = "Saving…";
    } else if (owner === 3 && !task && action === "cleanup_caches") {
      try {
        const c = await library.cleanupCaches("all_caches");
        status = `Cleaned ${c.reclaimed_bytes} B caches · Home preserved`;
      } catch {
        // Let dispatch publish fresh Files usage even after a partial OPFS cleanup.
        status = library.backend === "OPFS"
          ? "Cache cleanup failed. Some caches may have been cleared. Try again."
          : "Cache cleanup failed. No caches were cleared. Try again.";
      }
    } else if (owner === 4 && action === "home_add") {
      if (!["news","files"].includes(provider)) throw Error("unknown Home provider");
      const next = structuredClone(home);
      if (next.placements.length >= 20 || next.next_id >= 0xffffffff) throw Error("Home supports up to 20 placements");
      next.placements.push({id:next.next_id, provider:provider === "news" ? "News" : "Files", contract:1, size:"Standard", hidden:false});
      next.next_id += 1;
      if (await saveHome(next)) status = "Home · Widget added";
    } else if (owner === 4 && action === "home_edit") {
      const next = structuredClone(home);
      const idx = next.placements.findIndex(p => p.id === id);
      if (idx < 0) throw Error("Placement was removed");
      const item = next.placements[idx];
      if (edit === "remove_incompatible") {
        if (item.contract === 1) throw Error("Incompatible widget was removed");
        next.placements = next.placements.filter(p => p.contract === 1);
      } else if (edit === "duplicate") {
        if (next.placements.length >= 20) throw Error("Home supports up to 20 placements");
        next.placements.push({...item, id:next.next_id});
        next.next_id += 1;
      } else if (edit === "resize") {
        item.size = item.size === "Compact" ? "Standard" : item.size === "Standard" ? "Wide" : "Compact";
      } else if (edit === "hide") item.hidden = !item.hidden;
      else if (edit === "remove") next.placements.splice(idx, 1);
      else if (edit === "earlier" && idx > 0) [next.placements[idx - 1], next.placements[idx]] = [next.placements[idx], next.placements[idx - 1]];
      else if (edit === "later" && idx + 1 < next.placements.length) [next.placements[idx + 1], next.placements[idx]] = [next.placements[idx], next.placements[idx + 1]];
      else if (!["earlier","later"].includes(edit)) throw Error("unknown Home edit");
      if (await saveHome(next)) {
        status = edit === "remove_incompatible" ? "Home · Incompatible widgets removed" : "Home · Layout · " + edit;
      }
    } else if (owner === 4 && action === "home_reset") {
      if (await saveHome(defaultHome())) status = "Home · Layout reset";
    } else if (owner === 5) {
      images = await updateMedia("images.json", images, applyImages, request);
    } else if (owner === 6 && action === "books_restore" && unavailable.has(indexes.books) && offeredBooks) {
      if (gesture?.()) await restoreBooks();
      else recoveryError = "Select Restore previous version directly in this tab.";
    } else if (owner === 6 && action === "books_collect") {
      if (!builtinAccess || boardUnavailable) {status="Books to Board is unavailable. Check Apps connections and the saved board.";return;}
      try {
        const lease=await builtinAccess.capture("books_collect");
        const source=books.excerpts[request.index];
        if (!Number.isSafeInteger(request.index) || !source)throw Error("Excerpt changed");
        const snapshot={title:source.title,chapter:source.chapter,passage:source.passage,revision:source.revision,text:source.text};
        const key=await digest(new TextEncoder().encode(JSON.stringify(snapshot)));
        if(request.key!==key)throw Error("Excerpt changed");
        const persisted=await library.read("books.json",undefined,BOOK_INDEX_LIMIT);
        const selected=persisted?.excerpts?.[request.index];
        if(!selected || JSON.stringify({title:selected.title,chapter:selected.chapter,passage:selected.passage,revision:selected.revision,text:selected.text})!==JSON.stringify(snapshot))throw Error("Saved excerpt changed");
        await changeBoard({type:"collect",entry:{kind:"excerpt",id:key,snapshot}},lease);
        status="Selected excerpt added to Board";if(skin!=="deck")active=2;
      } catch {await restoreBoard();status="Could not share this excerpt. Check Books to Board in Apps and retry.";}
    } else if (owner === 6 && action === "books_search") {
      const {revision, token, query} = request;
      if (unavailable.has("books.json") || books.current !== id || typeof query !== "string" ||
          !query || query.length > 512 || [...query].length > 256 || /[\uD800-\uDFFF]/u.test(query) ||
          !Number.isSafeInteger(token) || token < 1) throw Error("invalid book search");
      const record = books.shelf.find(item => item.id === id);
      bookReadChunk(record, id, revision, 0);
      const scan = {id, revision, token, query, offset:0, within:0, snapshot:books, record, actor:vms[6]};
      bookScan = scan;
      requestAnimationFrame(() => { if (!closed && bookScan === scan) wake(); });
    } else if (owner === 6 && action === "store_view_preferences") {
      const actor = vms[owner], {expected, value} = request;
      const valid = () => !closed && actor && actor === vms[owner] && !stopped(owner) &&
        booksVisible() && !unavailable.has(indexes.books) && !epubImport;
      if (!valid() || (expected !== null && typeof expected !== "string") ||
          typeof value !== "string" || new TextEncoder().encode(value).length > 512) throw Error("Invalid view document");
      try {
        await library.compareAndStore("books.view.json", expected ?? undefined, value, 4096, valid);
        if (valid()) bookNotice = "View settings saved";
      } catch {
        if (valid()) bookNotice = "Could not confirm view settings. Check the current settings.";
      }
    } else if (owner === 6 && action === "books_cancel_search") {
      bookScan = null;
    } else if (owner === 6 && action === "books_cancel_import") {
      cancelEpubImport();
    } else if (owner === 6 && action === "books_import" && typeof request.path === "string" &&
        supportedImport(request.path, ["epub"])) {
      startEpubImport(request, gesture);
    } else if (owner === 6) {
      bookNotice = undefined;
      const scan = bookScan, previous = books, saved = mediaSnapshots.get(indexes.books);
      books = await updateMedia(indexes.books, previous, applyBooks, request);
      // A reading edit replaces the index, not the parsed publication.
      // Only a successful compare-and-store advances the saved snapshot.
      // A conflict, re-import or an intervening publication still retires the cursor.
      if (scan && bookScan === scan && scan.actor === vms[6] && scan.snapshot === previous &&
          ["books_page", "books_locate", "books_bookmark", "books_annotation", "books_excerpt", "books_export", "books_remove_excerpt"].includes(action) &&
          mediaSnapshots.get(indexes.books) !== saved && books.current === scan.id &&
          books.shelf.find(item => item.id === scan.id) === scan.record) {
        scan.snapshot = books;
      }
    } else if (owner === 7) {
      videos = await updateMedia("videos.json", videos, applyVideos, {...request, gesture});
    } else {
      throw Error("Operation denied for this provider or task state");
    }
  }

  async function applyImages(previous, {action, path, id, edit, tag, copy, collection, member}) {
    const images = {...previous, items:previous.items.map(item => ({...item, edits:{...item.edits}})), receipt:null};
    if (action === "images_import") {
      if (images.items.length >= IMAGE_COUNT) throw new Error("Image library supports up to 200 images");
      await chooseFile(path, IMAGE_EXT, IMAGE_LIMIT);
      const bytes = await library.readHome(path, IMAGE_LIMIT);
      const id = (await digest(bytes)).slice(0, 16);
      if (images.items.some(item => item.id === id)) {
        images.receipt = {status:"conflict", reason:"image already imported"};
        images.status = "Image already imported";
      } else {
        images.items.push({id, name:path, meta:`${bytes.byteLength} bytes`, path,
          edits:{rotation:0, mirror:false, monochrome:false, brightness:0, square:false},
          favorite:false, hidden:false, tags:[]});
        await previewImage(images.items[images.items.length - 1], bytes);
        images.selected = id;
        images.status = "Image imported";
        images.receipt = null;
      }
    } else if (action === "images_select") {
      if (!images.items.some(item => item.id === id)) throw Error("image unavailable");
      cachedPreview = undefined;
      images.selected = id;
      images.status = "Image selected";
    } else if (action === "images_edit") {
      const item = images.items.find(entry => entry.id === id);
      if (!item) throw Error("image unavailable");
      if (edit === "rotate") item.edits.rotation = (item.edits.rotation + 1) % 4;
      else if (edit === "mirror") item.edits.mirror = !item.edits.mirror;
      else if (edit === "monochrome") item.edits.monochrome = !item.edits.monochrome;
      else if (edit === "square") item.edits.square = !item.edits.square;
      else if (edit === "favorite") item.favorite = !item.favorite;
      else if (edit === "hidden") item.hidden = !item.hidden;
      else if (edit === "brightness_up") item.edits.brightness = Math.min(90, item.edits.brightness + 15);
      else if (edit === "brightness_down") item.edits.brightness = Math.max(-90, item.edits.brightness - 15);
      else throw Error("unsupported image edit");
      images.selected = id;
      if (edit === "hidden") images.selected = images.items.find(entry => entry.hidden !== item.hidden)?.id ?? id;
      if (edit !== "hidden" && edit !== "favorite") await previewImage(item);
      images.status = "Image updated";
    } else if (action === "images_tag" || action === "images_add_tag") {
      const item = images.items.find(entry => entry.id === id);
      if (!item) throw Error("image unavailable");
      if (typeof tag !== "string" || !tag.trim() || /\p{Cc}/u.test(tag) ||
          (action === "images_add_tag" && /\p{Cs}/u.test(tag)) ||
          new TextEncoder().encode(tag.trim()).byteLength > 32) throw Error("tag must be 1-32 visible UTF-8 bytes");
      const trimmed = tag.trim();
      const present = item.tags.includes(trimmed);
      if (present && action === "images_add_tag") return previous;
      if (!present && item.tags.length >= 16) throw new Error("Image supports up to 16 tags");
      item.tags = present ? item.tags.filter(t => t !== trimmed) : [...item.tags, trimmed];
      images.status = "Image tags updated";
      return persistMedia(indexes.images, previous, images,
        "Could not save tags. Your draft is kept. Retry when storage is available.");
    } else if (action === "images_collection") {
      const item = images.items.find(entry => entry.id === id);
      if (!item) return {...previous, status:"Image unavailable"};
      if (!imageCollectionName(collection) || typeof member !== "boolean") {
        return {...previous, status:"Use a collection name of 1–32 UTF-8 bytes without control characters."};
      }
      const names = item.collections ?? [];
      if (names.includes(collection) === member) return previous;
      if (member && names.length >= 16) return {...previous, status:"Image supports up to 16 collections"};
      item.collections = member ? [...names, collection] : names.filter(name => name !== collection);
      images.status = member ? "Image added to collection" : "Image removed from collection";
      const saved = mediaSnapshots.get(indexes.images);
      // Membership changes only the Images index. Keep the last export receipt.
      const committed = {...images, receipt:saved?.receipt ?? null, indexRevision:crypto.randomUUID()};
      try {
        await library.compareAndStore(indexes.images, saved, committed, MEDIA_LIMITS[indexes.images]);
        mediaSnapshots.set(indexes.images, committed);
        return {...images, receipt:previous.receipt};
      } catch {
        return {...previous, status:"Could not save collections. Reload the workspace if the library changed, then retry."};
      }
    } else if (action === "images_export") {
      const item = images.items.find(entry => entry.id === id);
      if (!item) throw Error("image unavailable");
      const offer = previous.receipt;
      if (copy !== undefined && (copy !== true || !canCopyImage ||
          offer?.status !== "conflict" || offer.copyFor !== id)) {
        throw Error("Export this image again before saving a copy.");
      }
      let bytes, sha256;
      try {
        const png = await renderImage(await readImage(item), item.edits, "export");
        bytes = await png.arrayBuffer();
        sha256 = await digest(bytes);
      } catch {
        images.receipt = {status:"failed", reason:"source_unavailable"};
        images.status = "Image source unavailable";
        return persistMedia("images.json", previous, images);
      }
      try {
        if (copy && offer.copyDigest !== sha256) {
          images.status = "Image changed. Export PNG again before saving a copy.";
          return persistMedia("images.json", previous, images);
        }
        const file = copy ? imageCopyPath(sha256) : imageExportPath(id);
        let exists = false;
        try {
          await library.writeHome(file, bytes, sha256);
        } catch (error) {
          if (!error.message?.startsWith("conflict:")) throw error;
          exists = true;
        }
        // A matching copy is an idempotent retry. A short name alone never
        // proves that an existing destination contains these rendered bytes.
        const result = await mediaExportReceipt(indexes.images, images,
          {file, bytes:bytes.byteLength, sha256, copyOf:copy ? id : undefined},
          exists && !copy && canCopyImage);
        if (exists && (!copy || result.status !== "saved")) {
          images.receipt = {status:"conflict", file, reason:"The destination could not be written."};
          images.status = "Already exists. Existing file unchanged.";
          if (result.status === "different" && imageCopyPath(sha256) !== file) {
            images.receipt.copyFor = id;
            images.receipt.copyDigest = sha256;
            images.status += " Save a copy to keep both.";
          }
        } else {
          images.receipt = result;
          if (result.status !== "saved") images.status = unconfirmed;
          else if (copy) images.status = exists ? "Copy already saved." : "Copy exported.";
          else images.status = "Exported · " + item.name;
        }
      } catch (error) {
        images.receipt = {status:"failed", reason:"The destination could not be written."};
        images.status = "Export failed";
      }
      if (unchangedExportConflict(indexes.images, previous, images)) return previous;
    } else if (action === "images_remove") {
      const idx = images.items.findIndex(item => item.id === id);
      if (idx < 0) throw Error("image unavailable");
      images.items.splice(idx, 1);
      if (images.selected === id) images.selected = images.items[0]?.id ?? null;
      images.status = "Image removed";
    } else {
      throw new Error("Operation denied for this provider");
    }
    return persistMedia("images.json", previous, images);
  }

  function booksVisible() {
    return section === "home" && (active === 6 || companionFor(active) === 6);
  }

  function liveEpubImport(operation) {
    return epubImport === operation && !closed && !operation.signal.aborted && !operation.readSignal?.aborted &&
      booksVisible() && vms[6] === operation.actor && !stopped(6) && document.visibilityState === "visible";
  }

  function cancelEpubImport() {
    if (!epubImport) return;
    epubImport.controller.abort();
    epubImport = undefined;
    bookNotice = "EPUB import cancelled.";
  }

  function bindBooksRead(identity, actor) {
    if (!identity || !(actor.signal instanceof AbortSignal) || typeof resources.bindHomeFileRead !== "function" ||
        typeof resources.parseLocalEpub !== "function" || !globalThis.isSecureContext || self !== top ||
        typeof globalThis.HTMLDialogElement?.prototype.showModal !== "function") return;
    const subject = identity.artifact + "@" + identity.digest;
    const lifetime = AbortSignal.any([workspaceLifetime.signal, actor.signal]);
    const generation = crypto.randomUUID();
    const current = (candidateId, requestId) => {
      const operation = epubImport;
      if (!operation || !liveEpubImport(operation) || operation.previous !== books ||
          operation.requestId !== requestId || operation.selected.version !== candidateId) return;
      return {subject, generation, candidateId, requestId, version:operation.selected.version,
        name:operation.name, gesture:operation.gesture};
    };
    epubRead = resources.bindHomeFileRead({subject, appName:"Books", generation, lifetime, current,
      async read({subject:caller, generation:epoch, candidateId, requestId, version, maxBytes, signal}) {
        const operation = epubImport;
        if (!operation || operation.claimed || caller !== subject || epoch !== generation ||
            version !== candidateId || maxBytes !== BOOK_LIMIT || !(signal instanceof AbortSignal) ||
            signal.aborted || !current(candidateId, requestId)) throw Error("Home read expired");
        operation.claimed = true;
        operation.readSignal = signal;
        signal.addEventListener("abort", operation.retire, {once:true, signal:operation.signal});
        const guard = () => !signal.aborted && Boolean(current(candidateId, requestId));
        const bytes = await library.readVersionedHome(operation.path, operation.selected, maxBytes, guard);
        requireScopeGuard(guard);
        if (await digest(bytes) !== operation.selected.sha256) throw Error("Home file changed");
        requireScopeGuard(guard);
        return bytes;
      }});
  }

  function startEpubImport({path, candidateVersion}, gesture) {
    if (epubImport) return;
    const selected = epubOffers.get(path);
    if (!epubRead || !selected || selected.version !== candidateVersion || typeof gesture !== "function" ||
        !booksVisible() || unavailable.has(indexes.books)) {
      bookNotice = "EPUB import is unavailable in this browser";
      return;
    }
    const actor = vms[6];
    const name = path.split("/").at(-1);
    if (!plainImportName(name)) return;
    const controller = new AbortController();
    const signal = AbortSignal.any([controller.signal, actor.signal, workspaceLifetime.signal]);
    const operation = {actor, path, name, selected, gesture, controller, signal,
      previous:books, expected:mediaSnapshots.get(indexes.books), requestId:++epubRequest};
    epubImport = operation;
    bookNotice = "Review access to this EPUB.";
    const retire = () => {
      if (epubImport !== operation) return;
      cancelEpubImport();
      if (!closed) wake();
    };
    operation.retire = retire;
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState !== "visible") retire();
    }, {signal});
    window.addEventListener("pagehide", retire, {signal});
    actor.signal.addEventListener("abort", retire, {once:true, signal:controller.signal});
    // The site consumes the original handoff before opening its trusted dialog.
    void (async () => {
      try {
        const bytes = await epubRead({candidateId:candidateVersion, requestId:operation.requestId,
          maxBytes:BOOK_LIMIT, signal});
        if (!operation.claimed || !(bytes instanceof Uint8Array)) throw Error("Home read not confirmed");
        requireScopeGuard(() => liveEpubImport(operation) && operation.previous === books);
        const book = await resources.parseLocalEpub(name, bytes,
          AbortSignal.any([signal, operation.readSignal, AbortSignal.timeout(6500)]));
        if (liveEpubImport(operation)) operation.outcome = {book};
      } catch (error) {
        if (liveEpubImport(operation)) operation.outcome = {code:error?.code ?? "READ_FAILED"};
      }
      if (operation.outcome) wake();
    })();
  }

  async function finishEpubImport(operation) {
    try {
      const guard = () => liveEpubImport(operation);
      const {book, code} = operation.outcome;
      if (!guard() || books !== operation.previous) throw Error("Book import expired");
      if (code) {
        bookNotice = code === "DENIED" ? "EPUB access was not allowed."
          : "Could not open this EPUB. Choose the file again.";
        return;
      }
      await bookLock(async () => {
        const previous = operation.previous;
        const beforeCommit = () => guard() && books === previous;
        requireScopeGuard(beforeCommit);
        const current = await library.homeVersion(operation.path);
        checkHomeVersion(current, operation.selected, BOOK_LIMIT);
        if (operation.selected.entry && !await current.entry.isSameEntry(operation.selected.entry)) {
          throw Error("Home file changed");
        }
        requireScopeGuard(beforeCommit);
        const revision = operation.selected.sha256, id = revision.slice(0, 16);
        if (previous.shelf.some(record => record.id === id)) {
          bookNotice = "Book already imported";
          return;
        }
        const {title, author, chapters, passages} = book ?? {};
        const record = {id, name:operation.path, title, author, chapters, passages, revision};
        const next = {...previous, current:id, shelf:[...previous.shelf, record],
          positions:{...previous.positions,[id]:0}, status:"Book imported", receipt:null};
        if (typeof author !== "string" || !validMediaIndex(indexes.books, next) || !chapters?.length ||
            chapters[0][0] !== 0 || chapters.some((chapter, index) => index > 0 && chapters[index - 1][0] >= chapter[0]) ||
            passages.some(text => !text.length)) throw Error("Invalid EPUB reading projection");
        record.context = await bookRenderedContext(record);
        const checkpoint = await captureBookCopy();
        const copy = {version:1, sha256:await bookDigest(next), index:next};
        requireScopeGuard(beforeCommit);
        await library.compareAndStore(indexes.books, operation.expected, next, BOOK_INDEX_LIMIT, beforeCommit);
        mediaSnapshots.set(indexes.books, structuredClone(next));
        books = next;
        if (guard()) bookNotice = undefined;
        await updateBookCopy(checkpoint, next, guard, copy);
      });
    } catch {
      if (epubImport === operation) bookNotice = "Could not import this EPUB. Choose the file again.";
    } finally {
      if (epubImport === operation) epubImport = undefined;
      operation.controller.abort();
    }
  }

  async function applyBooks(previous, {action, path, id, delta, index, position, bookmarks, revision, expected, value, key, epoch}) {
    const actor = vms[6];
    let removeGuard;
    const books = {...previous, shelf:[...previous.shelf], positions:{...previous.positions}, bookmarks:{...previous.bookmarks}, annotations:{...previous.annotations}, excerpts:[...previous.excerpts], receipt:null};
    if (action === "books_import") {
      const extension = typeof path === "string" ? path.split(".").pop().toLowerCase() : "";
      // A decoder and a candidate path do not authorize reading EPUB bytes.
      if (extension === "epub") throw new Error("EPUB import is unavailable in this browser");
      if (!BOOK_IMPORT_EXT.includes(extension)) throw new Error("Choose an available file in Home");
      if (books.shelf.length >= 64) throw new Error("Bookshelf supports up to 64 books");
      await chooseFile(path, BOOK_IMPORT_EXT, BOOK_LIMIT);
      const bytes = await library.readHome(path, BOOK_LIMIT);
      const revision = await digest(bytes);
      const id = revision.slice(0, 16);
      if (books.shelf.some(book => book.id === id)) {
        books.receipt = {status:"conflict", reason:"book already imported"};
        books.status = "Book already imported";
      } else {
        const {title, chapters, passages} = webBook(path, bytes);
        const record = {id, name:path, title, chapters, passages, author:"", revision};
        books.shelf.push(record);
        books.current = id;
        books.positions[id] = 0;
        record.context = await bookRenderedContext(record);
        books.status = "Book imported";
        books.receipt = null;
      }
    } else if (action === "books_select") {
      const record = books.shelf.find(book => book.id === id);
      if (!record) throw Error("book unavailable");
      books.current = id;
      books.positions[id] = Math.min(books.positions[id] || 0, record.passages.length - 1);
      books.status = "Book opened";
    } else if (action === "books_annotation") {
      const record = books.shelf.find(book => book.id === id);
      const before = books.annotations[record?.context]?.[position] ?? null;
      if (!record || books.current !== id || record.context !== revision ||
          !Number.isSafeInteger(position) || position < 0 || position >= record.passages.length ||
          position !== (books.positions[id] ?? 0) || JSON.stringify(before) !== JSON.stringify(expected) ||
          (value !== null && !mediaMap(value)) || new TextEncoder().encode(JSON.stringify(value)).length > 8192) {
        throw Error("Invalid or stale annotation slot");
      }
      const slots = {...books.annotations[record.context]};
      if (value === null) delete slots[position]; else slots[position] = value;
      books.annotations[record.context] = slots;
      books.status = "Passage annotations saved";
    } else if (action === "books_locate") {
      const record = books.shelf.find(book => book.id === id);
      if (!record || books.current !== id || record.context !== revision || !Number.isSafeInteger(position) ||
          position < 0 || position >= record.passages.length) throw Error("stale book location");
      books.positions[id] = position;
      books.status = "Passage " + (position + 1);
    } else if (action === "books_page") {
      const record = books.shelf.find(book => book.id === books.current);
      if (!record) throw Error("select a book first");
      if (!Number.isSafeInteger(delta)) throw Error("Page step must be an integer");
      const next = Math.max(0, Math.min(record.passages.length - 1, (books.positions[record.id] || 0) + delta));
      books.positions[record.id] = next;
      books.status = "Passage " + (next + 1);
    } else if (action === "books_bookmark") {
      const record = books.shelf.find(book => book.id === id);
      if (!record || id !== books.current || position !== (books.positions[id] ?? 0) ||
          !Number.isSafeInteger(position) || position < 0 || position >= record.passages.length) {
        throw Error("Stale book position");
      }
      const prior = books.bookmarks[id] ?? [];
      if (!Array.isArray(bookmarks) || bookmarks.length > record.passages.length ||
          !bookmarks.every((mark, i) => Number.isSafeInteger(mark) && mark >= 0 &&
            mark < record.passages.length && (!i || bookmarks[i - 1] < mark))) {
        throw Error("Invalid bookmarks");
      }
      const others = prior.filter(mark => mark !== position);
      const incoming = bookmarks.filter(mark => mark !== position);
      if (others.length !== incoming.length || others.some((mark, i) => mark !== incoming[i])) {
        throw Error("Stale bookmark update");
      }
      if (prior.length === bookmarks.length && prior.every((mark, i) => mark === bookmarks[i])) return previous;
      books.bookmarks[id] = bookmarks;
      books.status = "Bookmark updated";
    } else if (action === "books_excerpt") {
      const record = books.shelf.find(book => book.id === books.current);
      if (!record || revision !== record.context || position !== (books.positions[record.id] ?? 0) ||
          !Number.isSafeInteger(position) || position < 0 || position >= record.passages.length ||
          index !== books.excerpts.length || index >= BOOK_EXCERPT_LIMIT) {
        throw Error("Invalid or stale excerpt write");
      }
      books.excerpts.push({title:record.title, chapter:chapterAt(record, position),
        passage:position + 1, text:record.passages[position], revision});
      books.status = "Excerpt saved";
    } else if (action === "books_export") {
      if (!Number.isInteger(index) || index < 0) throw new Error("Invalid excerpt index");
      const excerpt = books.excerpts[index];
      if (!excerpt) throw Error("excerpt unavailable");
      const ops = vms[6].initial.batches.flat();
      const root = ops.find(op => op[0] === "attr" && op[2] === "id" && op[3] === "books");
      const hasFormatter = root && ops.some(op => op[0] === "attr" && op[1] === root[1] &&
        op[2] === "data-books-excerpt-export" && op[3] === "v1");
      const {title, chapter, passage, revision, text} = excerpt;
      // Older Books bundles cannot receive the new private message.
      const excerptText = hasFormatter ? await message(6, {type:"book_export_excerpt",
        value:{title, chapter, passage:String(passage), revision, text}})
        : `${text}\n\n— ${title} · ${chapter} · passage ${passage} · SHA-256 ${revision}\n`;
      if (closed || typeof excerptText !== "string" || !excerptText) throw Error("Could not format the saved excerpt.");
      const bytes = new TextEncoder().encode(excerptText);
      const sha256 = await digest(bytes);
      const name = excerptExportPath(sha256);
      try {
        await library.writeHome(name, bytes, sha256);
        books.receipt = await mediaExportReceipt(indexes.books, books, {file:name, bytes:bytes.byteLength, sha256});
        books.status = books.receipt.status === "saved" ? "Excerpt exported" : unconfirmed;
      } catch (error) {
        books.receipt = String(error.message || error).startsWith("conflict:")
          ? {status:"conflict", file:name, reason:"The destination could not be written."}
          : {status:"failed", reason:"The destination could not be written."};
        books.status = books.receipt.status === "conflict" ? "Already exists. Existing file unchanged." : "Export failed";
      }
    } else if (action === "books_remove_excerpt") {
      const view = excerptRemoval, entry = previous.excerpts[index];
      const changed = "Saved excerpts changed. Select the excerpt again.";
      if (!view || !view.current() || view.snapshot !== previous || view.epoch !== epoch ||
          !Number.isSafeInteger(index) || index < 0 || !entry) throw Error(changed);
      const {title, chapter, passage, revision, text} = entry;
      removeGuard = () => excerptRemoval === view && view.current();
      if (key !== await bookDigest({title, chapter, passage, revision, text}) || !removeGuard()) throw Error(changed);
      books.excerpts.splice(index, 1);
      books.status = "Excerpt removed";
    } else if (action === "books_remove") {
      const idx = books.shelf.findIndex(book => book.id === id);
      if (idx < 0) throw Error("book unavailable");
      const removedContext = books.shelf[idx].context;
      books.shelf.splice(idx, 1);
      delete books.positions[id]; delete books.bookmarks[id]; delete books.annotations[id]; delete books.annotations[removedContext];
      if (books.current === id) books.current = books.shelf[0]?.id ?? null;
      books.status = "Book removed";
    } else {
      throw new Error("Operation denied for this provider");
    }
    // Existing unstamped indexes are valid comparison targets. Change the
    // private revision only when the excerpt collection itself changes.
    if (action === "books_excerpt" || action === "books_remove_excerpt") {
      books.indexRevision = crypto.randomUUID();
    }
    return bookLock(async () => {
      if (action === "books_export" && unchangedExportConflict(indexes.books, previous, books) &&
          JSON.stringify((await previousBooks())?.index) === JSON.stringify(books)) return previous;
      const checkpoint = await captureBookCopy();
      const saved = await persistMedia(indexes.books, previous, books, removeGuard
        ? "Could not confirm removal. Reload Books and check available storage." : undefined, removeGuard);
      if (saved === books) {
        const guard = () => !closed && actor === vms[6] && !stopped(6) && !unavailable.has(indexes.books);
        await updateBookCopy(checkpoint, saved, guard);
      }
      return saved;
    });
  }

  async function applyVideos(previous, {action, path, id, position, text, gesture, hidden}) {
    const current = previous.playlist.find(item => item.id === previous.current);
    if (action === "video_subtitle_visibility") {
      if (player.captions && current && current.id === id &&
          Object.hasOwn(previous.subtitles, id) && !invalidTrack(previous, id) &&
          typeof hidden === "boolean" && hidden === !player.subtitlesHidden(id)) {
        player.setSubtitlesHidden(id, hidden);
      }
      return previous;
    }
    if (action === "video_play") {
      if (!current) throw Error("Select a video first.");
      const subtitles = invalidTrack(previous, current.id) ? null : previous.subtitles[current.id];
      player.start(current, previous.positions[current.id] || 0, subtitles, gesture);
      return consumePlayback(previous);
    }
    if (action === "video_pause") {
      player.pause();
      return consumePlayback(previous);
    }
    if (action === "video_import") {
      if (previous.playlist.length >= 64) throw Error("Playlist supports up to 64 videos");
      await chooseFile(path, VIDEO_EXTENSIONS, VIDEO_LIMIT);
      if (previous.playlist.some(item => item.path === path)) {
        return {...previous, status:"Video already in playlist"};
      }
    }
    if (action === "video_select" && !previous.playlist.some(item => item.id === id)) {
      throw Error("Video unavailable");
    }
    if (action === "video_select" && id === previous.current) return previous;
    if (["video_import", "video_select", "video_next", "video_previous"].includes(action) ||
        (action === "video_remove" && current?.id === id)) {
      player.stop();
      previous = await consumePlayback(previous);
    }
    const videos = {...previous, playlist:[...previous.playlist], positions:{...previous.positions}, subtitles:{...previous.subtitles}, playing:false, receipt:null};
    if (action === "video_import") {
      const idv = (await digest(new TextEncoder().encode(path))).slice(0, 16);
      if (!videos.playlist.some(item => item.id === idv)) {
        videos.playlist.push({id:idv, name:path, path, title:path.split("/").pop()});
        videos.current = idv; videos.positions[idv] = 0; videos.playing = false;
        videos.status = "Video added";
      } else videos.status = "Video already in playlist";
    } else if (action === "video_select") {
      videos.current = id; videos.positions[id] ??= 0; videos.playing = false;
      videos.status = "Video selected";
    } else if (action === "video_seek") {
      if (!videos.current) throw Error("select a video first");
      if (typeof position !== "number" || !Number.isFinite(position) || position < 0 || position > 86400) throw Error("seek position must be a finite non-negative number");
      if (player.seek(position)) return previous;
      // Playback can end while the app Worker handles this seek. Save its final
      // checkpoint first so it cannot overwrite the target or get lost on rollback.
      if (player.pending) previous = await consumePlayback(previous);
      videos.positions[videos.current] = position; videos.status = "Seek target set";
    } else if (["video_next","video_previous"].includes(action)) {
      if (!videos.current) throw Error("select a video first");
      const idx = videos.playlist.findIndex(item => item.id === videos.current);
      const step = action === "video_next" ? 1 : -1;
      const next = (idx + step + videos.playlist.length) % videos.playlist.length;
      videos.current = videos.playlist[next].id;
      videos.positions[videos.current] ??= 0; videos.playing = false; videos.status = "Video selected";
    } else if (["video_subtitle", "video_subtitle_file", "video_subtitle_clear"].includes(action)) {
      if (!current) throw Error("Select a video first.");
      if (!player.captions) throw Error("UNSUPPORTED_CAPABILITY · Subtitles are unavailable.");
      if (action === "video_subtitle_clear") {
        delete videos.subtitles[current.id];
        videos.status = "Subtitles cleared";
      } else {
        if (action === "video_subtitle_file") {
          await chooseFile(path, CAPTION_EXTENSIONS, CAPTION_LIMIT);
          text = await library.readHome(path, CAPTION_LIMIT);
        }
        videos.subtitles[current.id] = player.checkedCaptions(text);
        videos.status = "Subtitles loaded";
      }
      const saved = await persistMedia("videos.json", previous, videos);
      if (saved === videos) {
        player.setCaptions(videos.subtitles[current.id]);
        if (action === "video_subtitle_clear") player.setSubtitlesHidden(current.id, false);
      }
      return saved;
    } else if (action === "video_remove") {
      const idx = videos.playlist.findIndex(item => item.id === id);
      if (idx < 0) throw Error("video unavailable");
      videos.playlist.splice(idx, 1);
      delete videos.positions[id]; delete videos.subtitles[id];
      if (videos.current === id) { videos.current = videos.playlist[0]?.id ?? null; videos.playing = false; }
      videos.status = "Video removed";
    } else {
      throw new Error("Operation denied for this provider");
    }
    const saved = await persistMedia("videos.json", previous, videos);
    if (saved === videos && action === "video_remove") player.setSubtitlesHidden(id, false);
    return saved;
  }

  function bookDraftInput(events) {
    const [event] = events;
    if (events.length !== 1 || event.phase !== "target" || event.origin_node_id != null ||
        event.event_type !== "input" || typeof event.text !== "string" || event.value !== event.text ||
        !Number.isSafeInteger(event.input_epoch) || event.input_epoch < 1) return false;
    return event.public_id === "book-text-search" || event.public_id === "book-note-draft";
  }
  function echoesBookEdit(event, action) {
    if (event.public_id === "book-text-search") {
      if (action?.action !== "books_cancel_search" || Object.keys(action).length !== 1) return false;
    } else if (action != null) return false;
    let epoch, value;
    for (const batch of changes[6]) for (const op of batch) {
      if (!Array.isArray(op) || (op[0] === "remove" && op[2] === event.target_node_id)) return false;
      if (op[1] !== event.target_node_id) continue;
      if (op[0] !== "attr") return false;
      if (op[2] === "inputEpoch") epoch = op[3];
      else if (op[2] === "value") value = op[3];
      else return false;
    }
    return epoch === event.input_epoch && value === event.text;
  }
  async function dispatch(events, gesture) {
    if (closed) throw Error("Retired workspace");
    const owner = Math.floor(events[0].target_node_id / NAMESPACE);
    const aux = companionFor(active);
    if (owner !== 0 && (section !== "home" || (owner !== active && owner !== aux))) {
      throw Error("Inactive surface");
    }
    const local = events.map(event => {
      const origin = event.origin_node_id;
      if (event.scene_revision !== revision || !Number.isSafeInteger(event.target_node_id) ||
          Math.floor(event.target_node_id / NAMESPACE) !== owner ||
          (origin != null && (!Number.isSafeInteger(origin) || Math.floor(origin / NAMESPACE) !== owner))) {
        throw Error("Stale or mixed surface input");
      }
      return {...event, target_node_id:event.target_node_id % NAMESPACE,
        origin_node_id:origin == null ? undefined : origin % NAMESPACE, scene_revision:vms[owner].revision};
    });
    // Start this edit's independent reads while Books handles input and
    // drains its action. Only the matching draft echo can consume them.
    // A different action, frame or shelf gets fresh reads after dispatch.
    const frame = owner === 6 && vms[6].bookDraftEcho?.frame;
    const draft = frame && frame.snapshot === books && !stopped(6) && bookDraftInput(local) &&
      !changes.some(batches => batches.length) ? {frame, reads:readBookView()} : undefined;
    collect(owner, await vms[owner].dispatch(local));
    const action = await message(owner, {type:"drain"});
    if (closed) throw Error("Retired workspace");
    if (owner === 1 && readerSite && (action?.action === "review_subscription_site" ||
        action?.action === "review_subscription" || action?.action === "cancel_subscription_refresh")) {
      if (!feedTask && !opmlTask && !opmlBusy && (!task || action.action === "cancel_subscription_refresh")) {
        readerSite.handle(action, events, gesture);
        await updateReader();
      }
      return publish();
    }
    if (owner === 1 && events.length === 1 && events[0].event_type === "rangechange" &&
        (!action || action.action === "title_anchor")) {
      // A layout observation is not navigation. Keep the current input
      // revision for queued wheel events unless a VM changed the scene.
      if (action) await apply(owner, action);
      return changes.some(batches => batches.length) ? publish() : {...frameProof, batches:[]};
    }
    if (owner === 6 && epubImport && events.some(event =>
      event.event_type === "click" && event.public_id !== "book-import")) cancelEpubImport();
    if (action?.action === "books_import" && (owner !== 6 || events.length !== 1 ||
        events[0].phase !== "target" || events[0].origin_node_id != null ||
        events[0].event_type !== "click" || events[0].public_id !== "book-import")) gesture = undefined;
    if (action?.action === "download_home_preview") {
      const event = events[0];
      if (owner !== 3 || events.length !== 1 || event.phase !== "target" || event.origin_node_id != null ||
          event.event_type !== "click" || typeof action.id !== "string" || event.public_id !== `files-download-${action.id}` ||
          Object.keys(action).some(key => key !== "action" && key !== "id")) throw Error("Choose the download directly in Files.");
      startFilesDownload(action.id, gesture);
      return changes.some(batches => batches.length) ? publish(skin, {filesPreviewOnly:true}) : {...frameProof, batches:[]};
    }
    if (action?.action === "preview_home_export" || action?.action === "close_home_preview") {
      const event = events[0];
      const preview = action.action === "preview_home_export";
      const scoped = !preview && typeof action.id === "string";
      const expected = preview ? `file-preview-${action.id}` : scoped ? `file-preview-close-${action.id}` : "file-preview-close";
      if (owner !== 3 || events.length !== 1 || event.phase !== "target" || event.origin_node_id != null ||
          event.event_type !== "click" || event.public_id !== expected) throw Error("Choose a file directly in Files.");
      if (preview) startFilesPreview(action.id, gesture);
      // The pending Cancel button may still be painted when the result
      // arrives. Keep the same close key until the selected PNG is retired.
      else if (scoped ? action.id === (filesOperation?.cancelId ?? filesPreview?.closeId)
                      : !filesOperation && !filesPreview?.closeId) clearFilesPreview();
      return publish(skin, {filesPreviewOnly:true});
    }
    const removalControl = action?.action === "review_shared_text_removal" ? "board-file-remove" :
      action?.action === "confirm_shared_text_removal" ? "board-file-remove-confirm" :
      action?.action === "cancel_shared_text_removal" ? "board-file-remove-cancel" : null;
    if (removalControl) {
      const event = events[0];
      if (owner === 2 && events.length === 1 && event.phase === "target" && event.origin_node_id == null &&
          event.event_type === "click" && event.public_id === removalControl) await handleRemoval(action, gesture);
      return publish();
    }
    let boardFileFocus;
    if (action?.action === "open_shared_text") {
      const first = events[0];
      if (owner !== 3 || events.length !== 1 || first.phase !== "target" || first.origin_node_id != null ||
          first.event_type !== "click" || typeof action.id !== "string" || first.public_id !== `files-open-board-${action.id}` ||
          Object.keys(action).some(key => key !== "action" && key !== "id")) throw Error("Choose the shared text directly in Files.");
      boardFileFocus = await locateSharedText(action.id, gesture);
      if (!boardFileFocus) {
        filesShareReceipt = {status:"unavailable"};
        return publish(skin, {filesPreviewOnly:true});
      }
    }
    if (action?.action === "share_home_export" || action?.action === "set_files_board_sharing") {
      const first = events[0];
      const share = action.action === "share_home_export";
      const target = share ? `files-share-board-${action.id}` : "files-board-sharing-policy";
      if (owner !== 3 || events.length !== 1 || first.phase !== "target" || first.origin_node_id != null ||
          first.event_type !== "click" || first.public_id !== target) throw Error("Choose the Board action directly in Files.");
      if (share) startFilesShare(action.id, gesture);
      else await setFilesSharePolicy(action.generation, gesture);
      return publish(skin, {filesPreviewOnly:true});
    }
    if (action?.action === "review_board_item_removal" || action?.action === "confirm_board_item_removal" ||
        action?.action === "cancel_board_item_removal") {
      await boardItemRemoval(owner, events, action, gesture);
      return publish();
    }
    const locating = action?.action === "images_open_shared";
    if (locating || action?.action === "board_open_snapshot" || action?.action === "board_close_snapshot") {
      const first = events[0], recipient = liveBoardRecipient();
      const opening = action.action !== "board_close_snapshot";
      const target = locating ? "image-open-board-" + action.id :
        opening ? `board-snapshot-${action.kind}-${action.id}` : "board-close-snapshot";
      if (!recipient || owner !== (locating ? 5 : 2) || events.length !== 1 || first.phase !== "target" ||
          first.origin_node_id != null || first.event_type !== "click" || first.public_id !== target ||
          (opening && !locating && (!Object.hasOwn(BOARD_ITEM_TYPES, action.kind) || !boardSnapshotId(action.id))) ||
          (locating && (typeof action.id !== "string" || Object.keys(action).length !== 2 || !gesture?.()))) {
        throw Error("Choose the shared item directly.");
      }
      const focus = locating ? imageSharing?.take(action.id) : undefined;
      if (locating && !focus) return publish();
      const previous = openBoardSnapshot;
      if (opening) {
        const {kind, id} = focus?.pin ?? action;
        const result = await openBoardItem(kind, id, recipient, focus);
        if (liveBoardRecipient() !== recipient || openBoardSnapshot !== previous ||
            (focus && !focus.live())) return publish();
        boardItemError = result.error;
        openBoardSnapshot = result.opened;
        // Only a reread of the same copy may reuse a preview. Always retire
        // the old approval, even if the underlying file remains unchanged.
        if (!focus && result.interrupted && result.error === "failed" && previous?.recipient === recipient &&
            previous.value.kind === kind && previous.value.snapshotId === id) {
          openBoardSnapshot = {recipient, value:previous.value, pin:previous.pin, epoch:crypto.randomUUID()};
        }
      } else {
        boardItemError = openBoardSnapshot = undefined;
      }
      boardItemRemovalStatus = undefined;
      if (focus) {
        active = 2;
        const turn = await publish();
        if (workspace && !failedProviders().includes(NAMES[2])) {
          recent = [NAMES[2], ...recent.filter(name => name !== NAMES[2])].slice(0, 3);
        }
        return turn;
      }
      return publish();
    }
    if (filesOperation) clearFilesPreview();
    if (filesShare) cancelFilesShare();
    if (imageSharing) {
      const shared = await imageSharing.dispatch(owner, events, action, gesture);
      if (shared === "handled") return publish();
      if (shared === "rejected") throw Error("Image share selection changed");
      if (owner === 5 && action) imageSharing.invalidate();
    }
    if (action?.action === "provider_access" || action?.action === "dismiss_provider_access" || action?.action === "retry_builtin_access") {
      const first=events[0], cap=action.capability, change=action.change;
      const expected=action.action === "dismiss_provider_access" ? ["provider-books_collect-cancel","provider-save-cancel","provider-board_edit-cancel","connections-back"]
        : [action.action === "retry_builtin_access" ? "provider-access-retry" : `provider-${cap}-${change}`];
      if (!builtinAccess || !workspace || owner !== 0 || section !== "apps" || events.length !== 1 ||
          first.phase !== "target" || first.origin_node_id != null || first.event_type !== "click" || !expected.includes(first.public_id) ||
          (action.action === "provider_access" && (!(["books_collect","save"].includes(cap) || (cap === "board_edit" && boardEditing)) || !["allow","confirm","revoke"].includes(change)))) {
        throw Error("Choose the connection action directly in Apps.");
      }
      const invoker=vms[0];
      if (cap === "board_edit") {
        try {
          await boardEditing.change(change,invoker);
          status=boardEditing.projection().allowed ? "Board editing allowed." : "Board editing is not allowed.";
        } catch {status="Could not update Board editing. Check access in Apps.";}
        return publish();
      }
      if (action.action === "dismiss_provider_access") boardEditing?.cancel();
      try {
        if (action.action === "dismiss_provider_access") builtinAccess.cancel();
        else if (action.action === "retry_builtin_access") await builtinAccess.reload();
        else if (change === "allow") await builtinAccess.review(cap,invoker);
        else if (change === "confirm") await builtinAccess.confirm(cap,invoker);
        else await builtinAccess.revoke(cap,invoker);
        status=cap ? "App connection · " + (builtinAccess.allowed(cap) ? "Allowed for these built-in releases" : "Not allowed")
          : action.action === "retry_builtin_access" ? "Sharing and saving reloaded." : "Review dismissed.";
      } catch {status="Could not confirm access. Check the connection and retry.";}
      return publish();
    }
    if (action?.action === "board_open_edit" || action?.action === "board_save_edit") {
      const first=events[0], opening=action.action === "board_open_edit";
      try {
        if (!boardEditing || owner !== 2 || events.length !== 1 || first.phase !== "target" ||
            first.origin_node_id != null || first.event_type !== "click" ||
            first.public_id !== (opening ? "board-edit" : "board-edit-save") ||
            editingSource()?.id !== action.id) throw Error("Editing selection changed");
        const view=await boardPage({kind:"use",cursor:action.boardCursor,sequence:action.boardSequence,id:action.id,action:"read"});
        if (!view.accepted || editingSource()?.id !== action.id) throw Error("Editing selection changed");
        if (opening) await boardEditing.open(action); else await boardEditing.save(action);
      } catch {
        if (owner === 2 && !opening) boardEditing?.rejectSave(action);
        status="Could not edit this article copy. Check Board editing access and try again.";
      }
      return publish();
    }
    if (owner===2 && (boardView || action?.boardCursor !== undefined) && ["save_as","remove","read_collected","board_read_excerpt"].includes(action?.action)) {
      try {
        if (!boardView) throw Error("Board view changed");
        const operation=action.action === "save_as" ? "save" : action.action === "remove" ? "remove" : "read";
        const view=await boardPage({kind:"use",cursor:action.boardCursor,sequence:action.boardSequence,id:action.id,action:operation});
        if(!view.accepted){status="Board view changed. Check the selected entry and retry.";return publish();}
      } catch {status="Could not confirm this Board request. Saved entries are unchanged.";return publish();}
    }
    if (action?.action === "follow_activity_task") {
      const review = activityWatch.review !== undefined && activityWatch.review === action.id;
      if (review && !canFollowActivity(owner, events, action)) return publish();
      if (review && !await canReviewUpdate(await checkLocalCopy())) {
        reminder?.discard();
        delete activityWatch.review;
        activityWatch.error = true;
      } else if (followActivity(owner, events, action) && !review) await checkLocalCopy();
      return publish();
    }
    if (owner === 0 && action?.action === "switch_skin") {
      const layout = action.skin === undefined ? (skin === "columns" ? "rows" : "columns") : action.skin;
      return publish(layout);
    }
    if (action?.action === "reset_shell_layout") {
      const [event] = events;
      if (owner !== 0 || !workspace || section !== "settings" || events.length !== 1 ||
          event.phase !== "target" || event.origin_node_id != null || event.event_type !== "click" ||
          event.public_id !== "settings-layout-reset") {
        throw Error("Reset the Shell layout directly in Settings.");
      }
      return publish("columns", {resetLayout:true});
    }
    if (action?.action === "cancel_import" && (owner !== 3 || events.length !== 1 ||
        events[0].phase !== "target" || events[0].origin_node_id != null ||
        events[0].event_type !== "click" || events[0].public_id !== "files-cancel-import")) {
      throw Error("Cancel the selection directly in Files.");
    }
    if (action?.action === "import_files" || action?.action === "open_feed") {
      const reader = action.action === "open_feed";
      const first = events[0];
      if (owner !== (reader ? 1 : 3) || events.length !== 1 ||
          first.phase !== "target" || first.origin_node_id != null || first.event_type !== "click" ||
          first.public_id !== (reader ? "reader-open-feed" : "files-import")) {
        throw Error("File selection requires a direct action on the file button");
      }
    }
    const controls = {save_remote:"save-remote-confirm", check_remote:"file-check-remote",
      webdav_access:"file-webdav-access"};
    if (Object.hasOwn(controls, action?.action) && (owner !== 3 || events.length !== 1 ||
        events[0].phase !== "target" || events[0].origin_node_id != null ||
        events[0].event_type !== "click" || events[0].public_id !== controls[action.action])) {
      gesture = undefined;
    }
    if (action?.action === "books_restore" && (owner !== 6 || events.length !== 1 ||
        events[0].phase !== "target" || events[0].origin_node_id != null ||
        events[0].event_type !== "click" || events[0].public_id !== "book-restore")) {
      gesture = undefined;
    }
    if (action?.action === "books_remove_excerpt" && (owner !== 6 || events.length !== 1 ||
        events[0].phase !== "target" || events[0].origin_node_id != null ||
        events[0].event_type !== "click" || !Number.isSafeInteger(action.index) ||
        events[0].public_id !== "book-excerpt-remove-confirm-" + action.index || !gesture?.())) {
      excerptRemoval = undefined;
      bookNotice = "Choose Confirm removal directly in Books.";
      return publish();
    }
    if (action?.action === "books_collect" && (owner!==6 || events.length!==1 || events[0].phase!=="target" ||
        events[0].origin_node_id!=null || events[0].event_type!=="click" || events[0].public_id!=="book-collect")) {
      throw Error("Choose Add to board directly in Books.");
    }
    if (action?.action === "remove_opml" && (owner !== 1 || events.length !== 1 ||
        events[0].phase !== "target" || events[0].origin_node_id != null ||
        events[0].event_type !== "click" || !Number.isSafeInteger(action.index) ||
        events[0].public_id !== "reader-directory-remove-confirm-" + action.index || !gesture?.())) {
      opmlRemoval = undefined;
      opmlStatus = "Choose Confirm removal directly in Reader.";
      await updateReader();
      return publish();
    }
    const opmlControl={open_opml:"reader-open-opml",confirm_opml:"reader-confirm-opml",cancel_opml:"reader-cancel-opml",export_opml:"reader-export-opml"}[action?.action];
    if (opmlControl && (owner !== 1 || events.length !== 1 || events[0].phase !== "target" ||
        events[0].origin_node_id != null || events[0].event_type !== "click" || events[0].public_id !== opmlControl ||
        (action.action === "open_opml" ? typeof gesture !== "function" : !gesture?.()))) {
      throw Error("Choose the OPML action directly in Reader.");
    }
    if (action?.action === "video_play" && (owner !== 7 || events.length !== 1 ||
        events[0].phase !== "target" || events[0].origin_node_id != null ||
        events[0].event_type !== "click" || events[0].public_id !== "video-play")) {
      gesture = undefined;
    }
    if (action?.action === "launch_installed" || action?.action === "review_installed_access") {
      const first = events[0];
      const review = action.action === "review_installed_access";
      const index = packageReview?.installed.findIndex(app => app.id === action.id && app.enabled && !app.running);
      const item = packageReview?.installed[index];
      const prefix = !review ? "apps-launch-" : action.capability === "storage.app"
        ? "access-storage-" : action.capability === "file.picker" ? "access-feed-" : null;
      if (!item || !workspace || section !== "apps" || owner !== 0 ||
          (review && (!prefix || !item.capabilities.includes(action.capability))) ||
          events.length !== 1 || first.phase !== "target" || first.origin_node_id != null ||
          first.event_type !== "click" || first.public_id !== prefix + index || !gesture?.()) {
        throw Error("Choose the installed app directly from Apps.");
      }
      if (!review) packageReview.launch(item);
      else if (action.capability === "storage.app") packageReview.reviewStorage(item);
      else if (item.canPickFeed && packageReview.reviewPicker) packageReview.reviewPicker(item);
      else item.access = {capability:"file.picker", state:"unsupported"};
      return publish();
    }
    if (action?.action === "manage_apps") {
      const first = events[0];
      if (!packageReview || !workspace || section !== "apps" || owner !== 0 ||
          events.length !== 1 || first.phase !== "target" || first.origin_node_id != null ||
          first.event_type !== "click" || first.public_id !== "apps-manage" || !gesture?.()) {
        throw Error("Open packages directly from Apps.");
      }
      packageReview.show();
      return publish();
    }
    let opened;
    if (boardFileFocus) {
      active = 2;
      opened = NAMES[active];
    } else opened = action && await apply(owner, action, gesture);
    if (!booksVisible()) {
      excerptRemoval = undefined;
      if (epubImport) cancelEpubImport();
    }
    const bookEdit = draft && echoesBookEdit(local[0], action) ? draft : undefined;
    const turn = await publish(skin, {bookEdit, boardFileFocus});
    if (workspace && opened && !failedProviders().includes(opened)) {
      recent = [opened, ...recent.filter(name => name !== opened)].slice(0, 3);
    }
    return turn;
  }

  // Previously signed packages keep their Reader entry. Decide from the
  // actual click bindings emitted by the two VMs, never a filename alone.
  function hasButton(vm, name) {
    const ops = vm.initial.batches.flat();
    const attr = ops.find(op => op[0] === "attr" && op[2] === "id" && op[3] === name);
    return attr && ops.some(op => op[0] === "event" && op[1] === attr[1] && op[2] === "click" && op[3] === true);
  }
  try {
    const bundles = await Promise.all(APPS.map(async (app, index) => {
      if (index === 0) return loadShellBundle(currentShell);
      const bundle = await resources.bundle(app + suffix, AbortSignal.timeout(15000));
      if (bundle.installation !== boot.installation) throw Error("Mixed installation");
      return bundle;
    }));
    manifests = bundles.map(bundle => JSON.parse(bundle.manifest));
    for (const [index, manifest] of manifests.entries()) {
      if (manifest.artifact_id !== (index === 0 ? currentShell : APPS[index]) + ":" + profile) {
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
    vms.forEach((vm,index)=>collect(index,vm.initial));
    await restoreBoard();
    builtinBundles=bundles;
    const identities=Object.fromEntries(APPS.map((role,index)=>[role,builtinIdentity(role,bundles[index])]));
    if (identities.books && !boot.installation && vms[6].initial.batches.some(batch =>
      batch.some(op => op[0] === "attr" && op[2] === "data-books-draft-echo" && op[3] === "v1"))) {
      vms[6].bookDraftEcho = {frame:null};
    }
    if (profile === "release" && !boot.installation && identities["feed-reader"]) bindReaderSite();
    bindBooksRead(identities.books, vms[6]);
    bindFilesRead(identities["file-manager"], vms[3]);
    if (profile === "release" && !boot.installation && identities["staging-board"]) {
      try {
        const protocol = await message(2, {type:"board_item_protocol"});
        if (protocol?.version === 1) {
          const instanceId = crypto.randomUUID(), generation = crypto.randomUUID();
          boardRecipient = Object.freeze({
            image:Object.freeze({instance:vms[2], generation}),
            history:Object.freeze({instanceId, generation}),
            remove:protocol.remove === true && typeof library.boardItems.remove === "function",
          });
          if (boardRecipient.remove) document.addEventListener("visibilitychange", () => {
            if (document.visibilityState === "visible" || !openBoardSnapshot) return;
            openBoardSnapshot.removing?.abort();
            if (openBoardSnapshot.token) {
              openBoardSnapshot.token = undefined;
              wakeBoardSharing();
            }
          }, {signal:vms[2].signal});
        }
      } catch { /* Older Board releases continue with their existing protocols. */ }
      if (boardRecipient && typeof resources.confirmBoardItemShare === "function") {
        const intake = createBoardItemIntake({
          store:{async append(kind, id, data, live, claim, source) {
            const stored = await library.boardItems.append(kind, id, data, live, claim, source, imagePublications.get(data));
            if (stored) wakeBoardSharing();
            return stored;
          }},
          recipient:liveBoardRecipient,
          confirm:(kind, signal, gesture, request) => resources.confirmBoardItemShare({kind, gesture, signal, request}),
        });
        // This closure is supplied by the trusted static site. No VM message
        // can register itself as a source or claim another Board installation.
        if (identities.images && typeof resources.createImageShareAdapter === "function") {
          imageSharing = attachImageSharing(intake);
        }
        resources.bindBoardItemIntake?.(Object.freeze({
          bindImage(source) {
            if (!identities.images) return;
            const actor = vms[5], lifetime = AbortSignal.any([source.lifetime, actor.signal]);
            return intake.bindImage({...source, lifetime, current:() => {
              if (!closed && vms[5] === actor && section === "home" &&
                  (active === 5 || companionFor(active) === 5)) return source.current();
            }});
          },
          bindHistory:intake.bindHistory,
        }));
      }
    }
    if (profile === "release" && !boot.installation && identities["staging-board"] &&
        vms[2].signal instanceof AbortSignal && typeof resources.readBoardFiles === "function") {
      // Copies are private Board data even if Files is unavailable. Delivery
      // and the shortcut back from Files still require both release actors.
      const canSend = identities["file-manager"] && vms[3].signal instanceof AbortSignal &&
        typeof resources.confirmFilesBoardShare === "function" && typeof resources.prepareBoardShare === "function" &&
        typeof resources.filesBoardMessage === "function";
      try {
        const protocol = await message(2, {type:"board_file_text_protocol"});
        if (protocol?.version === 1) filesBoard = Object.freeze({
          sender:canSend ? vms[3] : undefined, recipient:vms[2], openShared:protocol.openShared === true,
          remove:protocol.document === true && protocol.remove === true &&
            typeof resources.prepareBoardRemoval === "function",
        });
        if (filesBoard?.remove) document.addEventListener("visibilitychange", () => {
          if (document.visibilityState !== "visible") retireRemoval();
          wakeBoardSharing();
        }, {signal:vms[2].signal});
      } catch { /* Earlier Board releases retain their existing entry points. */ }
    }
    // Only the standard static release fetch plus successful WASI open supplies
    // this identity. Preview and installed packages cannot borrow these grants.
    if (profile === "release" && !boot.installation && ["shell","feed-reader","staging-board","file-manager","books"].every(role=>identities[role])) {
      builtinAccess=new BuiltinAccess(builtinAccessStore(library),()=>({trusted:!closed,scope:section,identities:Object.fromEntries(APPS.map((role,index)=>[role,builtinIdentity(role,builtinBundles[index])])),
        actors:Object.fromEntries(APPS.map((role,index)=>[role,stopped(index) ? undefined : vms[index]]))}),()=>{if(builtinWakeReady)wake();});
      try {await builtinAccess.initialize();} catch {status="Books connection · Saved access could not be read. Retry in Apps.";}
    }
    if (builtinAccess && resources.boardArticleEdit === true) {
      boardEditing=new BoardEditing(library,()=>{
        if (closed || stopped(1) || stopped(2)) return;
        return identities["feed-reader"].digest + "/" + identities["staging-board"].digest;
      },editingSource,invoker=>workspace && section === "apps" && vms[0] === invoker && !stopped(0));
    }
    workspace = Boolean(hasButton(vms[0], "nav-apps"));
    if (workspace) {
      if (!["nav-reader", "nav-files", "nav-board"].every(id => hasButton(vms[4], id))) {
        throw Error("The Home package does not provide the workspace launchers");
      }
      active = 4;
      try { theme = await readTheme(); }
      catch { prefsError = true; }
    }
    await updateReader();
    const initial = await publish(skin, {initialDeck:currentShell === "shell-deck"});
    // The engine binds its wake owner only after foundation returns. Initial
    // authority discovery is already included in this initial publication.
    builtinWakeReady=true;
    return {
      initial, close, dispatch, recoverStopped, enableTimers,
      checkpoint:checkpointVideo,
      mediaFrame:() => { if (player.active) player.place(); },
      revokeMedia:() => { playbackChanged = true; player.revoke(); },
      saving:() => Boolean(task || importTask || feedTask || readerSite?.busy),
      poll,
      storageUsage:() => library.stats(),
      storageCleanup:async (scope, app) => {
        const res = await library.cleanupCaches(scope, app);
        const refreshed = await publish();
        return { receipt: res, turn: refreshed };
      },
    };
  } catch (error) {
    close();
    throw error;
  }
}
