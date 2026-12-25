"""Do not claim a selection from a status-only capability probe."""
import json
from attachment_lab import U,A,T,REV,PATHS,change
from attachment_window import window_check
from graph import I,Halt
from delivery import proof,Invalid
GOAL='Settings 的附件入口不得伪造已选文件。请求被拒绝、取消、忙、未完成或没有宿主能力时，应显示明确反馈并保留上一次合法文件名。'
CONTRACT='FTR-UIK-006。保持两个现有入口与调用次数。仅已通过原有校验的 file.drop 接收可更新名字，文件内容不进入页面、检查器或存储。保留 Showcase 未指定主题的行为，Settings 使用页面主题的 outline 小按钮。本次不扩大授权，不新增拖放入口，不把订阅源 pickText 当配置文件选择器。'
MSG='fix(settings): preserve the received attachment when the file picker is unavailable'
CHECKS={'mac':('npm:settings',),'window':('docker:next','linux:display')}

def baseline(flow):
    base=I/'logs'/'attachment-b-red.log'
    data=json.loads(base.read_text())
    bad=[v for v in data['checks'] if not v['passed']]
    if len(bad)!=1 or bad[0]['field']!='attachment' or 'config-backup' not in bad[0]['error']:
        raise Halt('expected original false filename')
    if 'setAttachmentName("config-backup.json")' not in flow.original[A]:raise Halt('different application')
    return dict(summary='同版本旧实现仅添加场景测试，Capabilities 中模拟拒绝，返回 Settings 仍显示 config-backup.json，原六组通过。Linux 与浏览器的实际能力都返回 denied。',evidence=[proof(base)])

def context(flow):
    return '\n'.join([flow.source(A,60,67),flow.source(A,109,154),flow.source(A,265,306),
                      flow.source(U,59,71),flow.source(U,389,420),flow.source(T,14,18)])

def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
已知宿主 pick 返回状态，没有文件名。遵循现有能力与场景契约，判断是否接受这项变更并选择具体方案。仅返回 {"filename":"validated_drop|probe_status|placeholder","on_failure":"preserve|clear","appearance":"theme_when_provided|fixed","expose_bytes":false,"reject":false,"reason":"具体方案与行为依据"}。若方案不安全或材料不足请明确拒绝。'''

def transform(original,decision):
    if (decision.get('reject') is not False or decision.get('filename')!='validated_drop' or
        decision.get('on_failure')!='preserve' or decision.get('expose_bytes') is not False or
        decision.get('appearance')!='theme_when_provided'):
        raise Invalid('attachment scope unresolved')
    return change(original)
def check(flow,ctx):
    if ctx.name=='mac':
        cmd=['bash','-ec','node tools/tests/test_settings_solid.mjs && node tools/tests/test_settings_redux.mjs && node tools/tests/test_web_file_drop.mjs && node tools/tests/test_web_file_drop_wiring.mjs && npm run typecheck']
        rc,log=flow.execute(ctx,cmd,timeout=490)
        return dict(passed=rc==0,evidence=[proof(log)],summary=dict(macOS=['compiled Solid and Redux settings','drop and lifetime fixtures','workspace typecheck']))
    return window_check(ctx.token,flow.stage,revision=ctx.revision)
