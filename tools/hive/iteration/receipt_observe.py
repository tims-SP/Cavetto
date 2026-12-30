"""Run stock signed reproduction with diagnostic-only state checks of the private fixture."""
import sys
from pathlib import Path
sys.path.insert(0,'tools/e2e')
p=Path('tools/e2e/run-foundation-cli.py')
s=p.read_text().replace('            path.write_text(json.dumps(record))','''            print("Before removal", sorted(record), "result keys",sorted(saved),"binding keys", sorted(record.get("binding") or {}), flush=True)
            path.write_text(json.dumps(record))''')
s=s.replace('            assert until(receipt) == dict(saved, status="recovered")','''            initial = until(receipt)
            print("first", initial.get("status"), sorted(initial), "fields", [k for k in saved if saved[k]!=initial.get(k)],flush=True)
            if initial != dict(saved, status="recovered"):
                for experiment in range(4):
                    time.sleep(.4)
                    item=receipt()
                    print("later",item and item.get("status"),flush=True)
                for path in (storage.parents[1]/"sandboxes").rglob("last-save.json"):
                    record=json.loads(path.read_text())
                    print("record",sorted(record), (record.get("result") or {}).get("status"),flush=True)
            assert initial == dict(saved,status="recovered")''')
exec(compile(s,str(p),'exec'))
