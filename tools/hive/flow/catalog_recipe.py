"""Bounded desktop delivery, including a complete signed-app lifecycle on Linux."""
from catalog_trial import TARGET,ORIGIN,patch,TESTS,SCHEDULE
from delivery import I,Halt,Invalid,proof,verify
from agents import digest
from catalog_linux import attempt
from collections import Counter
from pathlib import Path
import re,subprocess as sp

REV='732ed6e6a5795fc7b86a559776d939f3a2cbf431'
PATHS=[TARGET]
GOAL='Apps 在有后台扫描时收到刷新请求，旧扫描结束后只补扫一次。隐藏期间不启动读目录。无请求的慢扫描从结束起完整等待原有两秒。'
CONTRACT='FTR-ECO-005，M5-CATALOG，CMP-HOST-RENDERER。只改桌面入口的读目录时机与同模块测试，已有只读扫描、切换可见性、工作线程、启动复核、失败清空和授权边界保留。Linux 真实宿主验证。'
CHECKS={'clock':('rust-tests:clock',),'desktop':('docker:next','linux:display')}
MSG='fix(desktop): 保留应用目录后台扫描期间收到的刷新请求'
def baseline(flow):
    if sp.check_output(['git','show',ORIGIN+':'+TARGET],cwd=flow.stage).decode()!=flow.original[TARGET]:
        raise Halt('time comparison changed')
    before=I/'logs/flow-scan-prior/run.log'
    if 'requests_during_a_scan_trigger_one_follow_up ... FAILED' not in before.read_text():raise Halt('missing comparison')
    return dict(summary='将原 tick 的截止时间赋值抽出，用可控时钟复现。扫描后 100ms、150ms 收到请求，200ms 扫描完成，下一次仍等待 2 秒。其余两条对照已通过。这里只是时序对照，完整集成另在 Linux 验证。',original=proof(before),source=proof(before.parent/'case.rs'))
def context(flow):
    return '\n'.join(flow.source(TARGET,*v) for v in ((30,39),(284,298),(425,443),(555,641)))
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
决定下一次截止时间如何与运行中的扫描分离。返回 {"deadline":"consume 或 retain","completed":"if_absent 或 replace","spawn_error":"backoff 或 immediate","reject":false,"reason":"对完成、事件合并和失败的结论"}。开始时消耗已有截止值，其后是否应保留新请求？不可行时 reject=true。'''
def transform(original,decision):
    if decision.get('reject') is not False or [decision.get(k) for k in ('deadline','completed','spawn_error')]!=['consume','if_absent','backoff']:
        raise Invalid('unresolved schedule')
    return {TARGET:patch(original[TARGET])}
def check(flow,ctx):
    if ctx.name=='clock':
        txt=(flow.stage/TARGET).read_text()
        if txt.count(TESTS)!=1 or txt.count(SCHEDULE)!=1:raise Halt('different time policy')
        body=txt[txt.index('struct ScanSchedule {'):txt.index('pub(super) struct Desktop {')]
        interval=re.findall(r'(?m)^const INDEX_INTERVAL:.*$',txt)
        if len(interval)!=1:raise Halt('unexpected interval')
        src=flow.folder/(ctx.token+'.rs')
        logfile=src.with_suffix('.log')
        src.write_text('use std::time::{Duration, Instant};\n'+interval[0]+'\n'+body+TESTS)
        with logfile.open('xb') as log:
            exe=src.with_suffix('.bin')
            sp.run(['rustc','--edition=2021','--test',src,'--crate-name','scan_clock','-o',exe],check=True,stdout=log,stderr=sp.STDOUT,timeout=120)
            sp.run([exe],check=True,stdout=log,stderr=sp.STDOUT,timeout=30)
        return dict(passed='3 passed; 0 failed;' in logfile.read_text(),summary={'virtual-clock':3},evidence=[proof(src),proof(logfile)])
    data,log,result=attempt(flow.stage,ctx.revision,'scan-'+ctx.token)
    events=Counter(row['event'] for row in data['events'])
    photos=[]
    for row in data['events']:
        if row['event']!='frame':continue
        name=row['image']
        if not re.fullmatch('[a-zA-Z0-9_-]+[.]png',name):raise Halt('unexpected frame file')
        p=verify(result).parent/name
        if digest(p.read_bytes())!=row['sha256']:raise Halt('frame drift')
        photos.append(proof(p))
    if any(events[k]<n for k,n in {'frame':20,'running-lease-protected':4,'child-reaped':4,'repaired':1,
                                   'updated-selection-rejected-old-pin':1,'closed':1}.items()):raise Halt('partial desktop lifecycle')
    return dict(passed=True,summary={'Linux X11':dict(events),'unit':8,'desktop':data['desktop_sha256'],
                                     'publisher':'existing local e951 SDK kit, checked manifest'},evidence=[log,result,*photos])
