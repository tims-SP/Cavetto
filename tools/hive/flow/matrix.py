"""Reusable, pinned test recipes for the Cavetto checkout. No commands supplied by models."""
from source_map import I
from agents import git, digest, save, task, Invalid, ProviderPaused
from ready import Job, Pool
from pathlib import Path
import re,sys,time,subprocess as sp,threading

NODE = {
 "M1-BEHAVIOR":"uikit_interaction uik_expanded uik_input_otp uikit_parity uikit_calendar",
 "M1-PAINT":"uikit_motion uik_resizable", "M1-CANVAS":"uik_chart uik_codeblock_trace",
 "M1-SCROLL":"uik_data_table uik_data_table_edges carousel_drag",
 "M4-MEDIA":"image_item_sender media_receipt_privacy",
 "M4-APPS":"web_home_widgets web_board_offer web_file_drop web_file_drop_wiring",
 "M2-BOOT":"preview_preparation web_startup", "M1-SAVE":"file_receipt_details files_receipt_disclosure",
 "M3-TOOLS":"preview_recording_capture","M3-STORAGE":"web_app_storage builtin_access",
 "M3-SDK":"sdk_build project_dev", "M2-EDIT":"dev_preview dev_core"
}
CASES={name:topic for topic,names in NODE.items() for name in names.split()}
SLOTS=threading.Semaphore(4)

def source(name):
    if name not in CASES:
        raise ValueError("unknown case")
    return 'tools/tests/test_'+name+'.mjs'

def node_command(name):
    flags=['--experimental-vm-modules'] if name=='web_startup' else []
    # Node 24 defaults to the spec reporter even when redirected. Both the
    # field suite and standalone matrix read TAP counters from this command.
    return ["node",*flags,"--test","--test-reporter=tap",source(name)]

def run_node(repo,name,log):
    if name=='uikit_parity' and not (repo/'dist/settings-solid.debug.js').is_file():
        raise ValueError("build the pinned debug bundle before parity")
    with SLOTS:
        start=time.time()
        try:
            with log.open("xb") as out:
                ret=sp.run(node_command(name),cwd=repo,stdout=out,stderr=sp.STDOUT,timeout=110)
            exit_code=ret.returncode
        except sp.TimeoutExpired:
            exit_code=124
        text=log.read_text(errors='replace')
        totals={k:int(n) for k,n in re.findall(r"(?m)^# (tests|pass|fail|skipped|cancelled|todo) (\d+)$",text)}
        valid=exit_code==0 and totals.get('tests',0)>0 and totals.get('pass')==totals['tests'] and not any(totals.get(k) for k in ('fail','skipped','cancelled','todo'))
        return dict(ok=valid,exit=exit_code,totals=totals,sha256=digest(log.read_bytes()),duration=round(time.time()-start,2))

def assertions(repo,name):
    lines=(repo/source(name)).read_text().splitlines()
    keys=[i for i,l in enumerate(lines) if re.search(r'\b(test\(|assert[.(]|expect\()',l)]
    if not keys: keys=list(range(min(36,len(lines))))
    selects={i for j in keys for i in (j-1,j,j+1) if 0<=i<len(lines)}
    return '\n'.join(f'{i+1} {lines[i][:190]}' for i in sorted(selects))[:6600]

def initial():
    repo=I/'verified/source-guide'
    tag="flowmatrix"
    sha=git(repo,'rev-parse','HEAD')
    if sha!="dbbc0a35eabc4c61500ac69af2cf3ce30b184363" or git(repo,'status','--porcelain'):
        raise ValueError("invalid candidate")
    sp.run([I/'prep',tag+'-worker',*[source(n) for n in CASES]],check=True,cwd=repo,env=dict(__import__('os').environ,N=str(repo)))
    folder=I/'logs'/tag
    folder.mkdir(exist_ok=True)
    if not (repo/'dist/settings-solid.debug.js').is_file():
        sp.run(['node','tools/build.mjs','--all','--profile=debug'],cwd=repo,check=True,timeout=180)
    def create(name):
        key=tag+'-'+name.replace('_','-')
        def check(n):
            report=run_node(repo,name,folder/(name+'.log'))
            report.update(sha=sha,topic=CASES[name],file=source(name))
            save(folder/(name+'.json'),report)
            print(name,report['ok'],report['totals'],flush=True)
            return report
        def probe(n):
            report=(folder/(name+'.json')).read_text()
            title=key+'-review-'+str(n)
            reply=task(title,"test","检查该测试实际可证明的行为和首要遗漏。不要根据名称断言功能已实现或缺失。提出可落地的一条追加测试或证明已有覆盖足够，无代码改动与外部访问。输出 {\"line\":正整数,\"quote\":\"断言原文子串\",\"covers\":\"当前证据\",\"next\":\"最重要的增量或无\",\"check\":\"前置动作和反例预期\",\"needs_host\":true或false}，不超230汉字。",report+'\n'+assertions(repo,name),repo,sha)
            if not reply:raise Invalid('no valid response')
            return {'response':title+'.json','sha':sha}
        return [Job(key,'node',check,attempts=1,version=sha),Job(key+'-review','test',probe,after=(key,),priority=2,version=sha)]
    print(Pool(I/'dispatch.db',[j for name in CASES for j in create(name)]).run())
if __name__=="__main__": initial()
