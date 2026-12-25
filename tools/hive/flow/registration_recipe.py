"""Supervised desktop registration pressure. All code and recipes are local and bounded."""
import sys,subprocess as sp
from delivery import proof,digest,Invalid,git
from graph import I,Halt
from registration_change import PATHS,CREATES,M,MOUNT,R,change
from registration_checks import checked,FULL
from registration_lab import baseline as pressure,red
from host_checks import run

AUTO_PREPARE=True
PREVIOUS='project-q1'
ANCHOR='96bc2c4be049d825cbe68ec9698415b7c32a3b8d'
REV=ANCHOR
GOAL='让桌面管理器短暂停读后仍有机会收到最后一次已登记的应用组合，不能要求用户再点一次保存，不能因为补发登记就重试用户写入。'
CONTRACT='FTR-ECO-003 / CTR-APP-ECOSYSTEM-ARCH。仅限 bundled-desktop 的现有 Unix 私有通道。正常回调立即非阻塞发送，拥塞时仅合并尚未送达的最新一对，重试有界且不在界面线程等待。只有实际送达才记录，改变任一代次不得复用上次凭据。无进程退出或未得到有效证据时仍不确认。不得改签名、授权、存储、接收方裁决或用户操作。保留原有单元测试及子进程压力检查。'
MSG='fix(desktop): retry the latest save registration after transient queue pressure'
CHECKS={'linux':('cargo:linux','docker:next'),'contract':()}

def baseline(flow):
    if git(flow.stage,'merge-base',ANCHOR,flow.revision)!=ANCHOR:raise Halt('wrong trial source')
    for k in PATHS:
        if sp.check_output(['git','show',ANCHOR+':'+k],cwd=flow.stage).decode()!=flow.original[k]:raise Halt('registration preimage changed')
    old=I/'logs/pressure-red-a-linux.log'
    new=I/'logs/registration-private-c-linux.log'
    pressure(old.read_text())
    result=checked(new)
    for f,data in ((old,{MOUNT:red(flow.original[MOUNT])}),(new,change(flow.original))):
        text=f.read_text()
        if not text.startswith('pinned-source='+ANCHOR+'\n') or any(digest(v.encode())+'  '+k+'\n' not in text for k,v in data.items()):
            raise Halt('unrelated sender experiment')
    return dict(summary='相同原始源文件的 Linux 实验。已有 2 个测试通过。填满本地通道，在停止接收期间发布两次后再恢复接收，旧实现未送达最后一对，新增断言在预期位置失败。隔离方案在同一测试下通过，另测持续拥塞、重复、切回原组合，以及真实注册保存。'+str(result),evidence=list(map(proof,[old,new])))

def context(flow):
    return (flow.source(M,18,48)+flow.source(M,239,281)+flow.source(M,436,457)+
        flow.source('crates/cavetto-foundation-host/src/lib.rs',2628,2648)+
        flow.source('crates/cavetto-foundation-host/src/save/admission.rs',50,69)+
        flow.source('crates/cavetto-dev-host/tests/registered_save.rs',44,113))

def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+flow.source(MOUNT,80,275)+'''
以上为原实现。设计本次增量，明确正常路径、短暂停读的重试位置与上限、覆盖待发值的规则及失败后能否证明保存。若发现方案不可接受设置 reject=true 并说明原因。仅返回 JSON
{"normal":"immediate 或 delayed","pending":"latest 或 all","retry":"bounded_worker 或 ui_wait 或 none","mark":"after_send 或 after_schedule","repeat_write":false,"change_receiver":false,"reject":false,"reason":"选择依据与必要对照"}'''
def transform(original,obj):
    expected={'normal':'immediate','pending':'latest','retry':'bounded_worker','mark':'after_send',
        'repeat_write':False,'change_receiver':False,'reject':False}
    if (not isinstance(obj,dict) or set(obj)!=set(expected)|{'reason'}
        or any(type(obj[k])!=type(v) or obj[k]!=v for k,v in expected.items()) or
        not isinstance(obj['reason'],str) or not obj['reason'].strip()):raise Invalid('unresolved delivery boundary')
    return change(original)

def check(flow,ctx):
    if ctx.name=='linux':
        log=flow.folder/(ctx.token+'-registered-save.log')
        run(flow.stage,log,'registration',revision=flow.revision,allowed=(*PATHS,*CREATES),script=FULL)
        summary=dict(checked(log),platform='Linux Xvfb, bundled desktop, real signed Save',limits=['Darwin queue behavior not exercised','abrupt process loss before delivery has no additional proof'])
    else:
        rc,log=flow.execute(ctx,[sys.executable,'-B','tools/docs_catalog.py','--check'])
        m=(flow.stage/M).read_text()
        sender=(flow.stage/R).read_text()
        if (rc or 'mod registration;' not in m or 'sender.publish([board, files]);' not in (flow.stage/MOUNT).read_text()
            or 'pub fn ' in sender or 'pub struct ' in sender or 'socket.set_nonblocking(true)?;' not in sender
            or 'Ok(()) => self.sent = Some(pair)' not in sender):
            raise Halt('sender boundary mismatch')
        summary={'catalog':'checked','public_api':'unchanged','scope':list((*PATHS,*CREATES))}
    return dict(passed=True,summary=summary,evidence=[proof(log)])
