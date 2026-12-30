"""Run the named foreground station with a temporary interactive model session."""
import argparse,sys,json,os,contextlib,sqlite3
from pathlib import Path
from time import monotonic
from graph import I,LIMIT,Halt,Flow
from capacity import ADAPTIVE_MAX
from station import Station,Registry
from ledger import snapshot
from cli import publish,frontier_options,automatic_options
from model_session import provider as session

def admission(args):
    """Reserve a finite, revision-pinned batch. Each review waits on its own field."""
    names=list(dict.fromkeys(args.names))
    if args.frontier is None:
        if (args.topic or args.width is not None) and not getattr(args,'after_delivery',None):
            raise ValueError('use --topic and --width with --frontier or --after-delivery')
        return names,None
    from frontier import frontier
    planned=frontier(apply=True,topics=tuple(args.topic),width=args.width if args.width is not None else 25,
                     groups=args.frontier, workers=getattr(args,'workers',None))
    names.extend(planned['added'])
    return list(dict.fromkeys(names)),dict(revision=planned['revision'],added=planned['added'],
        cases=sum(b['cases'] for b in planned['batches']),remaining=len(planned['remaining']),
        held=len(planned['held']),unregistered=len(planned['unregistered']),reserved=len(planned['reserved']),
        **({'capacity':planned['capacity']} if 'capacity' in planned else {}))

def connect_delivery(station,flow,resume):
    with snapshot(flow.db) as c:
        state=flow._run(c)['state']
    if state=='paused' and resume:flow.resume()
    elif state!='open':raise Halt('inactive delivery')
    station.fleet.attach(flow)
    station.checks[flow.run_id]=None

def connect_feed(station,resume):
    from delivery import Delivery
    import feed
    job=Delivery(feed,'feed-q1',feed.REV,stage='feed-q1',local=True)
    connect_delivery(station,job.flow,resume)

def connect_settings(station,resume):
    from delivery import Delivery
    import settings
    job=Delivery(settings,'settings-q1',settings.REV,local=True)
    connect_delivery(station,job.flow,resume)

def auto_throughput(db, plan, pipeline, batches):
    """Report the applied selection and refills, never another run at this revision."""
    from throughput import report
    selected = set(plan['names'])
    if pipeline:
        for refill in pipeline.reports:
            selected.update(refill['names'])
    # An empty run filter would widen the query to the entire revision.
    if not selected or selected != set(batches):
        raise Halt('incomplete automatic selection')
    return report(db, plan['revision'], runs=tuple(batches))

def _startup_timing(started, unlocking, unlocked, probe_seconds, configuring):
    """Report durations only. Registry loading and preflight inside Station.run are separate."""
    stream = sys.stderr
    if stream is None:
        return
    ready = monotonic()
    note = dict(seconds=round(ready - started, 6),
                setup_seconds=round(unlocking - started, 6),
                unlock_seconds=round(unlocked - unlocking, 6),
                probe_seconds=None if probe_seconds is None else round(probe_seconds, 6),
                admission_seconds=round(configuring - unlocked - (probe_seconds or 0), 6),
                station_seconds=round(ready - configuring, 6))
    try:
        stream.write('live startup ' + json.dumps(note) + '\n')
        stream.flush()
    except (OSError, ValueError):
        pass

def main(argv=None):
    started = monotonic()
    p=argparse.ArgumentParser()
    p.add_argument('names',nargs='*')
    p.add_argument('--source-only',action='store_true',
                   help='仅接入具名源码开发批次，生成提案')
    p.add_argument('--follow-develop',action='append',default=[],metavar='NAME[=CASE[,CASE]]',
                   help='接续具名开发批次，可重复。仅 --source-only 支持用 NAME=CASE[,CASE] 在派工前一并登记指定实施组')
    p.add_argument('--feed',action='store_true')
    p.add_argument('--settings',action='store_true')
    p.add_argument('--resume',action='store_true')
    p.add_argument('--discover',action='store_true')
    p.add_argument('--from-verify',metavar='FIELD',
                   help='前台接续已登记的主回归，按给定顺序逐项验证后再登记下一项交付')
    p.add_argument('--frontier',type=int,choices=range(1,5),metavar='N',
                   help='在当前干净候选上按风险自动加入至多 N 组回归和相应复核（1 到 4）')
    p.add_argument('--auto',type=int,choices=range(1,5),metavar='N',
                   help='优先接续同版待复核和未完成组，再按风险补足至多 N 组（1 到 4）')
    p.add_argument('--propose', action='store_true', help='仅与 --auto 配合。用一组余量生成只读源码提案并独立复核')
    p.add_argument('--paired-preflight',action='store_true',
                   help='实验。两组新回归分开承载大提案和小拆分时，并行执行同组两份预检。补位新提案同分时优先空闲的已装来源')
    p.add_argument('--triage', action='store_true',
                   help='仅与 --auto 配合。用一组余量只读拆分尚无回归入口的就绪主题')
    p.add_argument('--pending-reviews',type=int,choices=range(1,5),metavar='N',
                   help='只接续当前候选已通过回归的至多 N 组配对复核，不开新组')
    p.add_argument('--after-delivery',type=int,choices=range(1,5),metavar='N',
                   help='指定交付通过后，按交接版本累计追加至多 N 组回归和相应复核（1 到 4）')
    p.add_argument('--topic',action='append',default=[],help='只考虑指定目录主题，可重复')
    frontier_options(p)
    p.add_argument('--seconds',type=int)
    p.add_argument('--board',action='store_true')
    p.add_argument('--auto-capacity', action=argparse.BooleanOptionalAction,
                   help='按 CPU、内存和系统进程余量调整并发，适用于 --auto 或直接点名批次。配置为 auto 时默认启用')
    p.add_argument('--throughput', action='store_true',
                   help='随 --auto 在结束时汇总本轮接入的批次，含回补和配对复核')
    p.add_argument('--retire-settled',action='store_true',
                   help='仅回收本次前台新建、内容未变并已完成交接或回归与复核的私有 npm 依赖')
    p.add_argument('--refill',type=int,choices=range(1,4),metavar='N',
                   help='按本轮进度、待处理量和磁盘余量分次再接入最多 N 组，限 1 到 3。支持 --auto')
    args=p.parse_args(argv)
    if args.source_only and (not args.names or args.feed or args.settings or args.discover
            or args.from_verify is not None or args.frontier or args.auto or args.pending_reviews
            or args.after_delivery or args.retire_settled or args.refill or args.paired_preflight):
        p.error('--source-only requires named development batches only')
    if args.follow_develop and (not args.names or args.feed or args.settings or args.resume
            or args.discover or args.from_verify is not None or args.frontier or args.auto
            or args.pending_reviews or args.after_delivery or args.retire_settled):
        p.error('--follow-develop requires named development batches only')
    if args.paired_preflight and not (args.auto==4 and args.auto_workers and args.width=='auto'
                                    and args.propose and args.triage):
        p.error('--paired-preflight requires --auto 4 --auto-workers --auto-width --propose --triage')
    named = bool(args.names) and not (args.discover or args.frontier or args.pending_reviews
            or args.feed or args.settings or args.from_verify or args.after_delivery)
    if args.auto_capacity is not None and not (args.auto or named):
        p.error('--[no-]auto-capacity requires --auto or named batches')
    if args.auto_capacity is None:
        args.auto_capacity = (bool(args.auto) or named) and ADAPTIVE_MAX == 'auto'
    if args.throughput and not args.auto:
        p.error('--throughput requires --auto')
    if args.local_ready and not args.auto:
        p.error('--local-ready requires --auto')
    if args.cargo_first and not args.auto:
        p.error('--cargo-first requires --auto')
    if args.group_proposals and not (args.auto and args.width=='auto' and args.propose):
        p.error('--group-proposals requires --auto --auto-width --propose')
    if args.auto_workers and not args.auto:
        p.error('--auto-workers requires --auto')
    if args.propose and not args.auto:
        p.error('--propose requires --auto')
    if args.triage and not args.auto:
        p.error('--triage requires --auto')
    if args.auto and (args.names or args.frontier or args.pending_reviews or args.discover or args.resume
            or args.feed or args.settings or args.from_verify or args.after_delivery):
        p.error('--auto requires a separate finite selection')
    if args.pending_reviews and (args.names or args.frontier or args.discover or args.resume
            or args.feed or args.settings or args.from_verify or args.after_delivery or args.width is not None
            or args.refill or args.workers is not None or args.retire_settled):
        p.error('--pending-reviews accepts only --topic, --board and --seconds')
    if args.workers is not None and (not (args.frontier or args.auto) or not 1<=args.workers<=LIMIT):
        p.error(f'--workers requires --frontier or --auto and a value from 1 to {LIMIT}')
    if args.refill and not args.auto and (args.frontier,args.after_delivery) not in ((1,None),(None,1)):
        p.error('--refill requires --auto, --frontier 1 or --after-delivery 1')
    if args.seconds is not None and not 0<args.seconds<=86400:p.error('invalid --seconds')
    if not (args.frontier or args.auto or args.after_delivery or args.pending_reviews) and (args.topic or args.width is not None):
        p.error('use --topic and --width with --frontier, --auto or --after-delivery')
    if args.width=='auto':
        if not args.auto:p.error('--auto-width requires --auto')
    elif args.width is not None and not 1<=args.width<=100:p.error('invalid --width')
    router=None
    if args.source_only or args.follow_develop:
        registry=Registry()
    if args.source_only and not args.follow_develop:
        with snapshot(registry.db) as c:
            version=None
            for name in dict.fromkeys(args.names):
                plan=registry.registered(c,name)
                if plan.mode!='develop' or not plan.source_only or plan.after:
                    raise Halt('expected registered source-only development batches')
                if version is not None and version!=(plan.revision,plan.base):
                    raise Halt('expected implementation batches on one revision and base')
                version=(plan.revision,plan.base)
    if args.follow_develop:
        from routing import DevelopmentFeed
        def notify(status):
            print('development supply',json.dumps(status),flush=True)
        router=DevelopmentFeed(registry,args.names,args.follow_develop,notify=notify,
                               **({'source_only':True} if args.source_only else {}))
    if args.from_verify and (args.feed or args.settings or args.discover or args.frontier or not args.names):
        p.error('--from-verify requires only an ordered delivery list')
    if args.after_delivery:
        from routing import Routing,AfterDelivery
        from recipes import registered
        if not args.names or set(args.names)-set(registered()):p.error('--after-delivery requires registered delivery names')
        router=Routing(AfterDelivery(args.names,args.after_delivery,width=args.width or 25,topics=args.topic,primary=True))
    if args.from_verify:
        from relay import Relay
        router=Relay(args.from_verify,args.names,router.after if router else None)
        parent=Registry().load(args.from_verify)
        if parent.mode!='test':p.error('expected a primary suite')
    review_selection = None
    if args.auto:
        from frontier import autonomous
        options = automatic_options(args,args.auto)
        preview = autonomous(**options)
        if not preview['names']:
            print('no eligible work', json.dumps(preview), flush=True)
            if args.board:publish()
            return 2
    if args.pending_reviews:
        from frontier import pending_reviews
        review_selection = pending_reviews(groups=args.pending_reviews, topics=args.topic)
        print('pending reviews', json.dumps(review_selection), flush=True)
        if not review_selection['reviews']:
            if args.board:publish()
            return 2
    unlocking = monotonic()
    session.unlock()
    try:
        unlocked = monotonic()
        probe_seconds = None
        from model_session import name as provider_name
        if provider_name == 'codex':
            from engine import probe_provider
            probing = monotonic()
            probe_provider()
            probe_seconds = monotonic() - probing
        if args.auto:
            # The model prompt may span a branch change, pause or completed
            # dependency. Re-select on the same revision before reserving.
            plan = autonomous(**options, apply=True, revision=preview['revision'])
            print('auto', json.dumps(plan), flush=True)
            names, selected = plan['names'], None
            if not names:
                if args.board:publish()
                return 2
        elif review_selection:
            # The terminal prompt may have stayed open across a change of checkout.
            from agents import N, git
            if git(N, 'rev-parse', 'HEAD') != review_selection['revision'] or git(N, 'status', '--porcelain'):
                raise Halt('candidate moved during review admission')
            names, selected = review_selection['reviews'], None
        else:
            names,selected=admission(args)
        if args.from_verify:names=[args.from_verify]
        if selected:
            print('frontier',json.dumps(selected),flush=True)
            if not (names or args.discover or args.settings or args.feed):
                if args.board:publish()
                return 2 if selected.get('remaining') else 0
        if args.follow_develop and args.source_only:
            router.reserve_sources(registry)
        configuring = monotonic()
        if args.source_only:
            station=Station(registry,source_only=True)
        else:
            station=Station(registry) if args.follow_develop else Station()
        if args.auto_capacity:
            from adaptive import Admission
            station.fleet.admission=Admission()
        if args.feed:connect_feed(station,args.resume)
        if args.settings:connect_settings(station,args.resume)
        print(session.PROVIDER,session.MODEL,'attached',flush=True)
        pipeline=None
        if args.refill:
            from refill import Pipeline
            from routing import Routing
            pipeline=Pipeline(router or Routing(),args.refill,args.width or 25,args.topic,
                              plan if args.auto else selected,workers=options['workers'] if args.auto else args.workers,
                              automatic=bool(args.auto),triage=args.triage,propose=args.propose,
                              local_ready=args.local_ready,cargo_first=args.cargo_first,paired_preflight=args.paired_preflight)
        active=pipeline or router
        if args.retire_settled:
            from dependency_cache import Foreground
            from routing import Routing
            active=station.cache=Foreground(active or Routing())
        _startup_timing(started, unlocking, unlocked, probe_seconds, configuring)
        result=station.run(names,discover=args.discover,resume=args.resume,router=active,
                           seconds=args.seconds,publish=publish if args.board else None,
                           **({'initial':plan} if args.auto and args.workers==LIMIT else {}),
                           **({'paired_preflight':plan} if args.paired_preflight else {}))
        if args.auto_capacity:
            print('adaptive capacity',json.dumps(station.fleet.admission.summary()))
        if station.cache:print('dependency caches',json.dumps(station.cache.results))
        if pipeline:print('refill',pipeline.status,json.dumps(pipeline.reports))
        if router and router.after:print('after-delivery',json.dumps(router.after.reports))
        if args.follow_develop:
            supply=router.report(result)
            print('follow-develop',json.dumps(supply))
            if supply['unattached']:result['finished']=False
        if args.from_verify:
            print('linked',json.dumps(router.admitted),'pending',json.dumps(router.steps))
            if router.steps:result['finished']=False
        print(json.dumps({name:(item['stage'],item['counts']) for name,item in result['batches'].items()}))
        if result['errors']:print('attachment errors',result['errors'])
        if result.get('prepared'):print('prepared',json.dumps(result['prepared']))
        if args.paired_preflight:
            print('paired reservations',json.dumps(result.get('paired_reservations',[])))
            if 'warmup_choice' in result:print('warmup choice',json.dumps(result['warmup_choice']))
            if 'paired_timing' in result:print('paired timing',json.dumps(result['paired_timing']))
        if result['waiting']:print('waiting',json.dumps(result['waiting']))
        if args.discover and names:print('requested_finished',result['requested_finished'])
        if result['timed_out']:print('time budget reached')
        if args.throughput:
            try:
                summary = auto_throughput(station.registry.db, plan, pipeline, result['batches'])
            except (Halt, OSError, sqlite3.Error, ValueError) as exc:
                print('throughput unavailable', type(exc).__name__)
                return 1
            print('throughput', json.dumps(summary))
        return int(not result['finished'])
    finally:session.close()

if __name__=='__main__':
    try:sys.exit(main())
    except KeyboardInterrupt:sys.exit(130)
    except Exception as exc:
        print('station stopped',type(exc).__name__,getattr(exc,'sqlite_errorname',''),flush=True)
        raise SystemExit(2)
