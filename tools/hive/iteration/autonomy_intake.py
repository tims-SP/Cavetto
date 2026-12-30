"""One bounded intake of the outstanding queue. Evidence candidates only."""
from agents import *
repo=I/'verified/source-guide'
assert git(repo,'rev-parse','HEAD')=='dbbc0a35eabc4c61500ac69af2cf3ce30b184363'
jobs=[]
paths={'docs/product/catalog.json'}
m='crates/cavetto-dev-host/src/desktop/managed'
s='crates/cavetto-spidermonkey/src/'
f='crates/cavetto-foundation-host/src/'
def add(name,goal,*parts):
    info=[]
    for p,a,b in parts:
        paths.add(p)
        info.append(p+'\n'+'\n'.join((repo/p).read_text().splitlines()[a-1:b]))
    jobs.append((name,'review',goal+' 判断是否真实阻塞及需要的最小局部修补。仅输出 {"finding":"带函数名的判断及依据","change":"必要修复或无","test":"可独立验收的反例","limits":"限制"}，共不超300汉字。','\n'.join(info)))
add('retired','普通桌面重开后，双方身份与原始收据如何核对？外部调用能否误用另一次重启结果？',(m+'.rs',118,165),(m+'/mounted.rs',18,161),(m+'/continuation.rs',95,174))
add('delivery','任务通知被监听和任务结果被读取的契约是否区分？不得将应用业务提交移入宿主。',(s+'native/admission.rs',1,115),(s+'spidermonkey.rs',1095,1139),(s+'spidermonkey.rs',1310,1342))
add('mount','保存挂载缺失分支与普通保存路径，哪些状态实际可达？',(f+'save/admission.rs',34,137),(f+'provider_access.rs',310,374),(f+'provider_access.rs',732,800))
add('stack','对比运行时与发现参数的具体别名差异，核对 stack 与 step。',('crates/cavetto-dev-mcp/src/schema/diagnostics.rs',1,139),('crates/cavetto-runtime/src/lib.rs',1810,1852))
add('kv','私有存储条件写中 expected 的调用者、实现者和比较范围是否一致？',('docs/specs/capability-and-platform.md',39,46),('crates/cavetto-capability-gateway/src/persistence.rs',39,113))
q=json.loads(subprocess.check_output([sys.executable,'-B','tools/docs_catalog.py','--queue'],cwd=repo))
for item in q['tasks']:
    brief={k:item[k] for k in ['id','title','feature','value','status','priority','platforms','dependencies','requirement','acceptance','limits','next','decisions']}
    brief['historical_evidence']=[str(x)[:600] for x in item['evidence'][-2:]]
    jobs.append((item['id'].lower(),'triage','按用户价值与实际阻塞，指出首个可独立交付的增量或最小验证实验。目录为历史记录，不能据此确认现状。禁止扩大任务边界。不提供命令。仅输出 {"outcome":"可观察的交付物","scope":"责任边界","contract":"复用契约","requires":["必要的既有任务ID"],"acceptance":"正反例与通过依据","unknown":"仍需核实","risk":"high|medium|low"}，总计不超过260汉字。',json.dumps(brief,ensure_ascii=False)[:6500]))
print(len(jobs),CONCURRENCY,flush=True)
print(claim_wave('flowintake',sorted(paths),jobs,repo=repo))
