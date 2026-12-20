// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {mkdirSync,mkdtempSync,rmSync,symlinkSync,writeFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import config from "./build.cjs";

const root = mkdtempSync(join(tmpdir(),"cavetto-main-banner-"));
const cwd = join(root,"app");
const outside = join(root,"outside");
try{
  mkdirSync(cwd);
  mkdirSync(outside);
  writeFileSync(join(cwd,"plain.cjs"),"module.exports=1;");
  writeFileSync(join(cwd,"module.mjs"),"export const value=1;");
  writeFileSync(join(cwd,"tla.mjs"),"await Promise.resolve();export const value=1;");
  writeFileSync(join(cwd,"code.js"),"module.exports=1;");
  writeFileSync(join(cwd,"code.ts"),"export const value=1;");
  writeFileSync(join(cwd,"noext"),"module.exports=1;");
  mkdirSync(join(cwd,"dir.cjs"));
  writeFileSync(join(outside,"secret.cjs"),"module.exports=1;");
  symlinkSync(join(outside,"secret.cjs"),join(cwd,"escape.cjs"));
  symlinkSync(outside,join(cwd,"escape-dir"));
  const original=process.cwd();
  process.chdir(cwd);
  try{
    assert.equal(await config.mainBanner([]),"");

    const cjs=await config.mainBanner(["./plain.cjs"]);
    assert.equal(typeof cjs,"string");
    assert.match(cjs,/__cavettoInstallMainEntries/);
    assert.match(cjs,/\[\"\.\/plain\.cjs\",\"commonjs\",function\(exports,require,module,__filename,__dirname\)\{/);

    const mjs=await config.mainBanner(["./module.mjs"]);
    assert.equal(typeof mjs,"string");
    assert.match(mjs,/\[\"\.\/module\.mjs\",\"module\",function\(exports,require,module,__filename,__dirname\)\{/);

    const both=await config.mainBanner(["./plain.cjs","./module.mjs"]);
    assert.match(both,/"\.\/plain\.cjs","commonjs"/);
    assert.match(both,/"\.\/module\.mjs","module"/);

    await assert.rejects(config.mainBanner(["./plain.cjs","./plain.cjs"]),/Duplicate main entry: \.\/plain\.cjs/);
    await assert.rejects(config.mainBanner([join(cwd,"plain.cjs")]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["/tmp/plain.cjs"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["../outside/secret.cjs"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["./../outside/secret.cjs"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["./sub/../plain.cjs"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["././plain.cjs"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["./plain.cjs/"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["plain.cjs"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["./sub//plain.cjs"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner([".\\plain.cjs"]),/Expected a normalized \.\/relative main entry/);
    await assert.rejects(config.mainBanner(["./code.js"]),/Main entry must be \.cjs or \.mjs/);
    await assert.rejects(config.mainBanner(["./code.ts"]),/Main entry must be \.cjs or \.mjs/);
    await assert.rejects(config.mainBanner(["./noext"]),/Main entry must be \.cjs or \.mjs/);
    await assert.rejects(config.mainBanner(["./missing.cjs"]),/Main entry not found/);
    await assert.rejects(config.mainBanner(["./dir.cjs"]),/Main entry must be a file/);
    await assert.rejects(config.mainBanner(["./escape.cjs"]),/Main entry escapes cwd/);
    await assert.rejects(config.mainBanner(["./escape-dir/secret.cjs"]),/Main entry escapes cwd/);
    await assert.rejects(config.mainBanner(["./tla.mjs"]),/Top-level await/);
  }finally{process.chdir(original);}
  console.log(JSON.stringify({status:"PASS"}));
}finally{rmSync(root,{recursive:true,force:true});}
