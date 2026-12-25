"""Let an independent worker specify ownership and invariants, then validate the complete patch."""
from graph import I,Halt
from delivery import proof,digest,Invalid
from host_checks import run
from intent_lab import REV,F,R,U,T,D,PATHS,inspect,controls,CMD,NEGATIVE
from intent_change import changed
import re,sys
GOAL='让 Reader 两种安装过渡的确认不能互换，资源授权、站点确认和取消读取有独立且类型明确的绑定，保留当前目录、实时主体和原生回执的有效性检查。'
CONTRACT='FTR-ECO-003、CTR-APP-ECOSYSTEM-ARCH。缩小旧 feed.rs 混合边界。既有 L6 组装层只适配当前主体、宿主能力和已绘制操作，业务留在应用，Core 和 Gateway 继续裁决。保留公开 API、按钮标识、错误类别和离线快照，原生对话框逐次确认。仅同代取消，新的安装不得继承注册和传输。不改策略、底层库及历史测试断言。Linux 证据限 Xvfb，不能代替移动真机。'
MSG='refactor(reader): separate upgrade gestures and generation-bound resource requests'
CHECKS={'linux':('cargo:linux','docker:next'),'contract':()}

def stamps(text,files):
    return all(digest(s.encode())+'  '+p+'\n' in text for p,s in files.items())

def baseline(flow):
    names=['original','display','portal','bundled','exp1','exp2','exp3','exp4']
    paths=[I/'logs'/('reader-intents-'+suffix+'.log') for suffix in names]
    if any('pinned-source='+REV not in p.read_text() for p in paths):raise Halt('baseline mismatch')
    if (inspect(paths[3])!=29 or inspect(paths[-1])!=29 or len(controls(paths[-1]))!=2 or
        not stamps(paths[3].read_text(),{k:v for k,v in flow.original.items() if k!=D}) or
        not stamps(paths[-1].read_text(),changed(flow.original))):raise Halt('missing controls')
    return dict(summary='旧版单独编译的 Linux 测试缺少编辑器包及平台文件选择。联合实际 bundled-desktop、两套应用包、隔离 Xvfb 和 D-Bus，28 个 Reader 用例、1 个原生选择手势用例和 2 个 TS 套件通过。第一次候选未处理 iOS 借用，已调整。最终预实验在同一环境通过。两份临时副本分别放宽版本确认，新增的错配断言在预期位置失败。',evidence=list(map(proof,paths)))

def context(flow):
    return (flow.source('crates/cavetto-foundation-host/src/workspace.rs',418,436)+
        flow.source('crates/cavetto-dev-host/src/sm_host/desktop/resource_dialog.rs',82,99)+
        flow.source('crates/cavetto-dev-host/src/sm_host/desktop/resource_dialog.rs',128,145))
def proposal(flow,prior):
    return prior['summary']+'\n'+flow.source(F,36,87)+flow.source(F,424,459)+flow.source(U,37,72)+flow.source(R,12,34)+'''
独立判断当前意图应分配给哪些既有模块，列出跨代该保留和清空的内容。upgrade 表示现有安装过渡适配边界，resources 表示已注册来源和交付，feed 是公共入口。升级时只有平台自身能否显示原生确认框不依赖挂载。拒绝变更可设 reject 为 true。只返回 JSON {"install_owner":"upgrade 或 feed","request_owner":"resources 或 feed","payload":"typed 或 json","retain":["native_review 等选项"],"clear":["registrations","transfer"],"match_installed_version":true,"separate_confirmations":true,"reject":false,"reason":"依据与必要的负例"}。'''
def transform(original,obj):
    if (obj.get('install_owner')!='upgrade' or obj.get('request_owner')!='resources' or obj.get('payload')!='typed'
        or obj.get('retain')!=['native_review'] or sorted(obj.get('clear',[]))!=['registrations','transfer']
        or obj.get('match_installed_version') is not True or obj.get('separate_confirmations') is not True
        or obj.get('reject') is not False or not obj.get('reason')):raise Invalid('unresolved ownership or transition')
    return changed(original)

def check(flow,ctx):
    if ctx.name=='linux':
        log=flow.folder/(ctx.token+'-reader-host.log')
        run(flow.stage,log,'reader',revision=REV,allowed=PATHS,script=CMD+NEGATIVE)
        count=inspect(log)
        if count!=29:raise Halt('Reader suite drift')
        outcomes=controls(log)
        summary={'Linux arm64':'Xvfb D-Bus and bundled desktop, real dialog gestures, release VM',
                 'rust':count,'typescript':['reader-subscriptions','reader-online-subscriptions'],
                 'expected_negative_failures':outcomes,'untested':['other targets','physical devices','live network delivery']}
    else:
        rc,log=flow.execute(ctx,[sys.executable,'-B','tools/docs_catalog.py','--check'])
        f,r,u,t,d=[(flow.stage/k).read_text() for k in PATHS]
        if (rc or any(marker in f for marker in ('ReviewUpdate','ConfirmUpdate','native_review:','registrations:',
             'transfer:','Intent::StopRead','Intent::Site','self.payload["source"]','self.payload["request"]'))
             or 'pub fn site_change' not in r or 'pub fn cancel_read' not in r or
             'fn for_next_generation' not in r or 'resources.for_next_generation()' not in u):
            raise Halt('invalid request handoff')
        summary={'catalog':'checked','public_api':'site_change, cancel_read retained','scope':list(PATHS)}
    return dict(passed=True,summary=summary,evidence=[proof(log)])
