"""Verify the exact first candidate, including the dependency and non-dependency paths."""
from exports_recipe import REV,PATHS,TEST,PARITY,BASE_JS,GOAL,CONTRACT,MSG,CHECKS,OK,baseline,context,transform,check as previous
from exports_lab import controls,raw,patch
from delivery import proof,replace,I,Halt,git
from pathlib import Path
import subprocess as sp,tempfile
def verify_public(flow,ctx):
    stage=flow.stage
    if git(stage,'diff','--cached','--name-only') or (stage/TEST).read_text()!=patch(raw(stage,TEST)):
        raise Halt('unexpected source')
    rows=[]
    with tempfile.TemporaryDirectory(prefix='uikit-exports-') as tmp:
        root=Path(tmp)
        sp.run(['git','checkout-index','--all','--prefix='+str(root)+'/'],cwd=stage,check=True,timeout=100)
        (root/'node_modules').symlink_to(stage/'node_modules',target_is_directory=True)
        def run(key,args,code,marker=''):
            log=flow.folder/(ctx.token+'-'+key+'.log')
            with log.open('xb') as out:
                rc=sp.run(args,cwd=root,timeout=180,stdout=out,stderr=sp.STDOUT).returncode
            txt=log.read_text()
            if rc!=code or marker not in txt or (code and (OK in txt or 'ERR_ASSERTION' not in txt)):
                raise Halt('unexpected '+key)
            rows.append(proof(log))
        run('release',['node','tools/build.mjs','--all'],0)
        run('debug',['node','tools/build.mjs','--all','--profile=debug'],0)
        run('public',['node',PARITY],0,'UI_KIT_EXPORTS_81_SOLID_OK')
        (root/BASE_JS).write_text(replace(raw(stage,BASE_JS),'  Kbd,','  Kbd as InternalKbd,'))
        argv=['node','tools/run-ts.mjs',TEST]
        run('kbd-old',argv,0,OK)
        (root/TEST).write_text((stage/TEST).read_text())
        run('kbd-change',argv,1,'UI Kit exports disagree with registry')
    return dict(passed=True,summary={'public':'built release and debug, ran original two public entry tests and scenes',
        'Kbd as InternalKbd':'original TS accepts, modified TS detects export name mismatch'},evidence=rows)
def check(flow,ctx):
    if ctx.name=='types':return previous(flow,ctx)
    if ctx.name=='public':return verify_public(flow,ctx)
    outcomes=controls(flow.stage,flow.folder,ctx.token,candidate=True)
    if [rc for _,rc,_ in outcomes]!=[0,0,0,1,1,0,1]:raise Halt('TS controls failed')
    linker='No matching export in "packages/ui-kit/solid/base.jsx" for import "Button"'
    markers={'clean':OK,'alias':OK,'rename':linker,'comment':linker,'duplicate':'duplicate component in registry'}
    for key,rc,row in outcomes[2:]:
        text=(I/row['path']).read_text()
        if (markers[key] not in text or (rc and OK in text)
            or (key in ('rename','comment') and 'packages/ui-kit/solid/inputs.tsx' not in text)
            or (key=='duplicate' and 'ERR_ASSERTION' not in text)):raise Halt('wrong TS diagnostic')
    return dict(passed=True,summary={'standalone':'release + debug. Normal and same-name alias pass both workloads. Removing Button or renaming it fails at the import in inputs.tsx. Duplicated registry rejected by assertion.',
        'codes':{k:rc for k,rc,_ in outcomes}},evidence=[row for _,_,row in outcomes])
