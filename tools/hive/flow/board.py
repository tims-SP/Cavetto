"""Preserve independent legacy permissions and keep paginated Board cursor fencing."""
from pathlib import Path
import os,subprocess as sp,sys
from delivery import Delivery,proof,I,replace,Halt,Invalid
from agents import git
TARGET='apps/foundation/staging-board.tsx'
FIXTURE='tests/ts/run-shell-connection-recovery.ts'
PATHS=[TARGET,FIXTURE]
GOAL='FTR-ECO-003。旧版 Board 只撤保存时保持用户选择且已有阅读操作继续有效。显式条目权限和旧版整体禁用分支都必须通过。'
CONTRACT='只更改应用的绑定和回归测试。保持滑窗的 generation/data/view 绑定、旧按钮不得指向新对象、撤权禁用、状态恢复、现有动作形状和全部原始断言。'
CHECKS={'mac':('stage:board-q1',),'linux':('docker:board-fixture',)}
REV='ebd96f7ee78c2a835c95bc433fd91101073e5f46'
MSG='fix(board): 仅撤销保存权限时保留当前文章的阅读操作'
CASES='shell-connection-recovery board-list board-list-compiled board-document board-files-selection board-files-share-receiver reader-read-save-source'.split()
def baseline(flow):
    red=I/'logs/board-q1-red.log'
    trace=I/'logs/board-q1-traced.log'
    if 'AssertionError [ERR_ASSERTION]: staging-board board-read' not in red.read_text() or 'board-read using 208 live 272' not in trace.read_text():
        raise Halt('unable to reproduce')
    return dict(summary='原测试在两次干净构建复现，最后一轮仅撤销保存再恢复时第 80 行旧阅读节点 208 已被 272 取代，读动作缺失。第 76 行仍可打开同一条。',evidence=[proof(red),proof(trace)])

def context(flow):
    return '\n'.join(flow.source(p,a,b) for p,a,b in [(TARGET,127,143),(TARGET,166,180),(TARGET,203,209),(TARGET,337,364),(FIXTURE,60,82)])

def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+"""
只选实现策略。legacy=read 表示外层保留 id、对象类型与读取状态，移除对保存权限的依赖，内部已有的 saveAllowed 变化只替换保存控件。legacy=all 表示保留所有现有依赖。save=live-id 表示按绑定的 id 核对实时条目后再检查保存权，snapshot 表示复用旧对象。是否保留所有分页游标分量？返回 {"legacy":"read 或 all","save":"live-id 或 snapshot","preserveCursor":true,"reason":"说明反例"}。"""

EXTRA="""// A per-entry save grant can change independently of the readable reference.
const denied = articles.map(item => ({ ...item, canSave: false }));
const granted = articles.map(item => ({ ...item, canSave: true }));
board.update({ items: denied });
const pendingRead = board.target("board-read");
const deniedSave = board.target("save-as");
board.click("save-as", null);
board.update({ items: granted });
board.click("board-read", readAction, pendingRead);
board.click("save-as", null, deniedSave);
const grantedSave = board.target("save-as");
board.click("save-as", { action: "save_as", id: article.id }, grantedSave);
board.update({ items: denied });
board.click("save-as", null, grantedSave);
board.click("board-read", readAction, pendingRead);
board.click("board-next", null);
board.click("board-read", null, pendingRead);
board.click("board-read", { action: "read_collected", id: "first" });
"""

def transform(original,obj):
    if (obj.get('legacy')!='read' or obj.get('save')!='live-id' or obj.get('preserveCursor') is not True or not obj.get('reason')):
        raise Invalid('unsafe binding')
    src=original[TARGET]
    start=src.index('  const [selectedBinding]')
    end=src.index('  const articleEdit',start)
    src=src[:start]+'''  // A paged reference belongs to one projection. In the legacy list a
  // save-only permission change retires the save button, not the Reader link.
  const [selectedBinding] = createSignal<{ key: string; id: string; cursor?: BoardCursor } | undefined>(previous => {
    const entry = item();
    if (!entry) return;
    const cursor = state().view?.cursor;
    const key = cursor
      ? JSON.stringify([entry.id, cursor.generation, cursor.data, cursor.view])
      : JSON.stringify([entry.id, entry.kind, entry.canRead]);
    if (previous?.key === key) return previous;
    return { key, id: entry.id, ...(cursor ? { cursor } : {}) };
  });
'''+src[end:]
    src=replace(src,'''  function saveAs(entry=item(),cursor=state().view?.cursor) {
    if (!entry || state().unavailable || !saveAllowed(entry)) return;''','''  function saveAs(id: string, cursor?: BoardCursor) {
    const entry = item();
    if (!entry || entry.id !== id || state().unavailable || !saveAllowed(entry)) return;''')
    src=replace(src,'''  const readCollected = (entry: BoardItem,cursor=state().view?.cursor) => {
    if (entry.canRead !== true || state().unavailable === true) return;''','''  const readCollected = (id: string, cursor?: BoardCursor) => {
    const entry = item();
    if (!entry || entry.id !== id || entry.canRead !== true || state().unavailable) return;''')
    src=replace(src,'when={selectedBinding()} keyed>{({entry:selected,cursor})=>(','when={selectedBinding()} keyed>{({id: selectedId, cursor}) => (')
    src=replace(src,'readCollected(selected,cursor)','readCollected(selectedId, cursor)')
    src=replace(src,'saveAs(selected,cursor)','saveAs(selectedId, cursor)')
    start=src.index('<Show when={selectedBinding()}')
    end=src.index('<Show when={editKey()}')
    fragment=src[start:end]
    if fragment.count('selected.id')!=4:raise Halt('unexpected selection consumers')
    src=src[:start]+fragment.replace('selected.id','selectedId')+src[end:]
    marker='console.log("SHELL_CONNECTION_RECOVERY_OK");'
    return {TARGET:src,FIXTURE:replace(original[FIXTURE],marker,EXTRA+marker)}

def check(flow,ctx):
    command='''set -euo pipefail
node tools/build.mjs --all --profile=debug
for key in "$@";do
 npm_lifecycle_event=test:ts node tools/run-ts.mjs "tests/ts/run-$key.ts"
 echo "VERIFIED $key"
done'''
    if ctx.name=='mac':
        rc,log=flow.execute(ctx,['bash','-ec',command+'\nnpm run typecheck','--',*CASES],timeout=480)
    else:
        root='/tmp/board-'+ctx.token
        log=flow.folder/(ctx.token+'-linux.log')
        with log.open('xb') as out:
            copy='''set -euo pipefail
test "$(cat /tmp/next-revision)" = "$1"
mkdir "$2"; cp -a apps packages tools tests renderers shared platforms assets tsconfig.json package*.json "$2/"
ln -s /next/node_modules "$2/node_modules"
cd "$2"; tar xf -
mkdir dist
chown nobody:nogroup dist packages/cavetto-test-sdk
if test -f packages/cavetto-test-sdk/index.mjs; then chown nobody:nogroup packages/cavetto-test-sdk/index.mjs; fi
shift 2
setpriv --reuid=nobody --regid=nogroup --clear-groups env HOME="$PWD/dist" PATH=/usr/local/bin:/usr/bin:/bin timeout -k 5s 300s bash -ec "$@"'''
            data=sp.check_output(['tar','--no-xattrs','-cf','-',*PATHS],cwd=flow.stage,env=dict(os.environ,COPYFILE_DISABLE='1'))
            rc=sp.run([I/'run','dx','bash','-ec',copy,'--',flow.revision,root,command,'--',*CASES],
                      input=data,timeout=340,stdout=out,stderr=sp.STDOUT).returncode
    text=log.read_text(errors='replace')
    if rc or 'SHELL_CONNECTION_RECOVERY_OK' not in text or not all(('VERIFIED '+key) in text.splitlines() for key in CASES):
        raise Halt('board compiled check failed '+log.name)
    return dict(passed=True,evidence=[proof(log)],summary=dict(scope=ctx.name+' compiled app tests',tests=CASES,typecheck=ctx.name=='mac'))

if __name__=='__main__':
    import board
    flow=Delivery(board,sys.argv[1] if len(sys.argv)>1 else 'board-q1',REV,stage='board-q1',local='--integrate-local' in sys.argv,
                  origin='board-q1' if '--recheck' in sys.argv else None)
    result=flow.flow.run()
    print(result)
    sys.exit(int(set(result.values())!={'done'}))
