// Spec: docs/specs/node-compat.md
type Entry = {
  type: string;
  data: {name?: string; message?: string; skip?: boolean | string; todo?: boolean | string; nesting?: number};
};
type Source = Iterable<Entry> | AsyncIterable<Entry>;

export async function* dot(source: Source) {
  for await (const {type} of source) {
    if (type === "test:pass") yield ".";
    if (type === "test:fail") yield "X";
  }
  yield "\n";
}

export async function* tap(source: Source) {
  yield "TAP version 13\n";
  let count = 0;
  for await (const {type, data} of source) {
    if (type === "test:diagnostic") yield "# " + String(data.message).replaceAll("\n", "\n# ") + "\n";
    if (type !== "test:pass" && type !== "test:fail") continue;
    const status = type === "test:pass" ? "ok" : "not ok";
    const directive = data.skip ? " # SKIP" : data.todo ? " # TODO" : "";
    const name = String(data.name).replace(/[\r\n]/g, " ").replaceAll("#", "\\#");
    yield `${status} ${++count} - ${name}${directive}\n`;
  }
  yield "1.." + count + "\n";
}
