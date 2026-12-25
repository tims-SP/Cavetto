"""Read archived files from the two genuine runs through the saved, independent gate."""
from graph import I,label,Halt
from agents import digest,git,save
from delivery import proof
from pathlib import Path
import sys,json,zipfile,subprocess as sp,re

SOURCE='04eae8fabc12af2156f1f7947fdc3c1dbe459a00'
GATE='ecfd62a034dfdd29445341c18865e8b5d40b4ddd'

def gate(root,expected):
    if git(root,'rev-parse','HEAD')!=expected or git(root,'status','--porcelain'):
        raise Halt('gate input changed')
    if any(k=='tools' or k.startswith('tools.') for k in sys.modules):raise Halt('run in a clean process')
    sys.path.insert(0,str(root))
    from tools import verify_remount
    if not Path(verify_remount.__file__).resolve().is_relative_to(root.resolve()):raise Halt('wrong verifier')
    return verify_remount

def archive(prefix,platform):
    src=I/(label(prefix)+'-'+platform)
    dest=I/'logs'/(prefix+'-'+platform+'-pair.zip')
    items={('remount/'+str(f.relative_to(src))):f for f in sorted(src.rglob('*')) if not f.is_symlink() and f.is_file()}
    if 'remount/report.json' not in items:raise Halt('no completed report')
    if not dest.exists():
        with zipfile.ZipFile(dest,'x',compression=zipfile.ZIP_DEFLATED) as out:
            for rel,path in items.items():out.write(path,rel)
    return dest,items

def verify(prefix,cycles,*,use_product=False):
    trusted=gate(I/'verified/project-q1-verify-r1',SOURCE) if use_product else gate(I/'gov',GATE)
    meta=I/'logs'/'rune-04ea-release-a.log'
    built=re.findall(r'(?m)^([0-9a-f]{64})  dist/uikit-showcase.debug.js$',meta.read_text())
    if len(built)!=1 or meta.read_text().strip().splitlines()[-1]!=SOURCE:raise Halt('missing exact build fingerprint')
    records={}
    for name,platform in (('native','linux'),('web','web')):
        path,inputs=archive(prefix,name)
        log=I/'logs'/(prefix+'-'+name+'.log')
        run=log.read_text().splitlines()
        if run[:2]!=[SOURCE,built[0]+'  dist/uikit-showcase.debug.js'] or not any(line.startswith('UIKIT_REMOUNT_PASS:') for line in run):
            raise Halt('unexpected host source')
        with zipfile.ZipFile(path,'r') as z:
            if sorted(z.namelist())!=sorted(inputs) or any(z.read(n)!=p.read_bytes() for n,p in inputs.items()):raise Halt('archive differs from original files')
            result=trusted.check_remount(z,platform)
            report=json.loads(z.read('remount/report.json'))
        if result['cycles']!=cycles or result['bundle_sha256']!=built[0]:raise Halt('unexpected report scope')
        last=report['cycles'][-1]
        tail=last.get('trace') or {}
        records[platform]=dict(remount=result,files=[proof(path),proof(log)],events=len(report['routed_inputs']),
          memory_kib=[r.get('client_tree_rss_kib') for r in report['cycles']],dropped=tail.get('dropped_events'),
          final_frame=last['frames'][-1],backend=report['backend'])
    trusted.verify_remount_pair(records)
    item=dict(source=SOURCE,gate=SOURCE if use_product else GATE,records=records,build=proof(meta),web=proof(I/'logs/rune-04ea-preview-a.log'))
    dest=I/'logs'/(prefix+('-core' if use_product else '-gate')+'.json')
    if dest.exists() and json.loads(dest.read_text())!=item:raise Halt('different verification exists')
    save(dest,item)
    for k,r in records.items():print(k,r['remount'],'inputs',r['events'],'buffer rollover',r['dropped'])
    return item
if __name__=='__main__':verify(sys.argv[1],int(sys.argv[2]),use_product='--product' in sys.argv)
