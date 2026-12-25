"""Controlled packed SDK consumer failure and retry experiments."""
import os,subprocess as sp,sys
from pathlib import Path
from graph import I,Halt
from agents import git,digest

A='tools/cavetto-app.ts'
T='tests/ts/run-app-sdk.ts'
PATHS=(A,T)
REV='04eae8fabc12af2156f1f7947fdc3c1dbe459a00'
TRIAL=I/'verified/sdk-init-lab'
FIXTURE=r'''function checkInitRecovery(sdk: string, init: string[]): void {
  const dist = path.join(project, "node_modules/@cavetto/sdk/dist");
  const cli = path.join(dist, "cli.mjs");
  const template = path.join(dist, "notes.tsx");
  const original = fs.readFileSync(template);
  const inject = path.join(scratch, "interrupt.mjs");
  // Limit fault injection to a child running the installed CLI in this scratch directory.
  fs.writeFileSync(inject, `
    import fs from "node:fs/promises";
    import path from "node:path";
    const { open, writeFile } = fs;
    const fault = process.env.CAVETTO_INIT_CASE;
    async function interrupt(file) {
      if (path.basename(file) !== "tsconfig.json") return;
      const base = path.dirname(file);
      if (fault === "edited") {
        await writeFile(path.join(base, "src/main.tsx"), "my changes");
        await writeFile(path.join(base, "draft.txt"), "my draft");
      }
      throw new Error("simulated init interruption");
    }
    fs.writeFile = async (file, ...args) => {
      await interrupt(file);
      return writeFile(file, ...args);
    };
    fs.open = async (file, ...args) => {
      if (fault !== "partial") await interrupt(file);
      const handle = await open(file, ...args);
      if (fault === "partial" && path.basename(file) === "tsconfig.json") {
        const write = handle.write.bind(handle);
        handle.write = (bytes, offset, length, position) => {
          if (offset) throw new Error("simulated init interruption");
          return write(bytes, offset, Math.min(length, 3), position);
        };
      }
      return handle;
    };
  `);
  const run = (name: string, expected?: RegExp, fault = "") => {
    const args = [...(fault ? ["--import", pathToFileURL(inject).href] : []), cli,
      ...init.map(value => value === "notes" ? name : value)];
    const child = spawnSync(process.execPath, args, {
      cwd: scratch, encoding: "utf8", timeout: 30_000,
      env: { ...process.env, CAVETTO_INIT_CASE: fault },
    });
    if (child.error) throw child.error;
    assert.equal(child.status, expected ? 1 : 0, child.stderr);
    if (expected) {
      assert.match(child.stderr, expected);
      assert.doesNotMatch(child.stdout, /Created /);
    }
  };
  const checkRetry = (name: string) => {
    const dir = path.join(scratch, name);
    assert(!fs.existsSync(dir), "Incomplete project blocks retry: " + name);
    run(name);
    assert.deepEqual(fs.readFileSync(path.join(dir, "src/main.tsx")), original);
    const pkg = JSON.parse(fs.readFileSync(path.join(dir, "package.json"), "utf8"));
    assert.equal(path.resolve(dir, pkg.dependencies["@cavetto/sdk"].slice(5)), sdk);
    for (const file of ["tsconfig.json", "cavetto.json", ".gitignore"]) {
      assert(fs.statSync(path.join(dir, file)).size > 0);
    }
  };
  for (const fault of ["partial", "late"]) {
    run(fault, /simulated init interruption/, fault);
    checkRetry(fault);
  }
  run("edited", /simulated init interruption/, "edited");
  const edited = path.join(scratch, "edited");
  assert.deepEqual(fs.readdirSync(edited).sort(), ["draft.txt", "src"]);
  assert.equal(fs.readFileSync(path.join(edited, "src/main.tsx"), "utf8"), "my changes");
  assert.equal(fs.readFileSync(path.join(edited, "draft.txt"), "utf8"), "my draft");
  fs.mkdirSync(path.join(scratch, "empty"));
  run("empty", /EEXIST/);
  assert.deepEqual(fs.readdirSync(path.join(scratch, "empty")), []);
  try {
    fs.unlinkSync(template);
    run("template", /ENOENT/);
    assert(!fs.existsSync(path.join(scratch, "template")));
    fs.writeFileSync(template, "");
    run("template", /empty.*template/i);
  } finally {
    fs.writeFileSync(template, original);
  }
  checkRetry("template");
}

'''

def replace(src,before,after):
    if src.count(before)!=1:raise Halt('SDK input drift')
    return src.replace(before,after)

def tests(source):
    t=replace(source,'import vm from "node:vm";','import { pathToFileURL } from "node:url";\nimport vm from "node:vm";')
    t=replace(t,'try {\n  const location = path.relative(root, scratch);',FIXTURE+'try {\n  const location = path.relative(root, scratch);')
    anchor='  assert(!fs.lstatSync(path.join(project, "node_modules/@cavetto/sdk")).isSymbolicLink());'
    return replace(t,anchor,anchor+'\n  checkInitRecovery(sdk, init);')

def originals():
    if git(TRIAL,'rev-parse','HEAD')!=REV:raise Halt('SDK trial changed')
    return {p:sp.check_output(['git','show',REV+':'+p],cwd=TRIAL).decode() for p in PATHS}

def stage(phase):
    data=originals()
    output={**data,T:tests(data[T])}
    if phase=='green':
        from sdk_init_change import transform
        output[A]=transform(data[A])
    elif phase!='red':raise Halt('unknown trial')
    for p,raw in data.items():
        if (TRIAL/p).is_symlink() or (TRIAL/p).read_text() not in (raw,output[p]):raise Halt('trial edited')
    for p,raw in output.items():
        if (TRIAL/p).read_text()!=raw:(TRIAL/p).write_text(raw)
        print(digest(raw.encode()),' '+p,flush=True)
    print('pinned-source='+REV,flush=True)
    sp.run(['git','diff','--check'],cwd=TRIAL,check=True)
if __name__=='__main__':stage(sys.argv[1])
