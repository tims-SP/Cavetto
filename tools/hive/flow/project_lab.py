"""Check the CLI that a user actually installs, plus the original source-level test."""
from graph import I,Halt,label
from agents import git
from delivery import updated,regular,replace
from pathlib import Path
import subprocess as sp,sys,json
REV='96bc2c4be049d825cbe68ec9698415b7c32a3b8d'
A,T,E=PATHS=('tools/project-dev.mjs','tools/tests/test_project_dev.mjs','tools/e2e/run-web-project.py')
MODULES=('cavetto-board-item-intake.js','cavetto-builtin-access.js')
def changes(s):
    impl=replace(s[A],'  "platforms/web/cavetto-foundation.js",','''  "platforms/web/cavetto-foundation.js",
  "platforms/web/cavetto-board-item-intake.js",
  "platforms/web/cavetto-builtin-access.js",''')
    cases=replace(s[T],'Web preflight requires the isolated chooser and media adapters before building or starting',
        'Web preflight requires Foundation dependencies, the chooser and media adapters before startup')
    cases=replace(cases,'for (const name of ["local-file", "video", "video-static", "video-worker"])',
        'for (const name of ["board-item-intake", "builtin-access", "local-file", "video", "video-static", "video-worker"])')
    test=replace(s[E],'class Project(NotesProject):','''FOUNDATION_DEPENDENCIES = ("cavetto-board-item-intake.js", "cavetto-builtin-access.js")


class Project(NotesProject):''')
    anchor='            "platforms/web/cavetto-foundation.js", "platforms/web/cavetto-video.js",'
    test=replace(test,anchor,anchor+'''
            *("platforms/web/" + name for name in FOUNDATION_DEPENDENCIES),''')
    test=replace(test,'def media_preflight(self):','def web_preflight(self):')
    test=replace(test,'        self.media_preflight()','        self.web_preflight()')
    anchor='            relink.write_text("  ")'
    test=replace(test,anchor,'''            for name in FOUNDATION_DEPENDENCIES:
                module = kit / "platforms/web" / name
                module.unlink()
                rejects(name)
                module.write_bytes(b"")
                rejects("Missing or empty Web asset")
                shutil.copyfile(self.home / "platforms/web" / name, module)
'''+anchor)
    anchor='        self.record("preflight-rejections", missing=[p.name for p in absent],'
    test=replace(test,anchor,anchor+'''
                    missing_and_empty_modules=list(FOUNDATION_DEPENDENCIES),''')
    return {A:impl,T:cases,E:test}

def trial(tag,host):
    repo=I/'verified/project-q1'
    if git(repo,'rev-parse','HEAD')!=REV or git(repo,'status','--porcelain'):raise Halt('wrong fixture')
    baseline={path:regular(repo/path,repo) for path in PATHS}
    edits=changes(baseline)
    def check(code):
        output=I/'logs'/('project-'+label(tag)+'-'+code+'.log')
        with output.open('xb') as log:
            rc=sp.run(['node','--test','--test-reporter=tap',T],cwd=repo,stdout=log,stderr=sp.STDOUT,timeout=140).returncode
        print(code,rc,[r for r in output.read_text().splitlines() if r.startswith(('# tests','# pass','# fail','not ok'))][:5],flush=True)
        return rc
    try:
        updated(repo/T,edits[T])
        if check('red')!=1:raise Halt('negative did not fail')
        for name in (A,E):updated(repo/name,edits[name])
        if check('green'):raise Halt('Node failed')
        if host:
            from project_host import kit
            print(kit(repo,'trial-'+tag)['summary'])
    finally:
        for name in PATHS:
            if regular(repo/name,repo)==edits[name]:updated(repo/name,baseline[name])
if __name__=='__main__':trial(sys.argv[1],len(sys.argv)>2)
