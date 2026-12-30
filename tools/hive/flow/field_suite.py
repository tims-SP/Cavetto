"""Select registered acceptance suites and adapt to their real platform prerequisites."""
from tree_paths import checkout_root
import os,re,subprocess as sp,sys,json,tempfile
from collections import Counter,defaultdict
from pathlib import Path
from graph import LIMIT, I, Action, Result, Spec, Flow, Fleet, Halt, label, identity
from agents import N,git,digest,save
from certify import checkout
from ledger import catalog
from delivery import proof,verify,exclusive
from investigate import BASE
import coverage as coverage_cases
import application_cases as app
import matrix
import rust_cases

LINUX=frozenset('linux_audio x11_supervisor linux_desktop_wayland linux_desktop_packages mobile_spidermonkey linux_desktop linux_desktop_isolated linux_manager install_recovery'.split())
# Centralized registered paths. A model may suggest an investigation, never a shell argument.
def cases():
    modules = {
        'manager_title': 'M1-CJK', 'dev_credentials': 'M2-SESSIONS', 'foundation_references': 'M1-SAVE',
        'linux_save_revocation': 'M1-SAVE', 'install_recovery': 'M5-SIGN',
        'project_storage': 'M3-STORAGE', 'uikit_remount_scroll': 'M1-REMOUNT',
        'effect_pixels': 'M1-CPU-BLUR', 'web_rendering': 'M2-BOOT', 'preview_startup': 'M2-BOOT',
        'preview_startup_diagnostics': 'M2-BOOT', 'preview_input_timing': 'M2-BOOT',
        'web_worker_proof': 'M2-SM',
        'preview_startup_state': 'M2-BOOT', 'project_sdk': 'M1-REMOUNT',
        'project_sources': 'M1-REMOUNT', 'uikit_remount_sources': 'M1-REMOUNT',
        'project_calendar': 'M1-CANVAS', 'project_sessions': 'M2-SESSIONS',
        'blur_archive': 'M1-CPU-BLUR', 'compositor_scroll': 'M1-SCROLL',
        'web_nested_scroll': 'M1-SCROLL', 'x11_nested_scroll': 'M1-SCROLL',
        'books_removal': 'M1-SELECTION',
    }
    out = {key: (topic, 'unittest', f'tools/tests/test_{key}.py') for key, topic in modules.items()}
    for name in ('web-image-tag-failure', 'web-image-export-source'):
        out['ts.'+name] = ('M1-SELECTION', 'script', 'tools/tests/test_'+name.replace('-', '_')+'.ts')
    for item,(topic,path,_) in rust_cases.SUITES.items():
        out[item]=(topic,'rust',path)
    # Use current task ownership without changing the pinned coverage replay.
    owners = coverage_cases.OWNER | {'image_gallery': 'M1-IMAGE-CACHE', 'desktop_release': 'M1-PROFILE'}
    for item,path in coverage_cases.FILES.items():
        if item=='ts.live-intervention-and-replay-e2e':continue # requires a complete controlled window
        role='script' if item.startswith('ts.') else 'unittest'
        out[item]=(owners[item],role,path)
    for item in app.APP_TESTS:
        topic='M4-MEDIA' if item.startswith(('book','video','web-book')) else 'M4-SOURCE' if item.startswith('reader') else 'M1-SAVE'
        if item=='clipboard':topic='M1-INPUT'
        out['ts.'+item]=(topic,'script',app.app_source(item))
    for item,topic in matrix.FIELD_CASES.items():
        out['node.'+item]=(topic,'node',matrix.source(item))
    return out

CASES=cases()

def architecture_base(revision, queue_base):
    """The handoff target controls architecture diffs, never queue ancestry."""
    target = os.environ.get('CAVETTO_HIVE_ARCH_BASE')
    if target is None:
        return queue_base
    if not re.fullmatch('[0-9a-f]{40}', target) or target == revision:
        raise Halt('expected the full target commit before candidate changes')
    refs = git(N, 'for-each-ref', '--format=%(objectname)', 'refs/remotes/origin')
    if target not in refs.splitlines() or git(N, 'merge-base', revision, target) != target:
        raise Halt('architecture target must be a fetched ancestor on origin')
    return target

def python_result(text, exit_code, path, *, fixture=None):
    """Only credit a complete verbose unittest run of the named module or exact fixture."""
    lines = text.splitlines()
    runs = [i for i, s in enumerate(lines) if s.startswith('Ran ')]
    outcomes = [i for i, s in enumerate(lines) if re.match(r'^(OK|FAILED)(?: |$)', s)]
    row = re.compile(r'^(\w+) \(([\w.]+)\) \.\.\. ')
    rows = [(i, m) for i, line in enumerate(lines) if (m := row.match(line))]
    failure = dict(verdict='failed', tests=len(rows), skips=0)
    if exit_code or len(runs) != 1 or len(outcomes) != 1 or not rows:
        return failure
    pos = runs[0]
    if (pos < 2 or rows[-1][0] >= pos - 1 or outcomes[0] != pos + 2
            or lines[pos - 1] != '-' * 70 or lines[pos + 1]):
        return failure
    count = re.fullmatch(r'Ran (\d+) tests? in \d+(?:\.\d+)?s', lines[pos])
    ok = re.fullmatch(r'OK(?: \(skipped=(\d+)\))?', lines[pos + 2])
    if not count or count[1] != str(len(rows)) or not ok:
        return failure
    module = path.removesuffix('.py').replace('/', '.') + '.'
    names = set()
    skips = 0
    for index, (start, match) in enumerate(rows):
        name = match[2]
        if not name.startswith(module) or not name.endswith('.' + match[1]) or name in names:
            return failure
        names.add(name)
        # A test can write diagnostics between unittest's prefix and status.
        stop = rows[index + 1][0] if index + 1 < len(rows) else pos - 1
        status = lines[start][match.end():]
        if status.startswith('skipped '):
            skips += 1
        elif status in ('FAIL', 'ERROR', 'unexpected success', 'expected failure'):
            return failure
        elif status != 'ok' and (stop <= start + 1 or lines[stop - 1] != 'ok'):
            return failure
    if (ok[1] or '0') != str(skips) or (fixture is not None and names != {fixture}):
        return failure
    return dict(verdict='skipped' if skips else 'passed', tests=len(rows), skips=skips)

def node_result(text,exit,*,name=None):
    ok,values=matrix.tap_result(text,exit,name=name)
    return dict(verdict='passed' if ok else 'failed',tests=values.get('tests',0),skips=values.get('skipped',0))

# Both suites run many independent builds or whole-repository validations.
# Reserve roughly twice the observed time on a busy four-core runner.
LONG_CASES={'ts.app-sdk':960, 'docs_catalog':1320}

def case_timeout(item):
    # The first offline build can exceed 45 minutes alongside UI builds.
    if item in rust_cases.SUITES:return 5400
    return LONG_CASES.get(item,245)

def measure_resources(spec):
    item = spec.params['case']
    if item in rust_cases.SUITES:return ('cargo:field',)
    # Stage A contains its own full docs_catalog --check with a 120 s limit.
    if item in ('node_stage_a', 'docs_catalog'):return ('catalog:check',)
    return ()

REMAP_TEST = 'test_release_remaps_absolute_source_after_cargo_resolves_flags'
REMAP_FIXTURE = 'tools.tests.test_linux_desktop_packages.LinuxDesktopPackageTests.' + REMAP_TEST

def remap_skipped(body):
    expected = f"{REMAP_TEST} ({REMAP_FIXTURE}) ... skipped 'Cargo path mapping probe'"
    return [line for line in body.splitlines() if ' ... skipped ' in line] == [expected]

def script_result(item,text,exit_code):
    passed=exit_code==0
    if item=='ts.app-sdk':
        passed=passed and len(re.findall(r'(?m)^APP_SDK_ARCHIVE_PASS: .+$',text))==1
    return dict(verdict='passed' if passed else 'failed',tests=1,skips=0)

def select(topic=()):
    items={k:v for k,v in CASES.items() if not topic or v[0] in topic}
    if topic and set(topic)-{v[0] for v in items.values()}:raise ValueError('no registered acceptance recipe for requested topic')
    return items

def commands(item):
    _,role,path=CASES[item]
    if role=='rust':return rust_cases.command(item)
    if role=='node':return matrix.node_command(item.removeprefix('node.'))
    if role=='unittest':return [sys.executable,'-B','-m','unittest',path,'-v']
    if item=='ts.app-sdk':return ['npm','run','test:app-sdk']
    return ['node','tools/run-ts.mjs',path]

def linux_script():
    return '''set -euo pipefail
snapshot=$(mktemp -d)
tmp=$(mktemp -d)
trap 'rm -rf "$snapshot" "$tmp"' EXIT
tar --no-same-owner -xf - -C "$snapshot"
cd "$snapshot"
chmod 755 "$snapshot"
echo "tested-source=$1"
test "$(sha256sum "$2" | cut -d' ' -f1)" = "$3"
if [[ $# = 4 ]];then
    CARGO_NET_OFFLINE=true python3 -B -m unittest -v "$4"
    exit
fi
chown nobody:nogroup "$tmp"
setpriv --reuid=nobody --regid=nogroup --clear-groups env HOME="$tmp" PATH=/opt/test/bin:/usr/bin:/bin PYTHONDONTWRITEBYTECODE=1 timeout -k 5s 220s python3 -B -m unittest "$2" -v'''

def pinned_linux(repo,revision,path,log,fixture=None):
    # The shared /next tree can belong to an entirely different delivery.
    # Keep the source immutable and private for the whole test, including any remap check.
    cmd=[I/'run','dx','bash','-ec',linux_script(),'--',revision,path,digest((repo/path).read_bytes())]
    if fixture:cmd.append(fixture)
    with tempfile.TemporaryFile() as archive:
        sp.run(['git','archive','--format=tar',revision],cwd=repo,stdout=archive,timeout=110,check=True)
        archive.seek(0)
        with log.open('xb') as out:
            try:return sp.run(cmd,cwd=repo,stdin=archive,stdout=out,stderr=sp.STDOUT,timeout=245).returncode
            except sp.TimeoutExpired:return 124

class Field:
    def __init__(self,name,revision,*,topics=(),linux=False,prepare=True,workers=None):
        if workers is None:workers=min(5,LIMIT)
        if type(workers) is not int or not 1<=workers<=LIMIT:raise ValueError("invalid field width")
        self.name=label(name)
        self.rev=revision
        self.linux=linux
        self.topics=tuple(sorted(set(topics)))
        self.files=select(self.topics)
        repo=checkout(name,revision) if prepare else checkout_root(I)/name
        self.repo=repo
        self.folder=I/'logs'/name
        self.folder.mkdir(exist_ok=True)
        if git(repo,'status','--porcelain') or git(repo,'rev-parse','HEAD')!=revision:raise Halt('checkout changed')
        paths=[p for _,_,p in self.files.values()]
        self.arch_base=architecture_base(revision,BASE)
        plan=I/'plans'/(name+'-field')
        if prepare and not (plan/'ready').exists():
            from assessment_gate import prepare_one
            from types import SimpleNamespace
            prepare_one(SimpleNamespace(revision=revision,base=self.arch_base),repo,
                        name+'-field',['tools/build.mjs',*paths])
            (plan/'ready').write_text(identity([revision,paths,self.arch_base]))
        if (plan/'ready').read_text()!=identity([revision,paths,self.arch_base]):raise Halt('scope changed')
        self.priorities={row['id']:row['risk'] for row in catalog(repo,revision)}
        version=identity([revision,self.arch_base,self.files,linux,Path(__file__).read_text(),
                          Path(matrix.__file__).read_text(),Path(rust_cases.__file__).read_text()])
        actions={
            'bundle':Action(self.bundle,resources=lambda s:('dist:'+name,),version=version,timeout=510),
            'measure':Action(self.measure,children=('linux','outcome','device'),version=version,resources=measure_resources,
                             timeout=max(map(case_timeout,self.files))+115),
            'linux':Action(self.on_linux,resources=lambda s:('docker:next',),children=('outcome','device'),version=version,timeout=340),
            'device':Action(self.device,version=version),
            'outcome':Action(self.outcome,version=version),
            'aggregate':Action(self.total,version=version)}
        self.pool=Flow(I/'dispatch.db',name,revision,BASE,actions,max_nodes=4*len(CASES)+2,parallel=workers,max_depth=3)
        specs=[]
        needed=any(kind in ('script','node') for _,kind,_ in self.files.values())
        if needed:specs.append(Spec('build','bundle',attempts=1))
        for key,(topic,kind,p) in self.files.items():
            args={'case':key,'path':p,'task':topic}
            deps=('build',) if kind in ('node','script') else ()
            specs.append(Spec(key,'measure',args,deps,risk=self.priorities.get(topic,3),attempts=1,
                              timeout=case_timeout(key)+115))
        specs.append(Spec('summary','aggregate',{},tuple(self.files),risk=1,attempts=1))
        self.pool.add(specs)
    def bundle(self,ctx):
        records=[]
        for profile in ('release','debug'):
            path=self.folder/(ctx.token+'-'+profile+'.log')
            with path.open('xb') as log:
                args=['node','tools/build.mjs','--all']
                if profile=='debug':args.append('--profile=debug')
                rc=matrix.run_logged(args,cwd=self.repo,out=log,timeout=215)
            if rc:raise Halt('missing app build '+path.name)
            records.append(proof(path))
        if git(self.repo,'status','--porcelain') or not all((self.repo/'dist'/p).is_file() for p in ('settings-solid.debug.js','solid.js','staging-board.debug.js')):
            raise Halt('unexpected bundle inputs')
        return Result(dict(evidence=records,source=ctx.revision))
    def run_check(self,ctx,linux=False):
        item=ctx.spec.params['case']
        topic,kind,p=self.files[item]
        logpath=self.folder/(ctx.token+'-'+item+'.log')
        if not ctx.alive() or git(self.repo,'rev-parse','HEAD')!=self.rev:raise Halt('stale test')
        cmd=commands(item)
        env=dict(os.environ)
        if item=='ts.web-image-export-source':
            # The local reproducer may select one scenario. Field evidence must cover the full script.
            env.pop('L72_CASE',None)
        if kind=='rust':
            target=self.repo/'target'
            if target.is_symlink():raise Halt('unexpected Cargo target link')
            env.update(CARGO_TARGET_DIR=str(target),CARGO_INCREMENTAL='0',
                       CARGO_PROFILE_DEV_DEBUG='0',CARGO_PROFILE_TEST_DEBUG='0')
        if kind=='script' and item!='ts.app-sdk':env.update(npm_lifecycle_event='test:ts')
        if linux:
            if item not in LINUX or not self.linux:raise Halt('unregistered platform')
            rc=pinned_linux(self.repo,ctx.revision,p,logpath)
        else:
            with logpath.open('xb') as out:
                rc=matrix.run_logged(cmd,env=env,cwd=self.repo,out=out,timeout=case_timeout(item))
        body=logpath.read_text(errors='replace')
        if kind=='unittest':res=python_result(body,rc,p)
        elif kind=='rust':res=rust_cases.result(item,body,rc)
        elif kind=='node':res=node_result(body,rc,name=item.removeprefix('node.'))
        else:res=script_result(item,body,rc)
        extra=[]
        # Re-run exactly the one Cargo fixture under the installed offline toolchain.
        if (linux and item == 'linux_desktop_packages' and res['verdict'] == 'skipped'
                and res['skips'] == 1 and remap_skipped(body)):
            single = self.folder / (ctx.token + '-remap.log')
            rc = pinned_linux(self.repo, ctx.revision, p, single, REMAP_FIXTURE)
            report = ''
            if single.exists():
                extra.append(proof(single))
                report = single.read_text(errors='replace')
            retry = python_result(report, rc, p, fixture=REMAP_FIXTURE)
            # The retry replaces the skipped fixture, not the whole suite.
            res.update(verdict=retry['verdict'], skips=retry['skips'])
        facts=dict(**res,evidence=proof(logpath),extra=extra,task=topic,case=item,path=p,
                   platform='linux' if linux else 'local',exit=rc)
        if res['verdict']=='passed':return Result(facts)
        role='outcome' if res['verdict']=='failed' else 'linux' if not linux and self.linux and item in LINUX else 'device'
        return Result(facts,[Spec(role,role,ctx.spec.params,risk=ctx.spec.risk,attempts=1)])
    def measure(self,ctx):return self.run_check(ctx)
    def on_linux(self,ctx):
        verify(ctx.parent['evidence'])
        return self.run_check(ctx,True)
    def outcome(self,ctx):
        verify(ctx.parent['evidence'])
        # Preserve a negative observation as data. It is never green evidence.
        return Result(dict(case=ctx.parent['case'],verdict='failed',cause='test or environment',needs='reproduce',evidence=ctx.parent['evidence']))
    def device(self,ctx):
        verify(ctx.parent['evidence'])
        need='Windows cmd.exe' if ctx.parent['case']=='windows_launcher' else 'matching test environment'
        return Result(dict(case=ctx.parent['case'],verdict='skipped',needs=need,evidence=ctx.parent['evidence']))
    def total(self,ctx):
        if git(self.repo,'status','--porcelain') or git(self.repo,'rev-parse','HEAD')!=ctx.revision:
            raise Halt('source changed during checks')
        with self.pool.transaction() as c:
            raw=c.execute("""SELECT j.id,j.role,j.result,j.state FROM job j JOIN flow_node n USING(id)
                       WHERE n.run=? AND j.role IN ('measure','linux') ORDER BY n.rowid""",(self.name,)).fetchall()
        records=defaultdict(list)
        for r in raw:
            if r['state']!='done':raise Halt('incomplete case')
            result=json.loads(r['result'])
            for item in [result['evidence'],*result.get('extra',[])]:verify(item)
            records[result['case']].append(result)
        if set(records)!=set(self.files):raise Halt('missing case')
        outcomes={}
        for k,rows in records.items():
            if len(rows)>1 and not (len(rows)==2 and rows[0]['verdict']=='skipped' and rows[1]['platform']=='linux'):
                raise Halt('unexpected evidence transition')
            outcomes[k]=rows[-1]['verdict']
        report=dict(revision=self.rev,base=BASE,architecture_base=self.arch_base,cases=records,outcomes=outcomes)
        path=self.folder/(ctx.token+'-summary.json')
        save(path,report)
        return Result(dict(counts=dict(Counter(outcomes.values())),evidence=proof(path),
                           failed=[k for k,v in outcomes.items() if v=='failed'],
                           skipped=[k for k,v in outcomes.items() if v=='skipped'],
                           verifications=sum(max(0,v[-1]['tests']-v[-1]['skips']) for v in records.values() if v[-1]['verdict']!='failed'),
                           recovered=sum(len(v)>1 and v[-1]['verdict']=='passed' for v in records.values())))
    def summary(self):
        with self.pool.transaction() as c:
            row=c.execute('SELECT state,result FROM job WHERE id=?',(self.pool.prefix+'summary',)).fetchone()
            if row[0]!='done':return dict(state=row[0],passed=False)
            data=json.loads(row[1])
            verify(data['evidence'])
            return dict(passed=not(data['skipped'] or data['failed']),**data)

if __name__=='__main__':
    field=Field('field-r4','c38a9e18aec306f98d5d33cdb2fc54f96f0bf396',linux=True)
    field.pool.run()
    print(field.summary())
    sys.exit(int(not field.summary()['passed']))
