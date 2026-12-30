"""Isolate transport outcomes without changing the Reader parser or delivery."""
from response_lab import REV,TEST,APP,PATHS,FUNC,revised,variants,RUN
from delivery import Halt,Invalid,I,proof,digest,git
from host_checks import run
import subprocess as sp
GOAL='确认只带截断标记或读取字节数不符时，已保存文章仍可阅读，缓存与更新前逐字节相同。相同的合法 Atom 正文在正确元数据下可正常提交。'
CONTRACT='FTR-ECO-003，只改 Foundation Host 的已有离线资源交付集成测试。保留真实 Release VM、Gateway、原有冲突、404、非法格式、重开及修订断言。无 HTTP 调用。每个对照只改变一项条件，不更改生产规则。'
MSG='test(reader): 分别验证截断响应与字节数不符时保留已保存正文'
CHECKS={'linux':('cargo:linux','docker:next'),'format':()}
def hashes(flow):
    src=sp.check_output(['git','show',flow.revision+':'+APP],cwd=flow.stage).decode()
    s={'original':digest(src.encode())}
    for tag,name in [('truncated','response.truncated'),('mismatch','response.bytes_read != response.body.len()')]:
        marker='            || '+name+'\n'
        if src.count(marker)!=1:raise Halt('incompatible guard')
        s[tag]=digest(src.replace(marker,'').encode())
    return s
def baseline(flow):
    path=I/'logs/response-ab75-original.log'
    log=path.read_text()
    if 'pinned-source='+flow.revision not in log or variants(log)!=hashes(flow):raise Halt('no matched control')
    return dict(summary='旧版真实 Release 集成测试独立运行。原版通过。仅去掉截断标记判断，或仅去掉读取字节数判断，原测试仍通过。旧 partial 同时提供无法解析的正文。另有有效的 Atom 在后续 retry 得到可观察的不同标题和正文。',evidence=[proof(path)])
def context(flow):
    return flow.source(TEST,50,65)+flow.source(TEST,138,235)+flow.source(APP,253,277)
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
为每种错误构造最小正反例。必须保留后续的成功重试，区分先前值与本次错误替换的内容。选择正文（用于重试的新 atom、原有旧 response 或 invalid 无效文档），以及需要单独改变的传输字段清单，拒绝时是否核对缓存字节。仅返回 {"body":"atom 或 response 或 invalid","fields":["Rust 字段名"],"verify_bytes":true,"reject":false,"reason":"断言、正确对照和可达性依据"}。'''
def transform(original,d):
    if (d.get('body')!='atom' or sorted(d.get('fields',[]))!=['bytes_read','truncated']
         or d.get('verify_bytes') is not True or d.get('reject') is not False):
        raise Invalid('insufficient isolation of transport controls')
    return revised(original)
def check(flow,ctx):
    if ctx.name=='format':
        rc,log=flow.execute(ctx,['rustfmt','--edition','2021','--check',TEST])
        if rc:raise Halt('rustfmt '+log.name)
        return dict(passed=True,summary={'rustfmt':'target checked'},evidence=[proof(log)])
    log=flow.folder/(ctx.token+'-vm.log')
    run(flow.stage,log,'resource',revision=REV,allowed=PATHS,script=RUN)
    if variants(log.read_text(),True)!=hashes(flow):raise Halt('source did not match registered variants')
    return dict(passed=True,summary={'target':FUNC,'platform':'Linux release VM and Gateway, offline fixture',
        'normal':'1 passed, 0 failed, 0 ignored','independent_controls':['without truncated check cache bytes changed at partial',
        'without length check cache bytes changed at mismatch']},evidence=[proof(log)])
