"""Compare publication identity across a real release retry without changing app data."""
import sys
from pathlib import Path
entry=Path('tools/e2e/run-foundation-cli.py').resolve()
sys.path.insert(0,str(entry.parent))
body=entry.read_text()
marker='        assert until(receipt)["status"] == "conflict"\n        assert read_file(file) == preserved'
assert body.count(marker)==1
body=body.replace(marker,'        collision=until(receipt)\n        assert collision["status"] == "conflict"\n        assert read_file(file) == preserved')
def add(previous,extra):
    global body
    if body.count(previous)!=1:raise ValueError('unexpected runner')
    body=body.replace(previous,previous+'\n'+extra)
add('                verify_native_recovery(interruption, saved, click, node, receipt, until)',
'''                def published(label):
                    p=interruption[3]
                    v=p.read_bytes()
                    print('OBSERVATION',label,v==interruption[4],json.loads(v)['result'].get('status'),flush=True)
                    return v
                published('reloaded')''')
add('        assert node("skin-switch")["name"] == ("Top tabs v1" if install else "Top tabs")',
'''        before_exit=published('before_exit')
        assert json.loads(before_exit)['result']==collision
        print('PRE_EXIT_MATCH True',flush=True)''')
add('                native_recovery = verify_restarted_task(interruption)',
'''                after=published('restarted')
                print('CROSS_RESTART',before_exit==after,flush=True)
                with tempfile.TemporaryDirectory() as trial:
                    altered=Path(trial)/'last-save.json'
                    altered.write_bytes(after+b" ")
                    try:
                        assert altered.read_bytes() == before_exit
                    except AssertionError:
                        print('NEW_CHECK rejected',flush=True)
                    try:
                        other=verify_restarted_task((*interruption[:3],altered,interruption[4]))
                    except AssertionError:
                        print('CHANGED_COPY rejected',flush=True)
                    else:
                        print('CHANGED_COPY accepted',other.get('publication_unchanged'),flush=True)''')
exec(compile(body,str(entry),'exec'),dict(__name__='__main__',__file__=str(entry),__package__=None))
