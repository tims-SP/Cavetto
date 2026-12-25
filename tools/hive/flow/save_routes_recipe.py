"""Contrast supported bundled desktop Save with required registration and real signed mounts."""
from save_routes import REV,A,PATHS,POSITIVE,NEGATIVE,TEST,CMD,change
from delivery import proof,Halt,Invalid,digest
from graph import I
import host_checks,re,subprocess as sp

AUTO_PREPARE=True
ANCHOR='89ef4094fba1a7250c86168262d4022578276f0d'
PREVIOUS='feed-stream-q1'
GOAL='为无签名挂载的内置桌面增加保存授权正例，明确它和显式要求实时确认的区别。'
CONTRACT='仅新增一个测试。保留原有显式确认和签名挂载测试的全部断言。桌面入口撤销、请求、确认并实际保存，出现文件且普通历史只有一项。显式要求实时确认却缺少挂载时仍拒绝普通历史。保留候选之外的复核意见。'
MSG='test(save): cover ordinary bundled desktop confirmation alongside signed saves'
CHECKS={'linux':('cargo:linux','docker:next','linux:display'),'contract':()}
def bundles(s):
    out=re.findall(r'(?m)^[a-f0-9]{64}  dist/(?:staging-board|file-manager)\.js$',s)
    if len(set(out))!=2:raise Halt('missing bundle fingerprints')
    return sorted(out)
def inspect(path,revision,expected,control=False):
    text=path.read_text()
    if not text.startswith('pinned-source='+revision+'\n'+digest(expected.encode())+'  '+A+'\n'):
        raise Halt('wrong tagged checkout')
    for expected in (POSITIVE,NEGATIVE,'workspace_apps_binds_the_signed_receiver_through_save_and_revoke'):
        if expected+' ... ok' not in text:raise Halt('missing branch '+expected)
    if 'test result: ok. 10 passed; 0 failed; 0 ignored;' not in text:raise Halt('missing mount results')
    if control:
        if any(k not in text for k in (POSITIVE+' ... FAILED','0 passed; 1 failed;','CONTROL refused valid ordinary Save as expected')):
            raise Halt('missing counterexample')
    elif ' ... FAILED' in text:raise Halt('unexpected failure')
    return bundles(text)

def baseline(flow):
    if flow.revision!=REV or flow.original[A]!=sp.check_output(['git','show',REV+':'+A],cwd=flow.stage).decode():
        raise Halt('changed original')
    a,b,c=(I/'logs'/('save-routes-trial-'+t+'-linux.log') for t in 'abc')
    before=b.read_text()
    if (bundles(before)!=inspect(c,flow.revision,change(flow.original[A]),True)
        or 'assertion failed: denied.is_err()' not in before or '9 passed; 1 failed;' not in before):
        raise Halt('inconsistent asset or permission trial')
    return dict(summary='同一组打包资源以普通用户运行 10 项通过。独立临时副本误拒内置桌面确认时仅选新例，按预期失败。首次缺资源目录、第二次 root 不能模拟只读写失败，均保留记录。',evidence=list(map(proof,(a,b,c))))

def context(flow):
    return (flow.source(A,731,780)+flow.source(A,816,857)
        +flow.source('crates/cavetto-foundation-host/src/save/admission.rs',62,92))
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+flow.source(A,1008,1080)+'''
选择测试覆盖的行为。只返回 {"bundled":"ordinary|deny","explicit_without_mount":"deny|ordinary","signed":"retain|drop","history":1,"reject":false,"reason":"结合代码给出判定依据"}。'''
def transform(original,d):
    if (d.get('reject') is not False or d.get('bundled')!='ordinary' or d.get('signed')!='retain'
        or d.get('explicit_without_mount')!='deny' or type(d.get('history'))!=int or d['history']!=1):
        raise Invalid('incompatible save branches')
    return {A:change(original[A])}
def check(flow,ctx):
    if ctx.name=='linux':
        path=I/'logs'/('save-routes-'+ctx.token+'.log')
        host_checks.run(flow.stage,path,'desktop-approval',revision=flow.revision,allowed=PATHS,script=CMD)
        assets=inspect(path,flow.revision,change(flow.original[A]))
        return dict(passed=True,summary=dict(approvals_and_mounts=10,as_user='nobody',bundles=assets),evidence=[proof(path)])
    text=(flow.stage/A).read_text()
    if (text.count(TEST)!=1 or text.replace(TEST,'')!=flow.original[A]
        or text.index(TEST)<text.index('#[cfg(test)]\nmod live_save_approval_tests')):
        raise Halt('unexpected change outside test')
    rc,path=flow.execute(ctx,['git','diff','--check','HEAD'])
    return dict(passed=rc==0,summary=dict(test_only=True,retained=NEGATIVE),evidence=[proof(path)])
