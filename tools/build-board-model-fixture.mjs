// Compile the production Board model for Native permission harnesses. The
// fixture contains no UI mock reducer; Rust checks both source and output digests.
import {build} from "esbuild";
import {readFile, writeFile} from "node:fs/promises";
import {createHash} from "node:crypto";
const digest = data => createHash("sha256").update(data).digest("hex");
const output = "tests/fixtures/board-document.runtime.js";
await build({entryPoints:["apps/foundation/board-document-transport.ts"], outfile:output,
  bundle:true, format:"iife", globalName:"cavettoBoardDocumentFixture", platform:"neutral", target:"es2022", minify:true});
const modules = {};
for (const path of ["apps/foundation/board-document.ts", "apps/foundation/board-document-transport.ts"]) modules[path] = digest(await readFile(path));
await writeFile(output + ".json", JSON.stringify({digest:digest(await readFile(output)), modules}, null, 2) + "\n");
