// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Worker-only projection of local documents. The parent terminates a slow
// or cancelled selection.
import init, * as host from "./pkg/cavetto_rune_web_host.js";

// Match Rust str::trim in Foundation exports. JS trim drops U+FEFF at field
// edges and leaves U+0085, changing article identity and page offsets.
/** @param {string} value */
function trimField(value) {
  const space = /\p{White_Space}/u;
  let start = 0, end = value.length;
  while (start < end && space.test(value.charAt(start))) start++;
  while (end > start && space.test(value.charAt(end - 1))) end--;
  return value.slice(start, end);
}

/** @param {MessageEvent<{module:WebAssembly.Module,text?:string,mode?:string,catalog?:unknown,name?:string,bytes?:Uint8Array}>} event */
self.onmessage = async ({data}) => {
  try {
    if (!(data?.module instanceof WebAssembly.Module)) throw Error("Missing compiled host module");
    if (data.mode === "epub" && (typeof data.name !== "string" || !(data.bytes instanceof Uint8Array) ||
        !data.bytes.byteLength || data.bytes.byteLength > (32 << 20))) throw Error("Invalid EPUB input");
    await init({module_or_path:data.module});
    if (data.mode === "epub") {
      self.postMessage(JSON.parse(host.parse_local_epub(data.name, data.bytes)));
      return;
    }
    const encoder = new TextEncoder();
    if (data.mode === "preview-opml") {
      self.postMessage(JSON.parse(host.preview_local_opml(encoder.encode(data.text),JSON.stringify(data.catalog))));
      return;
    }
    if (data.mode === "export-opml") {
      self.postMessage(JSON.parse(host.export_local_opml(JSON.stringify(data.catalog), data.name)));
      return;
    }
    const stories = JSON.parse(host.parse_local_feed(encoder.encode(data.text)));
    const records = [];
    const ids = new Set();
    for (const story of stories) {
      const {title} = story;
      const link = trimField(story.link);
      const body = trimField(story.text);
      const text = title + "\n" + (link ? link + "\n" : "") + "\n" + body + "\n";
      const bytes = encoder.encode(text);
      if (bytes.byteLength > (256 << 10)) throw new Error("Article too large");
      const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
      const id = Array.from(digest, value => value.toString(16).padStart(2, "0")).join("");
      if (ids.has(id)) throw new Error("Duplicate article");
      ids.add(id);
      const chars = Array.from(body);
      const pages = [];
      for (let i = 0; i < chars.length; i += 320) pages.push(chars.slice(i, i + 320).join(""));
      records.push({reader:{id, title, pages}, text});
    }
    self.postMessage(records);
  } catch {
    // Never expose a private document in exception messages or console logs.
    self.postMessage(null);
  }
};
