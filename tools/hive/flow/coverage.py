"""Run original project checks. Translate receipts into concrete, source-linked backlog work."""
import json,os,re,sys,subprocess as sp,threading
from collections import Counter
from pathlib import Path
from graph import Flow,Action,Spec,Result,Halt,I,identity
from delivery import proof,verify
from investigate import BASE,send,validate,CONTRACT
from agents import git
from matrix import CASES
from application_cases import APP_TESTS

# Only curated names are executable. The catalogue and remote assessment cannot add commands.
TOPICS={
'M1-REMOUNT':'uikit_remount uikit_remount_trace uikit_anchors',
'M1-CI':'package_interactive verify_and_collect_matrix verify_core_targets platform_verify',
'M2-BOOT':'browser_metrics panel_cost',
'M1-RUNE':'rune_dependencies surface_effects',
'M1-SHELL':'shell_apps foundation_pixels foundation_motion ts.foundation-shell ts.foundation-settings ts.foundation-settings-appearance',
'M2-WORKER':'build_core_web dev_preview_assets package_web',
'M4-VIDEO':'build_media linux_audio ts.foundation-media',
'M1-DEBUG':'linux_debugger x11_supervisor',
'M1-PAINT':'motion_host_baseline ts.motion-watch-sdk',
'M1-SCROLL':'uikit_viewport',
'M1-SAVE':'linux_board_references web_article_pair_removal',
'M1-SELECTION':'image_gallery ts.foundation-image-tags ts.foundation-images-search ts.foundation-images-selection ts.foundation-tag-feedback',
'M1-DISPLAY':'xvfb_renderer linux_desktop_wayland',
'M1-INSTALL':'linux_desktop_packages desktop_release',
'M1-CFG':'android_build_preflight prepare_android_ndk ios_spidermonkey_build mobile_spidermonkey verify_mozjs_prebuilt',
'M1-RECOVERY':'android_upgrade ios_upgrade foundation_access reader_control_expiry ts.shell-connection-recovery',
'M3-SDK':'ts.app-sdk ts.sdk-r1-contract ts.contract-and-parity',
'M3-PICKER':'linux_picker ios_picker',
'M5-SIGN':'signed_notes signed_trial',
'M1-FIND':'ts.workspace-find-keys ts.command-keys',
'M1-CONTEXT':'ts.menu-refresh ts.select-refresh',
'M3-NODE':'node_api_ledger node_stage_a node_worklist',
'M3-TOOLS':'export_trace foundation_replay ts.live-intervention-and-replay-e2e',
'M0-MAP':'agents_md docs_catalog catalog_history ecosystem',
'M1-BEHAVIOR':'ts.uikit-drawer ts.apps-focus ts.redux-property-tests',
'M1-DESKTOP':'linux_desktop linux_desktop_isolated linux_manager',
'M4-APPS':'ts.home-reset ts.history-item-sender',
'M4-MEDIA':'book_fixture',
'M8-IOS':'ios_product ios_simulator ios_bundle',
'M8-MACOS':'macos_package',
'M8-WINDOWS':'windows_launcher',
'M7-RELEASE':'collect_perf_baseline collect_standard_baseline package_core',
}
FILES={item:('tests/ts/run-'+item[3:]+'.ts' if item.startswith('ts.') else 'tools/tests/test_'+item+'.py')
       for items in TOPICS.values() for item in items.split()}
OWNER={item:k for k,items in TOPICS.items() for item in items.split()}
REV='6e496ef3a18a5a5faccebba443548cb1ab0dc21c'
REPO=I/'verified/flow-r2'
def start(name='coverage-r2'):
    sys.path.insert(0,str(I.parent/'phase2'))
    from intake import intake
    repo=REPO
    if git(repo,'rev-parse','HEAD')!=REV or git(repo,'status','--porcelain'):raise Halt('clean snapshot required')
    catalogue=json.loads((repo/'docs/product/catalog.json').read_text())
    pending={i['id']:i for i in intake(catalogue,{'items':[],'asof':None})['pending']}
    if not set(TOPICS)<=pending.keys():raise Halt('catalogue changed')
    if any(not (repo/path).is_file() or (repo/path).is_symlink() for path in FILES.values()):raise Halt('missing case')
    if len(FILES)!=sum(len(v.split()) for v in TOPICS.values()):raise Halt('duplicate case')
    sp.run([I/'prep',name+'-worker','docs/product/catalog.json',*FILES.values()],cwd=repo,env=dict(os.environ,N=str(repo)),check=True,timeout=300)
    folder=I/'logs'/name
    folder.mkdir(exist_ok=True)
    capacity=threading.BoundedSemaphore(4)
    def run(ctx):
        item=ctx.spec.params['case']
        path=FILES[item]
        log=folder/(item+'-'+ctx.token+'.log')
        args=['node','tools/run-ts.mjs',path] if item.startswith('ts.') else [sys.executable,'-B','-m','unittest',path,'-v']
        with capacity,log.open('xb') as output:
            rc=sp.run(args,cwd=repo,env=dict(os.environ,npm_lifecycle_event='test:ts'),timeout=190,stdout=output,stderr=sp.STDOUT).returncode
        text=log.read_text(errors='replace')
        tests=re.search(r'Ran (\d+) tests? in ',text)
        total=1 if item.startswith('ts.') else int(tests[1]) if tests else 0
        ok=rc==0 and total>0 and (item.startswith('ts.') or text.strip().endswith('OK'))
        return Result(dict(case=item,path=path,evidence=proof(log),exit=rc,tests=total,passed=ok))
    def assess(ctx):
        task=ctx.spec.params['task']
        filemap={}
        texts=[]
        for record in ctx.inputs.values():
            verify(record['evidence'])
            p=record['path']
            lines=(repo/p).read_text().splitlines()
            selected=[i for i,s in enumerate(lines) if re.search(r'\b(?:def test_|class |assert[.(]|self\.assert|test\(|throw new Error)',s)]
            if not selected:selected=list(range(min(18,len(lines))))
            quota=max(8,64//len(ctx.inputs))
            if len(selected)>quota:selected=[selected[round(i*(len(selected)-1)/(quota-1))] for i in range(quota)]
            excerpt={j+1:lines[j][:145] for j in selected if len(lines[j].strip())>=5}
            if not excerpt:continue
            filemap[p]=excerpt
            texts.append(f"{p} (本机 exit={record['exit']} 完整通过={record['passed']} 数量={record['tests']})\n"+'\n'.join(f'{k} {v}' for k,v in excerpt.items()))
        issue=pending[task]
        need=next(t for t in catalogue['delivery']['tasks'] if t['id']==task)
        prompt=f"""把实际检查对照交付项。只判断本次结果覆盖的可执行行为。不可把记录读取、单测、桩或模拟器当成真机，不得替代未完成的前置条件。不要修改原状态。仅给一项最有用、能在原断言之外证伪的交付增量。先查是否已有同类断言。
目标 {task} {issue['title']} 需要 {need['acceptance']}。待办 {issue['next']}。上游未决数 {len(issue['blocked_by'])}。
选择实测追加 host、单测追加 test、已有相应局部证据 sufficient、环境前置 environment、原始运行失败 failed。返回 {{"decision":"host/test/sufficient/environment/failed 中一个","path":"完整相对路径","line":正整数,"quote":"该行至少五个连续原文字符","finding":"该测试确实覆盖到哪里","check":"一次最小验证的条件、动作、正反断言","snippet":"仅 test 时可附用现有 API 的增量代码，禁止命令"}}。总计不超280字。以下仅为检查选摘。
""" + '\n'.join(texts)
        obj,meta=send(ctx,repo,prompt,name,'develop')
        answer=validate(obj,filemap,('sufficient','test','host','failed','environment'))
        return Result(dict(task=task,opinion=answer,**meta))
    def verify_outcomes(ctx):
        failed=[r['case'] for r in ctx.inputs.values() if not r.get('passed')]
        if failed:raise Halt('not verified '+','.join(failed))
        return Result(dict(tests=sum(r['tests'] for r in ctx.inputs.values()),cases=len(ctx.inputs),task=ctx.spec.params['task'],scope='original local checks'))
    version=identity([Path(__file__).read_text(),CONTRACT])
    roles={'measure':Action(run,version=version),'map':Action(assess,True,version=version),'accept':Action(verify_outcomes,version=version)}
    flow=Flow(I/'dispatch.db',name,REV,BASE,roles,max_nodes=len(FILES)+len(TOPICS)*2)
    specs=[Spec('run-'+key,'measure',{'case':key},attempts=1) for key in FILES]
    for id,items in TOPICS.items():
        deps=tuple('run-'+key for key in items.split())
        row=pending[id]
        risk=5 if row['status']=='验收失败' else 4 if not row['blocked_by'] and row['effective']==0 else 3 if not row['blocked_by'] else 2
        specs.extend([Spec(k+'-'+id.lower(),k,{'task':id},deps,risk=risk,attempts=2 if k=='map' else 1) for k in ('map','accept')])
    flow.add(specs)
    return flow

if __name__=='__main__':
    results=start().run()
    print(Counter(results.values()))
    raise SystemExit(int(set(results.values())!={'done'}))
