"""Replay v1 and intentionally broken v2, printing only local stage counters."""
import sys
from pathlib import Path
sys.path.insert(0,'tools/e2e')
p=Path('tools/e2e/run-foundation-cli.py')
s=p.read_text()
a=s.index('    with host():\n',s.index('    if args.references:')+10)
a=s.index('\n    with host():\n',a)
b=s.index('        install.reject_change()',a)
s=s[:a]+'''
    with host():
        print("V1 ready",install.confirmed(1)["active"]["version"], flush=True)
    if install:
'''+s[b:]
s=s[:s.index('        with host():\n            assert install.confirmed(1)["recovery"]')]+'''        print("V2 fault observed",flush=True)
        return

'''+s[s.index('if __name__ == '):]
s=s.replace('            page.on("pageerror"', '''            def posted(res):
                if "/bridge/telemetry" in res.url:
                    obj=json.loads(res.request.post_data)
                    print("POST",res.status,[obj.get(k) for k in ("telemetrySeq","frameSeq","sceneRev","paintedRev")],len(obj.get("hostErrors",[])),flush=True)
            page.on("response",posted)
            page.on("requestfailed",lambda req: print("failed",urlsplit(req.url).path, req.failure,flush=True))
            page.on("pageerror"''')
s=s.replace('                    proof = until(booted, 90)','                    proof = until(booted, 24 if not boots else 12)')
exec(compile(s,str(p),'exec'))
