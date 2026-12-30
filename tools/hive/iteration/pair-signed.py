import sys, io, json, zipfile
from pathlib import Path
sys.path.insert(0,str(Path.cwd()))
from tools.verify_core_targets import check_flow
folder=Path(sys.argv[1])
reports={}
for target,key in [('linux','signed-native'),('web','signed-chromium')]:
    with zipfile.ZipFile(io.BytesIO(),'w') as z:
        for path in (folder/key).rglob('*'):
            if path.is_file() and path.suffix in ('.json','.png'):
                z.write(path,path.relative_to(folder))
        reports[target]=check_flow(z,target,key)
        print(target, {k:reports[target].get(k) for k in ('inputs','screens','verified_launches','host_frame_ms')})
a,b=reports.values()
if not (a["pack_inputs"] and a["pack_inputs"]==b["pack_inputs"] and all(a["pack_inputs"])):
    raise RuntimeError("different signed inputs")
if (folder/'linux.sha').read_text()!=(folder/'web.sha').read_text():
    raise RuntimeError("revision mismatch")
print((folder/'linux.sha').read_text().strip(),'paired checks passed')
(folder/'summary.json').write_text(json.dumps(reports,indent=2)+'\n')
