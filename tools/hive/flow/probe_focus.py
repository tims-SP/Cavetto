"""Offline focus timing experiment. Always execute the pinned test with all original expectations."""
from pathlib import Path
import subprocess as sp
import os,sys
repo=Path(os.environ['I'])/'verified/flow-r2'
src=repo/'tools/e2e/run-web-runtime-resizable.py'
text=src.read_text()
op="    page.keyboard.press('Shift+Tab')\n"
assert text.count(op)==1
probe="""    before_tab=state();page.keyboard.press('Shift+Tab')
    immediate=state()
    TRACE
    now_tab=state()
    print('tab',before_tab.get('focus'),before_tab['frame'],immediate.get('focus'),immediate['frame'],now_tab.get('focus'),now_tab['frame'],flush=True)
"""
if sys.argv[1]=='frame':
    probe=probe.replace("TRACE","settled()")
elif sys.argv[1]=='event':
    probe=probe.replace("TRACE",'''page.wait_for_function("""({snapshot,prev,frame})=>{const s=JSON.parse(snapshot(true));if(s.frameSeq<=frame)return false;const q=[s.gcp.root];while(q.length){const n=q.pop();if(n.states?.focused)return n.id!==prev;q.push(...(n.children??[]))}return false;}""",arg={'snapshot':snapshot,'prev':before_tab.get('focus'),'frame':before_tab['frame']},timeout=2500)''')
else:
    assert sys.argv[1]=='immediate'
    probe=probe.replace("TRACE","pass")
text=text.replace(op,probe)
work=os.environ['I']
sha=(Path(work)/'logs/flow-r2-site.source').read_text().strip()
assert sp.check_output(['git','rev-parse','HEAD'],cwd=repo,text=True).strip()==sha
label='probe-resize-'+sys.argv[1]+'-'+sys.argv[2]
cmd=[work+'/run','dx','bash','-ec','''test "$(cat /tmp/next-revision)" = "$1"; test ! -e "/tmp/$2"; timeout 145s python3 -B -u -c 'import sys;from pathlib import Path;__file__=str(Path("tools/e2e/run-web-runtime-resizable.py").resolve());sys.path.insert(0,str(Path(__file__).parent));exec(compile(sys.stdin.read(),__file__,"exec"))' --site /tmp/flow-r2-site --out "/tmp/$2" --storage OPFS --candidate "$1"''','--',sha,label]
with (Path(work)/'logs'/(label+'.log')).open('x') as out:
    rc=sp.run(cmd,input=text,text=True,stdout=out,stderr=sp.STDOUT).returncode
sp.run([work+'/run','docker','cp','cavetto-p0:/tmp/'+label,work+'/'+label],check=True)
print(label,rc,flush=True)
sys.exit(rc)
