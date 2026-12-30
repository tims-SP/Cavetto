"""Only replay the two checks stopped before the GUI by the absent portal."""
from graph import Halt
from ledger import snapshot
from delivery import verify,verify_all
import json
def restore(name,parent):
    from manager_lane import seal,CASES
    tag=name.removesuffix('-portal')
    build=seal(tag,parent)
    if name==tag:return tag,build,dict(CASES)
    with snapshot() as c:
        rows=c.execute("""SELECT j.result FROM flow_run r JOIN flow_node n ON n.run=r.name JOIN job j USING(id)
              JOIN flow_edge e ON e.child=r.name WHERE r.name=? AND r.revision=? AND r.base=? AND r.state='open'
              AND e.source=? AND j.role='aggregate' AND j.state='done'""",(tag,parent.revision,parent.base,parent.name)).fetchall()
    if len(rows)!=1:raise Halt('missing first observation')
    prior=json.loads(rows[0][0])
    verify_all(prior)
    old=json.loads(verify(prior['evidence']).read_text())
    if (old['revision']!=parent.revision or old['base']!=parent.base or build!=old['build']
        or set(prior['failed'])!={'install','repair'} or set(old['tests'])!=set(CASES)):raise Halt('original manager run changed')
    for key in ('install','repair'):
        item=old['tests'][key]
        if (item['verdict']!='failed' or item['reason']!='tool exit 2'
            or 'GTK portal registration is missing' not in verify(item['evidence'][0]).read_text()):
            raise Halt('unexpected GUI failure')
    build['prior']=prior['evidence']
    return tag,build,{k:CASES[k] for k in ('install','repair')}
