"""Native conditional write contract with independent file descriptors and genuine contention."""
from delivery import proof,Delivery,replace,Halt,Invalid,I
from pathlib import Path
import os,re,sys,subprocess as sp
from graph import identity

DOC='docs/specs/capability-and-platform.md'
TARGET='crates/cavetto-capability-gateway/src/persistence.rs'
PATHS=[DOC,TARGET]
GOAL='说明谁提供 storage.app 条件写入预期、谁比较、何时可提交。验证两个独立写者从同一旧值同时开始，绝不丢失其他键。'
FIXTURE=Path(__file__).with_name('storage_fixture.rs').read_text().rstrip()
CONTRACT='CTR-PLATFORM-NATIVE-API。仅原生私有存储的现有调用链和新增测试。未声明第三方 SDK、Web 或不同宿主的行为。保留缺键、显式 null、省略预期、失败不覆盖、代次授权语义。'
CHECKS={'mac':('cargo:mac',),'linux':('docker:next',),'catalog':('docs:catalog',)}
REV='26a1561b22a1f88e7ba91b9901f742e16aec7320'
MSG='test(storage): 验证两个写入方竞争同一旧值并明确条件保存契约'
TEST='conditional_writers_cannot_both_replace_the_same_snapshot'

def baseline(flow):
    a='允许宿主在 \x60storage.app\x60 的 \x60set\x60 参数里附带 \x60expected\x60'
    if a not in flow.original[DOC] or TEST in flow.original[TARGET]:
        raise Halt('contract is no longer current')
    return dict(summary='调用方提出预期值，宿主转发并执行，原文字容易混淆两者。既有用例顺序写入，没有同一旧值的并行发布验证。',fixture=identity(FIXTURE))
def context(flow):
    return '\n'.join(flow.source(*v) for v in [('apps/foundation/books.tsx',318,327),
        ('crates/cavetto-foundation-host/src/provider_storage.rs',51,73),(TARGET,43,92),
        ('crates/cavetto-capability-gateway/src/app_gateway.rs',24,41)])
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'\n'+flow.source(DOC,41,43)+'\n'+FIXTURE+"""
给出原文能支持的角色与并发断言。如果测试错误，说明并返回 reject=true。返回 {"expected":"caller 或 host","compare":"inside_lock 或 before_lock","successes":1,"loser":"busy_or_stale 或 stale_only","reject":false,"reason":"反例、锁和写入边界"}。"""
def transform(original,decision):
    if decision.get('expected')!='caller' or decision.get('compare')!='inside_lock' or type(decision.get('successes'))!=int or decision['successes']!=1 or decision.get('loser')!='busy_or_stale' or decision.get('reject') is not False:
        raise Invalid('unresolved contract')
    source='原生应用的 [私有键值存储](../../crates/cavetto-capability-gateway/src/persistence.rs::kv_app_storage) 允许宿主在 \x60storage.app\x60 的 \x60set\x60 参数里附带 \x60expected\x60。写入方在同一个安装目录的写锁内读取、比较和发布。'
    target='原生应用使用[私有键值存储](../../crates/cavetto-capability-gateway/src/persistence.rs::kv_app_storage) 时，可由调用方提供预期的旧值。宿主将该值作为 \x60storage.app\x60 的 \x60set\x60 参数 \x60expected\x60 传给存储实现。存储实现在同一个安装目录的写锁内读取、比较和发布。'
    mark='    #[test]\n    fn corrupt_store_get_and_set_are_storage_errors_and_preserve_original() {'
    return {DOC:replace(original[DOC],source,target),TARGET:replace(original[TARGET],mark,FIXTURE+'\n\n'+mark)}
def check(flow,ctx):
    if ctx.name=='catalog':
        rc,log=flow.execute(ctx,[sys.executable,'-B','tools/docs_catalog.py','--check'],timeout=300)
        ok=next((s for s in log.read_text().splitlines() if s.startswith('OK: validated')),None)
        if rc or not ok:raise Halt('catalog check failed '+log.name)
        return dict(passed=True,evidence=[proof(log)],summary=ok)
    command='''set -euo pipefail
cargo test --locked -j2 -p cavetto-capability-gateway --lib persistence::tests -- --nocapture
for i in {1..8}; do cargo test --locked -j2 -p cavetto-capability-gateway --lib conditional_writers_cannot_both_replace_the_same_snapshot; done'''
    if ctx.name=='mac':
        rc,log=flow.execute(ctx,['bash','-ec',command],timeout=680)
    else:
        script='''set -euo pipefail
test "$(cat /tmp/next-revision)" = "$1"
mkdir "$2"
cp -a Cargo.toml Cargo.lock apps crates core renderers tests shared schemas benchmarks assets platforms packages tools "$2"
cd "$2"
python3 -B -c 'import pathlib,tomllib;members=tomllib.loads(pathlib.Path("Cargo.toml").read_text())["workspace"]["members"];assert all((pathlib.Path(p)/"Cargo.toml").is_file() for p in members)'
tar xf -
export CARGO_TARGET_DIR=/next/target CARGO_NET_OFFLINE=true
'''+command
        path='/tmp/store-'+ctx.token
        log=flow.folder/(ctx.token+'-linux.log')
        data=sp.check_output(['tar','--no-xattrs','-cf','-',TARGET],cwd=flow.stage,env=dict(os.environ,COPYFILE_DISABLE='1'))
        with log.open('xb') as out:
            rc=sp.run([I/'run','dx','bash','-ec',script,'--',flow.revision,path],input=data,stdout=out,stderr=sp.STDOUT,timeout=750).returncode
    text=log.read_text(errors='replace')
    count=[int(x) for x in re.findall(r'test result: ok\. (\d+) passed; 0 failed; 0 ignored;',text)]
    if rc or len(count)!=9 or count[0]<4 or count[1:]!=[1]*8 or text.count(TEST+' ... ok')!=9:
        raise Halt('incomplete storage proof '+log.name)
    return dict(passed=True,evidence=[proof(log)],summary=dict(platform=ctx.name,unit=count[0],extra=8,assertion=TEST))

if __name__=='__main__':
    import storage
    run=Delivery(storage,sys.argv[1],REV,stage='store-q1',local='--integrate-local' in sys.argv,origin='store-q1' if '--recheck' in sys.argv else None)
    results=run.flow.run()
    print(results)
    raise SystemExit(int(set(results.values())!={'done'}))
