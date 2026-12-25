"""Reproduce standalone contract checks on seven group entrypoints in a disposable index."""
import subprocess as sp,tempfile,json
from pathlib import Path
from delivery import replace,git,proof,Halt,I
REV='f43b432f58ebd294c05af6a87f41596ddbc1ee99'
TEST='tests/ts/run-contract-and-parity.ts'
PATHS=(TEST,)
BASE_JS='packages/ui-kit/solid/base.jsx'
REGISTRY='packages/ui-kit/registry.json'
PARITY='tools/tests/test_uikit_parity.mjs'
OLD=('clean','comment','rename','alias','duplicate')
def raw(repo,p):return sp.check_output(['git','show',REV+':'+p],cwd=repo).decode()
def controls(repo,folder,prefix,*,candidate=False):
    test=raw(repo,TEST)
    if candidate:test=patch(test)
    if (git(repo,'rev-parse','HEAD')!=REV or git(repo,'diff','--cached','--name-only')
        or (repo/TEST).read_text()!=test):raise Halt('wrong checkout')
    with tempfile.TemporaryDirectory(prefix='exports-repro-') as name:
        root=Path(name)
        sp.run(['git','checkout-index','--all','--prefix='+str(root)+'/'],cwd=repo,check=True,timeout=100)
        (root/'node_modules').symlink_to(repo/'node_modules',target_is_directory=True)
        (root/TEST).write_text(test)
        output=[]
        def once(tag,args):
            p=folder/(prefix+'-'+tag+'.log')
            with p.open('xb') as out:
                code=sp.run(args,cwd=root,stdout=out,stderr=sp.STDOUT,timeout=170).returncode
            print(tag,code,flush=True)
            output.append((tag,code,proof(p)))
            return code
        if (once('release',['node','tools/build.mjs','--all']) or once('debug',['node','tools/build.mjs','--all','--profile=debug'])):
            raise Halt('bundle preparation')
        original=raw(repo,BASE_JS)
        data=raw(repo,REGISTRY)
        registry=json.loads(data)
        registry['components'][-1]['name']=registry['components'][0]['name']
        for key in OLD:
            change=dict(comment='// Button,',rename='Button as HiddenButton,',alias='Button as Button,').get(key)
            (root/BASE_JS).write_text(replace(original,'  Button,','  '+change) if change else original)
            (root/REGISTRY).write_text(json.dumps(registry) if key=='duplicate' else data)
            summary=root/(key+'.json')
            rc=once(key,['node','tools/run-ts.mjs',TEST,'--out',str(summary)])
            if rc==0:
                s=json.loads(summary.read_text())
                if s['schema']!='cavetto-ts-contract-parity/v1' or s['uikit_components']!=81 or set(s['reactive_workload'])!={'solid'} or set(s['demo_conformance'])!={'solid'}:
                    raise Halt('missing TS report')
            elif summary.exists():raise Halt('spurious TS report')
        return output
if __name__=='__main__':controls(I/'verified/exports-q1',I/'logs','exports-q1-origin')

def patch(source):
    start=source.index('  const readExportSurface = ')
    end=source.index('  const demoResults:',start)
    linked='''  const names = registry.components.map(({ name }: { name: string }) => name).sort();
  assert.equal(new Set(names).size, names.length, "duplicate component in registry");
  for (const [fw, ...files] of exportChecks) {
    // Link the group entry points so comments and local names cannot satisfy an export.
    const result = await build({
      entryPoints: files,
      bundle: true,
      write: false,
      outdir: "out",
      jsx: "preserve",
      format: "esm",
      platform: "neutral",
      conditions: ["browser", "module"],
      metafile: true,
    });
    const exported = Object.values(result.metafile.outputs).flatMap((output) => output.exports);
    assert.deepEqual(exported.sort(), names, fw + " UI Kit exports disagree with registry");
  }

'''
    return replace(source[:start]+linked+source[end:],'import vm from "node:vm";','import vm from "node:vm";\nimport { build } from "esbuild";')
