// Spec: docs/product/features/FTR-ECO-003-article-save.md
// Worker-only projection of cavetto-host-feeds, matching Foundation's
// plain-text exports. The parent terminates a slow or cancelled selection.
import init, { parse_local_feed } from "./pkg/cavetto_rune_web_host.js";

/** @param {MessageEvent<{module:WebAssembly.Module, text:string}>} event */
self.onmessage = async event => {
  try {
    await init({module_or_path:event.data.module});
    const encoder = new TextEncoder();
    const stories = JSON.parse(parse_local_feed(encoder.encode(event.data.text)));
    const records = [];
    const ids = new Set();
    for (const story of stories) {
      const {title} = story;
      const link = story.link.trim();
      const body = story.text.trim();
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
