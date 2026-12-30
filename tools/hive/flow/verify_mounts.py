"""Reopen the two original v1 reports with the pinned repository verifier."""
from pathlib import Path
import subprocess as sp,json,zipfile,sys
from source_map import I
from agents import digest
tree=I/'verified/flow-r3'
sys.path.insert(0,str(tree))
from tools.verify_remount import verify_remount_pair,check_remount

def verify(prefix):
    reports={}
    for k,platform in [('native','linux'),('web','web')]:
        d=I/(prefix+'-'+k)
        path=I/'logs'/(prefix+'-'+k+'.zip')
        with zipfile.ZipFile(path,'x',compression=zipfile.ZIP_DEFLATED) as out:
            for f in sorted(d.rglob('*')):
                if f.is_file() and not f.is_symlink():out.write(f,'remount/'+str(f.relative_to(d)))
        with zipfile.ZipFile(path) as archive:
            result=check_remount(archive,platform)
        reports[platform]=dict(remount=result,sha256=digest(path.read_bytes()))
    verify_remount_pair(reports)
    print(json.dumps(reports))
if __name__=='__main__':verify(sys.argv[1])
