import sys, json
from pathlib import Path
sys.path.insert(0,'tools/e2e')
import foundation_task
p=Path('tools/e2e/run-foundation-cli.py')
fn=Path(foundation_task.__file__)
s=fn.read_text().replace('    assert result["id"] == task and result["status"] == {"Failed": "UnknownOutcome"}','    print("after-reload",result["id"]==task,result["status"], flush=True)')
exec(compile(s,str(fn),'exec'), foundation_task.__dict__)
s=p.read_text().replace('            assert install.confirmed(1)["recovery"]','''            assert install.confirmed(1)["recovery"]
            if not browser:
                result=json.loads(interruption[1].read_bytes())["snapshot"]
                print("after-recovery",result["id"]==interruption[0],result["status"],flush=True)''')
exec(compile(s,str(p),'exec'))
