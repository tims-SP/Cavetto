"""A single shared runtime inventory, with Preview-only UI assets added by preview."""
from bridge_trial import CORE,INTERACTIVE,TEST,REV,OLD,revised,replace
from graph import Halt,I
from agents import git
import subprocess as sp
WEB='tools/package_web.py'
COMMON='tools/rune_web_assets.py'
PATHS=(CORE,INTERACTIVE,TEST,WEB,COMMON)
SOURCES=('builtin-access','board-item-intake')
MODULES='''MODULES = ("board-item-intake", "builtin-access", "foundation", "local-file", "spidermonkey", "spidermonkey-worker", "wasi",
           "video", "video-static", "video-worker")'''
def test_cases(src):
    marker='    def test_missing_manifest_or_corrupt_assets_never_publish_a_partial_package(self):'
    return replace(src,marker,'''    def test_web_preview_includes_both_foundation_imports(self):
        # Independent of WEB_ASSETS. A missing import leaves the Core package
        # waiting for its first frame even though the ABI check succeeded.
        web = Path("platforms/web")
        names = ("cavetto-board-item-intake.js", "cavetto-builtin-access.js")
        for name in names:
            (self.root / web / name).write_text(name, encoding="utf-8")
        out = self.root / "Web preview"
        stage("web", out, self.root)
        for name in names:
            with self.subTest(module=name):
                self.assertTrue((out / web / name).is_file(), name)
                self.assertEqual((out / web / name).read_bytes(), name.encode())
                missing = self.root / web / name
                missing.unlink()
                partial = self.root / "incomplete"
                with self.assertRaisesRegex(ValueError, name):
                    stage("web", partial, self.root)
                self.assertFalse(partial.exists())
                missing.write_text(name, encoding="utf-8")

'''+marker)
def common(original):
    before='HOST = "cavetto_rune_web_host"'
    return replace(original,before,before+'''
# Both the static site and Web Preview need the Foundation module graph.
# Preview's own entry points must stay out of the static distribution.
RUNTIME_MODULES = (
    "board-item-intake", "builtin-access", "foundation", "local-file",
    "spidermonkey", "spidermonkey-worker", "wasi", "video", "video-static", "video-worker",
)''')
def add_import(text,old,new):
    if text.count(old)!=2:raise Halt('unexpected import layout')
    return text.replace(old,new)
def preview(original):
    src=add_import(original,'rune_web_assets import copy_rune_assets, video_assets',
                   'rune_web_assets import RUNTIME_MODULES, copy_rune_assets, video_assets')
    return replace(src,'''WEB_ASSETS = ("foundation.js", "local-file.js", "video.js", "video-static.js", "video-worker.js",
              "web-runtime.html", "web-runtime.js", "spidermonkey.js",
              "spidermonkey-worker.js", "wasi.js")''',
'''WEB_ASSETS = tuple(name + ".js" for name in RUNTIME_MODULES) + ("web-runtime.html", "web-runtime.js")''')
def static_site(original):
    src=add_import(original,'rune_web_assets import HOST, copy_rune_assets, verify_binding, video_assets',
                   'rune_web_assets import HOST, RUNTIME_MODULES, copy_rune_assets, verify_binding, video_assets')
    return replace(src,MODULES,'MODULES = RUNTIME_MODULES')
def patch(original):
    new=revised(original)
    return {CORE:preview(new[CORE]),INTERACTIVE:new[INTERACTIVE],TEST:test_cases(new[TEST]),
            WEB:static_site(original[WEB]),COMMON:common(original[COMMON])}

def trial():
    repo=I/'verified/kit-4f49'
    if git(repo,'rev-parse','HEAD')!=OLD:raise Halt('wrong base')
    old={p:sp.check_output(['git','show',OLD+':'+p],cwd=repo).decode() for p in PATHS}
    before={**old,**revised(old)}
    if any((repo/p).read_text()!=before[p] for p in PATHS):raise Halt('scope changed')
    fixed=patch(old)
    for tag,files in [('red',[TEST]),('green',[CORE,COMMON,WEB])]:
        for p in files:(repo/p).write_text(fixed[p])
        with (I/'logs'/('preview-imports-'+tag+'.log')).open('xb') as out:
            code=sp.run(['python3','-B','-m','unittest','-v','tools.tests.test_package_interactive',
                         'tools.tests.test_package_core','tools.tests.test_package_web'],cwd=repo,stdout=out,stderr=sp.STDOUT,timeout=120).returncode
        print(tag,code,flush=True)
        if (tag=='red')!=(code!=0):raise Halt('unexpected assembly result')
