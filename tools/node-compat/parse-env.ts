// Spec: docs/specs/node-compat.md
import {received} from "./argument-errors.ts";

export function parseEnv(content: string) {
  if (typeof content !== "string") {
    throw Object.assign(new TypeError('The "content" argument must be of type string. Received '+received(content)),
      {code: "ERR_INVALID_ARG_TYPE"});
  }
  const text = content.replaceAll("\r", "");
  const result: Record<string, string> = {};
  function endLine(start: number) {
    const nl = text.indexOf("\n", start);
    return nl === -1 ? text.length : nl;
  }
  for (let i = 0; i < text.length;) {
    const start = i;
    const end = endLine(start);
    i = end+1;
    const line = text.slice(start, end);
    const split = line.indexOf("=");
    if (split < 1 || line.trimStart().startsWith("#")) continue;
    const key = line.slice(0, split).trim().replace(/^export[ \t]+/, "");
    if (!key || key === "__proto__") continue;
    let offset = start + split + 1;
    while (text[offset] === " " || text[offset] === "\t") offset++;
    const quote = text[offset];
    if (quote === "'" || quote === '"' || quote === "`") {
      const close = text.indexOf(quote, offset+1);
      if (close !== -1) {
        const value = text.slice(offset+1, close);
        result[key] = quote === '"' ? value.replaceAll("\\n", "\n") : value;
        i = endLine(close+1)+1;
        continue;
      }
    }
    result[key] = text.slice(offset, end).split("#", 1)[0]!.trimEnd();
  }
  return result;
}
