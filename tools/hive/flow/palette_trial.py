"""Real scene observations, inspecting app state before a host window is used."""
from delivery import I,replace,updated,Halt,regular
from agents import git
import subprocess as sp
from pathlib import Path
STAGE=I/'verified/palette-trial'
APP='apps/settings-solid/App.tsx'
TEST='tools/tests/test_settings_solid.mjs'
PATHS=[APP,TEST]
FIELDS={
    'tabs':'main-tabs',
    'grid':'audit-table',
    'nav':'audit-pagination',
    'modal':'confirm-dialog',
}
OBSERVE=r'''    const paletteAt = () => ({
      tabs: ctx.__L79.node('main-tabs-settings').attrs.background,
      grid: ctx.__L79.gridHeader().background,
      nav: ctx.__L79.node('audit-pagination-next').attrs.background,
      status: ctx.__L79.node('audit-pagination-status').attrs.color,
    });
    const darkPage = paletteAt();
    await event('theme-toggle-btn');
    assert.equal(pageStatus(), 'Page 2 / 6');
    expectRows(11);
    const lightPage = paletteAt();
    for (const key of Object.keys(darkPage)) {
      assert.notEqual(lightPage[key], darkPage[key], key + ' changes with the page theme');
    }
    await event('theme-toggle-btn');
    assert.deepEqual(paletteAt(), darkPage);
    expectRows(11);

'''
MODAL=r'''    await event('open-dialog-btn');
    const darkPanel = ctx.__L79.node('confirm-dialog').attrs.background;
    await event('dialog-cancel-btn');
    await event('theme-toggle-btn');
    await event('open-dialog-btn');
    assert.notEqual(ctx.__L79.node('confirm-dialog').attrs.background, darkPanel, 'dialog follows the page theme');
    await event('dialog-cancel-btn');
    assert.equal(state.selectedEnv, 'production');
    assert.equal(state.saveState, 'saved');
    assert.equal(state.retryCount, 2);
    await event('theme-toggle-btn');
'''
def assertions(text,checks):
    text=replace(text,'globalThis.__L79={auditPage,node:id=>','globalThis.__L79={auditPage,gridHeader:()=>findById(getRoot(),"audit-table").children.find(n=>n.name==="row").attrs,node:id=>')
    if 'modal' in checks:
        anchor="   if(field==='reset'){\n"
        text=replace(text,anchor,anchor+MODAL)
    if set(checks)-{'modal'}:
        anchor="    expectRows(11);\n\n    await event('main-tabs-settings');"
        script=OBSERVE
        if len(checks)==1:
            script=replace(script,'Object.keys(darkPage)',repr(list(checks)))
        text=replace(text,anchor,"    expectRows(11);\n\n"+script+"    await event('main-tabs-settings');")
    return text

def app(text):
    for key in FIELDS.values():
        attr='id="'+key+'"'
        text=replace(text,attr,attr+' theme={theme()}')
    return text

def experiment(phase):
    if git(STAGE,'status','--porcelain'):raise Halt('dirty trial')
    original={p:regular(STAGE/p,STAGE) for p in PATHS}
    try:
        if phase=='full':updated(STAGE/APP,app(original[APP]))
        for key in (list(FIELDS)+['status'] if phase=='red' else ['all']):
            tests=assertions(original[TEST],[key] if key!='all' else FIELDS)
            updated(STAGE/TEST,tests)
            outfile=I/'logs'/('palette-header-'+phase+'-'+key+'.log')
            with outfile.open('xb') as out:
                code=sp.run(['node',TEST],cwd=STAGE,stdout=out,stderr=sp.STDOUT,timeout=120).returncode
            print(key,code,flush=True)
        if phase=='full':
            with (I/'logs/palette-header-full-types.log').open('xb') as out:
                sp.run(['npm','run','typecheck'],cwd=STAGE,stdout=out,stderr=sp.STDOUT,timeout=275,check=True)
    finally:
        for path in PATHS:updated(STAGE/path,original[path])
if __name__=='__main__':
    experiment('red')
    experiment('full')

def window(label):
    from check_settings import verify_window
    original={p:regular(STAGE/p,STAGE) for p in PATHS}
    if git(STAGE,'status','--porcelain'):raise Halt('expected clean worktree')
    try:
        updated(STAGE/APP,app(original[APP]))
        updated(STAGE/TEST,assertions(original[TEST],FIELDS))
        return verify_window(label,STAGE,revision=git(STAGE,'rev-parse','HEAD'),paths=PATHS,palette=True)
    finally:
        for p in PATHS:updated(STAGE/p,original[p])
