"""Cavetto local foreground controller. Use hive flow --help."""
import argparse,sys,subprocess as sp,os,json,sqlite3,time,contextlib
from collections import Counter
from graph import I,LIMIT,Halt,label,encode
from ledger import report,transition,catalog,batch_plan,DB,snapshot
from station import Plan,Registry,Station,declare,inspect_task,audit_proofs
from agents import git,N
from investigate import BASE

def display(value):
    print(json.dumps(value,ensure_ascii=False,indent=2,allow_nan=False))

def frontier_options(parser):
    group=parser.add_mutually_exclusive_group()
    group.add_argument('--width',type=int,metavar='N',help='每组目标用例数，默认 25，同一主题保持完整')
    group.add_argument('--auto-width',dest='width',action='store_const',const='auto',
                       help='仅与 --auto 配合。在相同检出预算和可派范围内平衡新组用例数')
    workers=parser.add_mutually_exclusive_group()
    workers.add_argument('--workers',type=int,metavar='N',help=f'每组本地回归并发上限，范围 1 到 {LIMIT}')
    workers.add_argument('--auto-workers',action='store_true',
                         help='仅与 --auto 配合。按本机可用 CPU 数设置每组本地回归的并发上限')
    parser.add_argument('--local-ready',action='store_true',
                        help='仅与 --auto 配合。新建回归时，缺少已知必需工具的主题整体延期，目前检查 Xcode')
    parser.add_argument('--cargo-first',action='store_true',
                        help='仅与 --auto 配合。在普通组将挤占首个 Rust 组预算时优先登记该 Rust 组')
    parser.add_argument('--group-proposals',action='store_true',
                        help='与 --auto --auto-width --propose 配合。首批同优先级主题可换序以合并提案')

def automatic_options(args,groups):
    """Pin one local worker count for selection, admission and all refills."""
    from frontier import effective_workers
    return dict(groups=groups,topics=tuple(args.topic),width=args.width if args.width is not None else 25,
                workers=effective_workers() if args.auto_workers else args.workers,
                triage=args.triage,propose=args.propose,local_ready=args.local_ready,cargo_first=args.cargo_first,
                group_proposals=args.group_proposals)

def comparison(parser):
    parser.add_argument('--prior-inbox',action='append',default=[],metavar='FILE',
                        help='按从旧到新指定的公开实施快照逐组排除输入未变的已回复组，不能与 --since 混用')
    parser.add_argument('--since',metavar='COMMIT',help='按祖先提交的完整编号筛选有输入变化的实施组，保留当前版验收范围')

def parser():
    p=argparse.ArgumentParser(prog='hive flow',description='Cavetto 本地调度与验收，前台按需运行')
    sub=p.add_subparsers(dest='action')
    def command(word,h):return sub.add_parser(word,help=h,description=h)
    s=command('status','按版本展示调度状态与验收结果')
    s.add_argument('--run');s.add_argument('--json',action='store_true')
    s=command('throughput','只读汇总同版节点、回归效率与独立意见')
    s.add_argument('--revision',help='完整的 40 位小写提交号，省略时读取当前 HEAD')
    s.add_argument('--run', action='append', default=[], help='只统计指定的同版批次，可重复指定')
    s.add_argument('--json',action='store_true')
    s=command('plan','按风险、可解除阻塞数以及关键路径查看待办')
    comparison(s)
    s.add_argument('--batches',action='store_true',help='按功能、风险、工作性质和前置条件汇总交接，不派工')
    s.add_argument('--ready',action='store_true')
    s.add_argument('--json',action='store_true')
    command('show','查看单个任务的依据、依赖和尝试记录').add_argument('task')
    s=command('proposals','只读核对实施草稿或提案、复核和同版回归，默认隐藏模型原文')
    s.add_argument('name',help='提案批次名')
    s.add_argument('--prior-inbox',action='append',default=[],metavar='FILE',
                   help='汇总时加入明确指定的历史实施批次公开快照，可重复指定')
    s.add_argument('--json',action='store_true',help='以 JSON 输出摘要，普通提案查询默认已是 JSON')
    detail=s.add_mutually_exclusive_group()
    detail.add_argument('--summary',action='store_true',help='按任务显示实施组的回执、可提前复核的建议和目录进度')
    detail.add_argument('--case',help='显式查看当前干净提交的单项本机草稿，内容未经执行')
    detail.add_argument('--drafts',action='store_true',help='仅限当前实施批次，按风险一次读取已核对来源的本机草稿，不执行改动')
    detail.add_argument('--diffs',action='store_true',help='只读预览本机实施草稿的净差异、上下文与文件摘要')
    command('verify','重新计算回执文件摘要，不代表产品验收通过').add_argument('name',nargs='?')
    command('board','原子更新离线看板')
    s=command('decisions','只列当前异常、旧版复核和待补平台，不显示模型原文')
    view=s.add_mutually_exclusive_group()
    view.add_argument('--history',action='store_true')
    view.add_argument('--major',action='store_true',help='仅列当前版本的产品决策与人工复核，不改变完整待办')
    s.add_argument('--json',action='store_true')
    s=command('frontier','按风险和可解除阻塞数选取同版未登记回归，并联动证据复核')
    action=s.add_mutually_exclusive_group()
    action.add_argument('--apply',action='store_true',help='将回归和独立研判一起登记，默认只展示')
    action.add_argument('--auto',action='store_true',help='只预览同版待复核、可接续和可新建的批次，不登记或启动')
    s.add_argument('--triage', action='store_true', help='仅与 --auto 配合。空余一组可拆分尚无回归入口的就绪主题')
    s.add_argument('--propose', action='store_true', help='仅与 --auto 配合。空余一组可为就绪主题预览源码提案和独立复核')
    action.add_argument('--run-local',action='store_true',help='先接续同版未完成组，再按风险开新组。只执行本地回归，复核留在队列')
    s.add_argument('--seconds',type=int,help='前台执行时长，到时停止领取新任务')
    s.add_argument('--board',action='store_true',help='执行期间更新离线看板')
    s.add_argument('--topic',action='append',default=[],help='限定可派发的功能，可重复')
    frontier_options(s)
    s.add_argument('--groups',type=int,default=1,help='一次登记 1 到 4 组')
    s.add_argument('--no-linux',action='store_true',help='不启用 Linux 补验')
    command('test','执行调度器离线回归')
    command('probe','发送一次无项目材料的模型连接检查，不领取任务')
    command('live','使用选定的模型会话执行已登记工作或按风险选取回归')
    for key,h in (('pause','停止新领取，保留进行中的租约'),('supersede','废弃该批次后续领取及迟到结果')):
        command(key,h).add_argument('name')
    for key,h in (('queue','登记固定版本及已注册的验收范围'),('run','登记并执行该批次，与已登记就绪工作共享预算'),
                  ('resume','重新连接已登记的批次并继续运行'),('drain','处理本地已登记且未暂停的任务，空闲即退出')):
        s=command(key,h)
        if key in ('run','queue'):
            s.add_argument('name')
            s.add_argument('--workers',type=int,help='指定本地回归批次的并发上限，默认 5，仍受全局容量和资源互斥约束')
            s.add_argument('--revision',help='默认使用当前候选的完整提交号')
            s.add_argument('--linux',action='store_true',help='将允许的跳过项派往版本一致的 Linux 容器')
            s.add_argument('--topic',action='append',default=[],metavar='M1-SAVE')
            variant=s.add_mutually_exclusive_group()
            if key=='queue':
                comparison(s)
                s.add_argument('--case',action='append',default=[],metavar='UNIT',
                    help='仅派发指定的已登记实施组，可重复。须在 --topic 和 --since 选定的范围内')
                s.add_argument('--source-only',action='store_true',
                    help='仅为 --develop 登记源码提案。live 须显式选择同一模式，不产生验收证据')
                s.add_argument('--prepare-master',action='store_true',
                    help='仅用于新建 --develop 批次，在登记前完成主控架构预检，live 仍独立检查实施席')
                variant.add_argument('--develop',action='store_true',
                    help='按生产模块连续实施。默认选全部已注册就绪范围，可用 --topic 限定；用 live 执行')
            variant.add_argument('--focus',action='store_true',help='只使用本机注册的独立研判任务集')
            variant.add_argument('--delivery',action='store_true',help='登记固定范围与版本的本地交接流程，使用 live 执行')
            variant.add_argument('--contrast',action='store_true',help='运行临时应用副本上的边界对照，不修改产品')
            variant.add_argument('--assess',metavar='FIELD',help='按指定回归的真实结果分别核对目录验收与正反控制')
            variant.add_argument('--host',metavar='FIELD',help='在同版已核验发行包运行 Linux 桌面和正式 Web 场景')
            variant.add_argument('--manager',metavar='FIELD',help='在同版 Linux 发行程序验证目录调度、安装画面、窄窗与修复')
            variant.add_argument('--routes',metavar='FIELD',help='按回归源版本拆分可启动的产品目录工作，支持 --topic 缩小范围')
            s.add_argument('--with-focus',action='append',default=[])
            s.add_argument('--after',action='append',default=[],help='要求先通过指定同版批次，可重复')
        if key=='resume':
            s.add_argument('names',nargs='+')
            s.add_argument('--retry',action='store_true',help='仅在预算内复试传输错误')
        if key!='queue':
            s.add_argument('--seconds',type=int,help='到时停止领取并等待在途任务完成')
            s.add_argument('--board',action='store_true',help='运行时更新离线看板')
    return p

def publish():
    from dashboard import export
    return export(report())

def print_timing(scope,timing):
    if not timing or timing.get('calls') is None:
        print(scope,'缺少计时记录')
        return
    if not timing['calls']:
        print(scope,'暂无符合条件的调用')
        return
    def metric(key,unit=''):
        value=timing.get(key)
        if value is None:return '—'
        digits='<0.001' if 0<value<.001 else f'{value:,.3f}'.rstrip('0').rstrip('.')
        return digits+unit
    print(scope,timing['calls'],'次  时间窗',metric('window_seconds',' 秒'),
          '忙碌',metric('busy_seconds',' 秒'),'P95',metric('p95',' 秒'))
    print('  累计空档',metric('idle_seconds',' 秒'),'最长空档',metric('longest_gap_seconds',' 秒'),
          '忙碌占比',metric('busy_percent','%'))
    print('  平均并发',metric('mean_active'),'重叠峰值',metric('peak'),'峰值累计',metric('peak_seconds',' 秒'))


def status(a):
    v=report(run=getattr(a,'run',None))
    if getattr(a,'json',False):display(v);return
    from decisions import admission_waits, ADMISSION_ACTIONS
    print('候选',v['revision'],' 基线',v['base'])
    print('全局有效租约 %s/%s  待回收 %s  历史租约峰值 %s'%(
        v['active'],v['limit'],v['expired'],v['lease_peak']))
    provider=v['provider']
    print(provider['name'],provider['model'],'模型租约',provider['leases'],'其他租约',v['active']-provider['leases'])
    print('本库已结束的调用（至少 0.2 秒，含失败）  从首次开始到最后结束，平均并发含空档')
    print_timing('全部模型',v.get('timing'))
    print_timing('本模型标签',provider.get('timing'))
    if v['provider']['failures']:
        label_text={'rolling':'5 小时额度','weekly':'周额度','monthly':'月额度'}.get(provider.get('meter'),provider.get('cause','429'))
        next_check=time.strftime('%Y-%m-%d %H:%M:%S %Z',time.localtime(provider['until']))
        print('模型通道',label_text,'恢复探测中' if provider['probing'] else '共享退避中，最早探测时间 '+next_check)
    dispatch=v.get('dispatch')
    if dispatch:
        if dispatch['no_pending']:print('所选队列暂无待派节点')
        if dispatch['unobserved']:print('尚无近期调度依据',dispatch['unobserved'],'项')
        for reason,count in dispatch['waits'].items():
            print('等待调度',count,'项，'+ADMISSION_ACTIONS[reason])
        for vote,count in dispatch['pressure'].items():
            label_text={'pressure_cpu':'CPU','pressure_memory':'内存','pressure_process':'进程'}[vote]
            print('其中',count,'项等待容量时本前台记录到'+label_text+'压力')
    print('任务目录',len(v['catalog']),dict(Counter(x['ready'] for x in v['catalog'])))
    for name,plan in v.get('unstarted_development',{}).items():
        state='实施待启动' if plan['revision']==v['revision'] else '旧版实施未开始'
        print(f"{name:22} {plan['revision'][:10]}  {state}",*plan['topics'])
    for row in v['groups']:
        text=' '.join(f'{k}={n}' for k,n in row['counts'].items())
        print(f"{row['name']:22} {row['revision'][:10]}  {row['stage']:11} {text} 租约峰值={row['lease_peak']}")
        if row.get('outcome'):print('  ',encode(row['outcome']))
        if row.get('supplement'):print('  已由同版补验',row['supplement'])
        if row['review_changes']:print('  分片建议复查',row['review_changes'])
        for action,keys in admission_waits(v,row):
            print(f'  {len(keys)} 项{action}。')

def print_batches(plan):
    labels={'diagnose':'验收排错','verify':'集中验证','analyze':'确认不确定性','implement':'业务实施'}
    print('提交',plan['revision'],'共',len(plan['batches']),'批',plan['task_count'],'项，回归入口不代表验收通过')
    if 'since' in plan:print('实施范围对照',plan['since'])
    work=plan['workload']
    print('可派实施',work['groups'],'组，涉及',work['tasks'],'项交付任务')
    if outside:=plan.get('outside_workload'):
        reasons={**labels,'dependencies':'等待前置任务','environment':'缺少平台',
                 'invalid_scope':'实施范围需调整','unchanged':'全部实施组输入未变','unregistered':'未登记实施组'}
        print('本轮未选入实施',sum(map(len,outside.values())),'项')
        for reason,keys in outside.items():
            print('  ',reasons[reason],len(keys),'项',*keys)
    if 'unchanged' in plan:
        print('对照所给快照，本轮可派组的入选原因')
        for kind,title in [('unseen','快照未登记'),('missing','末次缺回执'),('recheck','已有回复需重核')]:
            cases=plan['selection_reasons'][kind]
            print('  ',title,len(cases),'组',*cases)
        print('输入未变，保留原回复供处理',len(plan['unchanged']),'组')
        for key,visit in sorted(plan['unchanged'].items()):
            print('  ',visit['task'],key,visit['develop'],visit['name'],visit['revision'])
    for i,b in enumerate(plan['batches'],1):
        state={'ready':'可启动','dependencies':'待前置','environment':'缺平台'}[b['ready']]
        if b['ready']=='dependencies' and b['environment']:state+='、缺平台'
        print(f"{i}.",state,labels[b['work']],b['domain'],b['feature'],b['title'],'风险',b['risk'])
        if b['blocked_by']:print('   等待',*b['blocked_by'])
        if b['contracts']:print('   接口',*b['contracts'])
        if b['spec_path']:print('   规范',b['spec_path'])
        for t in b['tasks']:
            print('  #'+str(t['rank']),t['id'],t['title'],t['priority'],t['status'],t['platforms'],t['source'])
            print('    价值',t['value'],'要求',t['contract'])
            print('    验收',t['acceptance'])
            print('    下一步',t['next'],'限制',t['limits'])
            print('    关键路径',t['critical'],'下游',t['downstream'],'可解除',*(t['unlocks'] or ['无']))
        if b['implementation']:print('   可派实施',*(f'{k}（{len(v)}）' for k,v in b['implementation'].items()))
        for k,v in b['implementation_issues'].items():print('   实施范围需调整',k,v)
        if b['regressions']:print('   回归主题',*(f'{k}（{len(v)}）' for k,v in b['regressions'].items()))
        if b['missing_regressions']:print('   缺少回归入口',*b['missing_regressions'])

def main(args=None):
    args=sys.argv[1:] if args is None else args
    if args and args[0]=='live':
        import live
        return live.main(args[1:])
    a=parser().parse_args(args)
    if a.action == 'probe':
        from model_session import provider
        from capacity import ProviderPaused
        from engine import probe_provider
        try:
            provider.unlock()
            probe_provider(login_probe=True)
        except ProviderPaused as exc:
            print(provider.PROVIDER, 'paused', exc.cause, file=sys.stderr)
            return 2
        except (RuntimeError, OSError, sp.TimeoutExpired):
            print(provider.PROVIDER, 'unavailable, check installation and login', file=sys.stderr)
            return 2
        finally:
            provider.close()
        print(provider.PROVIDER, provider.MODEL, 'ready')
        return 0
    if not a.action or a.action=='status':status(a);return 0
    if a.action=='throughput':
        import throughput
        data=throughput.report(DB,a.revision,runs=a.run)
        if a.json:display(data)
        else:print(throughput.render(data))
        return 0
    if a.action=='plan':
        if a.since is not None and not a.batches:raise Halt('--since requires plan --batches')
        if a.prior_inbox and not a.batches:raise Halt('--prior-inbox requires plan --batches')
        if a.batches:
            batches=batch_plan(ready=a.ready,since=a.since,prior=a.prior_inbox)
            if a.json:display(batches)
            else:print_batches(batches)
            return 0
        items=[t for t in catalog() if not a.ready or t['ready']=='ready']
        if a.json:display(items)
        else:
            for t in items:
                print(t['id'],t['ready'],'风险',t['risk'],'可解除',len(t['unlocks']),'路径',t['critical'],t['title'])
        return 0
    if a.action=='show':display(inspect_task(a.task));return 0
    if a.action=='proposals':
        from proposal_inbox import inspect_batch
        if a.prior_inbox and not a.summary:
            raise Halt('--prior-inbox requires --summary')
        data=inspect_batch(a.name,a.case,drafts=a.drafts,diffs=a.diffs,summary=a.summary)
        if a.summary:
            from development_summary import summarize, render
            data=summarize(data,a.prior_inbox)
            if not a.json:
                print(render(data))
                return 0
        display(data)
        return 0
    if a.action=='decisions':
        from decisions import inbox,preflight_reviews
        data=report(include_catalog=False)
        rows=[t for t in inbox(data) if a.history or t['stage']!='history']
        if a.major:
            rows=[t for t in rows if t['current'] and t['stage'] in ('decision','review')]
        rows.extend(preflight_reviews(data,I))
        if a.json:display(rows)
        else:
            for t in rows:
                print(t['label'],t['batch'],t['revision'][:10],t['title'],','.join(t['keys']),
                      '→',t['follow'] or ','.join(t['blocked']) or '—')
                if t['label']=='等待调度':print('  ',t['summary'])
        return 0
    if a.action=='frontier':
        from frontier import frontier, local_batches
        if a.width is None:a.width=25
        if a.width=='auto' and not a.auto:raise Halt('--auto-width requires --auto')
        if a.auto_workers and not a.auto:raise Halt('--auto-workers requires --auto')
        if a.local_ready and not a.auto:raise Halt('--local-ready requires --auto')
        if a.cargo_first and not a.auto:raise Halt('--cargo-first requires --auto')
        if a.group_proposals and not (a.auto and a.width=='auto' and a.propose):
            raise Halt('--group-proposals requires --auto --auto-width --propose')
        if a.propose and not a.auto:
            raise Halt('--propose requires --auto')
        if a.triage and not a.auto:
            raise Halt('--triage requires --auto')
        if a.auto:
            from frontier import autonomous
            if a.board or a.seconds is not None or a.no_linux:
                raise Halt('--auto previews the same scope as live --auto')
            display(autonomous(**automatic_options(a,a.groups)))
            return 0
        if not a.run_local:
            if a.workers is not None or a.seconds is not None or a.board:
                raise Halt('--workers, --seconds and --board require --run-local')
            display(frontier(apply=a.apply,topics=a.topic,width=a.width,groups=a.groups,linux=not a.no_linux))
            return 0
        if a.seconds is not None and not 0<a.seconds<=86400:raise Halt('invalid duration')
        selection=local_batches(topics=a.topic,width=a.width,groups=a.groups,workers=a.workers,linux=not a.no_linux)
        fields=selection['fields']
        result=None
        if fields:
            with contextlib.redirect_stdout(sys.stderr):
                result=Station().run(fields,seconds=a.seconds,publish=publish if a.board else None)
        elif a.board:publish()
        display(dict(selection=selection,local=result))
        # Reservations may denote paused, failed or differently scoped work.
        # A no-op is distinguishable from both an executed failure and a pass.
        return int(not result['finished']) if fields else 2
    if a.action=='verify':
        proof=audit_proofs(a.name);display(proof);return int(not proof['passed'])
    if a.action=='board':print(publish());return 0
    if a.action in ('pause','supersede'):
        print(label(a.name),transition(DB,a.name,a.action));return 0
    if a.action=='test':
        for path in [I,I.parent/'flow']:
            rc=sp.run([sys.executable,'-B','-m','unittest','discover'],cwd=path).returncode
            if rc:return rc
        return 0
    if getattr(a,'seconds',None) is not None and not 0<a.seconds<=86400:raise Halt('invalid duration')
    names=[]
    if a.action in ('queue','run'):
        if getattr(a,'since',None) is not None and not a.develop:raise Halt('--since requires queue --develop')
        if getattr(a,'prior_inbox',None) and not a.develop:raise Halt('--prior-inbox requires queue --develop')
        if getattr(a,'case',None) and not a.develop:raise Halt('--case requires queue --develop')
        if getattr(a,'prepare_master',False) and not a.develop:raise Halt('--prepare-master requires queue --develop')
        if getattr(a,'source_only',False) and (not a.develop or a.prepare_master):
            raise Halt('--source-only requires queue --develop without --prepare-master')
        if getattr(a,'develop',False):
            if a.workers is not None or a.linux or a.after or a.with_focus or a.revision:
                raise Halt('--develop uses current production sources with optional --topic, --since and --case')
            from development import plan
            started=time.monotonic()
            workload={}
            unchanged={}
            unavailable={}
            p=plan(a.name,git(N,'rev-parse','HEAD'),a.topic,since=a.since,cases=a.case,workload=workload,
                   prior=a.prior_inbox,unchanged=unchanged,source_only=a.source_only,unavailable=unavailable)
            if a.prepare_master:
                coverage,master_check={},{}
                declare(p,prepare_master=True,coverage=coverage,master_check=master_check)
            else:
                declare(p)
            elapsed=round(time.monotonic()-started,6)
            result=dict(queued=[p.name],revision=p.revision,topics=p.topics,waiting=Registry().blocked(),
                        workload=workload,queue_seconds=elapsed)
            if p.source_only:result.update(source_only=True)
            if unavailable:result['unavailable']=unavailable
            if a.prepare_master:result.update(master_prepared=True,context=coverage,master_check=master_check)
            if a.prior_inbox:result['unchanged']=unchanged
            if p.since is not None:result['since']=p.since
            if p.cases:result['cases']=p.cases
            display(result)
            return 0
        if a.workers is not None and any((a.contrast,a.focus,a.delivery,a.assess,a.host,a.manager,a.routes)):
            raise Halt('--workers is only available for local regression batches')
        from focus import REGISTRY
        ids=[a.name,*a.with_focus] if a.focus else a.with_focus
        if not set(ids)<=REGISTRY.keys() or (a.focus and (a.revision or a.linux or a.topic)):raise Halt('unknown or modified fixed portfolio')
        plans=[Plan(k,REGISTRY[k][1],'focus',after=a.after if k==a.name else ()) for k in ids]
        if a.manager:
            if a.revision or a.linux or a.after or a.topic:raise Halt('manager requires sealed artifacts and a tested field')
            from manager_lane import plan
            plans.insert(0,plan(a.name,Registry().load(a.manager)))
        elif a.host:
            if a.revision or a.linux or a.after or a.topic:raise Halt('host profiles use sealed builds and a tested source')
            from host_lane import plan
            plans.insert(0,plan(a.name,Registry().load(a.host)))
        elif a.routes:
            if a.revision or a.linux or a.after:raise Halt('routes use a pinned field snapshot')
            from catalog_routes import plan
            plans.insert(0,plan(a.name,Registry().load(a.routes),a.topic))
        elif a.assess:
            if a.topic or a.revision or a.linux or a.after:raise Halt('assessment inherits the source suite')
            from field_intake import make
            plans.insert(0,make(a.name,Registry().load(a.assess)))
        elif a.delivery:
            if a.topic or a.revision or a.linux:raise Halt('delivery scope is fixed')
            from recipes import plan
            plans.insert(0,plan(a.name,a.after))
        elif not a.focus:plans.insert(0,Plan(a.name,a.revision or git(N,'rev-parse','HEAD'),'acceptance' if a.contrast else 'test',a.topic,a.linux,after=a.after,workers=a.workers))
        if len(set(p.name for p in plans))!=len(plans):raise Halt('repeated plan')
        for p in plans:
            declare(p)
            names.append(p.name)
        if a.action=='queue':display(dict(queued=names,waiting=Registry().blocked()));return 0
    elif a.action=='resume':names=a.names
    with contextlib.redirect_stdout(sys.stderr):
        result=Station().run(names,discover=a.action!='resume',retry=getattr(a,'retry',False),
            resume=a.action=='resume',seconds=a.seconds,publish=publish if a.board else None)
    display(result)
    return int(not result['finished'])

if __name__=='__main__':
    try:sys.exit(main())
    except (Halt,ValueError,sqlite3.Error,OSError,sp.SubprocessError) as exc:
        print('未执行或尚未完成',str(exc)[:160] if isinstance(exc,ValueError) else type(exc).__name__,file=sys.stderr)
        sys.exit(2)
    except KeyboardInterrupt:sys.exit(130)
