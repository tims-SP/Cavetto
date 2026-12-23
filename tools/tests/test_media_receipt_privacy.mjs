import assert from "node:assert/strict";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import vm from "node:vm";
import { buildApplication } from "../app-build.mjs";

// Exercise the actual compiled Images/Books controls and Scene mutations.
const tmp = await fs.mkdtemp(path.join(process.env.TMPDIR || os.tmpdir(), "media-receipt-"));
const expected = process.env.EXPECT_RED === "1";
const failures = [];
try {
  for (const app of ["images", "books"]) {
    const output = path.join(tmp, app + ".js");
    await buildApplication({entry:"apps/foundation/" + app + ".tsx",output,
      artifactId:app + ":release",framework:app,profile:"release"});
    const mutations = [];
    const ctx = {console,setTimeout,clearTimeout,queueMicrotask,
      cavettoEmit: batch => mutations.push(batch)};
    vm.runInNewContext(await fs.readFile(output,"utf8"),ctx,{filename:output});
    const valid = app === "images" ? "Documents/images/image-0123456789abcdef.png"
      : "Documents/books/excerpt-0123456789ab.md";
    const cases = [
      {status:"conflict",file:valid},
      {status:"saved",file:valid,bytes:127,sha256:"a".repeat(64),warning:"index_update_failed"},
      ...["/home/SECRET_user/export.png","C:\\SECRET_user\\file.png","https://SECRET_user:p@host/x",
        "Documents/images/../SECRET_user.png","Documents/images/image-0123456789abcdef.png?SECRET_user",
        "Documents/images/image-0123456789abcdef.png\nSECRET_user"].map(file=>({status:"conflict",file})),
      {status:"failed",reason:"SECRET_provider_path",extra:"SECRET_extra"},
    ];
    for (const receipt of cases) {
      mutations.length = 0;
      ctx.__cavettoReceive({type:"state",value:{items:[],shelf:[],available:[],status:"",receipt}});
      await ctx.__cavettoTick();
      const scene = mutations.join("\n");
      if (scene.includes("SECRET_")) failures.push({app,check:"private input reached Scene"});
      if (receipt.file === valid && !scene.includes(valid)) failures.push({app,check:"valid Home path missing"});
    }
  }
  if (expected) assert.ok(failures.length > 0,"baseline should expose malformed receipt metadata");
  else assert.deepEqual(failures,[]);
  console.log(JSON.stringify({phase:expected?"red":"green",failures:failures.length,
    apps:2,casesPerApp:9,passed:true}));
} finally {
  // This test owns only its newly created disposable directory.
  await fs.rm(tmp,{recursive:true,force:true});
}
