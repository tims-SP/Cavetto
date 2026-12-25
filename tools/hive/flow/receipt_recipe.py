"""Require evidence for both the interrupted publication and the later conflict across restart."""
import json,re,subprocess as sp,sys
from graph import I,Halt
from delivery import proof,replace,digest,Invalid,verify
from host_checks import run
from pathlib import Path
REV='002fedd36bb3627f9d93b12526e4785bc90d559a'
T='tools/e2e/foundation_task.py'
R='tools/e2e/run-foundation-cli.py'
U='tools/tests/test_foundation_access.py'
PATHS=(T,R,U)
GOAL='在签名应用恢复的真实桌面测试中，报告重启后回执字节未变必须有独立的退出前证据。'
CONTRACT='FTR-ECO-003。保留应用热重载的原始成功发布断言。后续用户再次明确保存出现冲突，重启前必须核对这份新回执，重启后逐字节比较，并保留任务 ID、失败状态和 revision 检查。不改变用户数据、应用行为、浏览器和移动端分支。'
MSG='test(save): verify the conflict publication across a signed desktop restart'
CHECKS={'unit':(),'linux':('linux:display','docker:next')}

def results(path):
    lines=[s for s in path.read_text().splitlines() if s.startswith('CAVETTO_FOUNDATION_PASS ')]
    if len(lines)!=1:raise Halt('missing desktop receipt')
    obj=json.loads(lines[0].split(' ',1)[1])
    item=obj['native_recovery']
    if (obj['platform']!='desktop' or item['outcome']!='unknown' or item['publication_unchanged'] is not True
        or not item['task'] or not any(v['execution_mode']=='native-window' and v['backend']=='rune' for v in obj['engine_checks'])):
        raise Halt('recovery mismatch')
    return item

def baseline(flow):
    paths=[I/'logs'/('receipt-002f-'+s+'.log') for s in ('before','observe')]
    for path in paths:
        results(path)
        if digest(flow.original[T].encode())+'  '+T not in path.read_text():raise Halt('wrong source')
    tags=[x for x in paths[1].read_text().splitlines() if x.startswith(('OBSERVATION ','CROSS_RESTART ','CHANGED_COPY '))]
    if tags!=['OBSERVATION reloaded True saved','OBSERVATION before_exit False conflict','OBSERVATION restarted False conflict',
              'CROSS_RESTART True','CHANGED_COPY accepted True']:raise Halt('no negative control')
    stage=I/'logs'/'002f-desktop-stage.log'
    if not stage.read_text().endswith('STAGED host-002f desktop '+REV+'\n'):raise Halt('wrong desktop')
    return dict(summary='原始签名桌面用例通过。在隔离安装的另一轮真实操作中记录 '+', '.join(tags)+
                '。CHANGED_COPY 是重启后在临时目录中复制当前回执，只追加一个空格后调用原断言。未改实际工作区或用户文件。',
                evidence=[proof(p) for p in [*paths,stage]])

def context(flow):
    return flow.source(T,134,165)+flow.source(R,605,646)+flow.source(R,658,674)+flow.source(R,778,786)

def proposal(flow,prior):
    return context(flow)+'\n'+prior['summary']+'''
判断重启的正确参照点和比较方式，是否需要保留 VM 重载时校验，以及何种对照能识别错误。若证据不足设置 reject。仅返回 {"reference":"original_save|confirmed_conflict_before_exit|after_restart","comparison":"bytes|json","keep_reload_check":true,"keep_journal_check":true,"control":"extra_space|different_task_only","reject":false,"reason":"具体理由"}。'''

HELPER='''def snapshot_conflict(interruption, conflict):
    """The explicit retry superseded the interrupted save before the process exited."""
    _, _, _, proof, _ = interruption
    current = proof.read_bytes()
    assert conflict["status"] == "conflict" and json.loads(current)["result"] == conflict
    return current


def verify_restarted_task(interruption, before_restart):
    task, journal, accepted, proof, _ = interruption'''

TESTS=r'''

class RestartPublicationTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.proof = Path(temp.name) / "last-save.json"
        self.journal = Path(temp.name) / "task.json"
        self.conflict = {"status": "conflict", "file": "Documents/article.txt"}
        self.proof.write_text(json.dumps({"result": self.conflict}))
        accepted = b'{"snapshot":{"id":"task-1234","revision":1,"status":"Accepted"}}'
        self.interruption = ("task-1234", self.journal, accepted, self.proof, b'{"result":{"status":"saved"}}')
        self.snapshot = {"id": "task-1234", "revision": 2, "status": {"Failed": "UnknownOutcome"}}
        self.journal.write_text(json.dumps({"snapshot": self.snapshot}))

    def test_restart_preserves_the_later_conflict_byte_for_byte(self):
        before = snapshot_conflict(self.interruption, self.conflict)
        result = verify_restarted_task(self.interruption, before)
        self.assertTrue(result["publication_unchanged"])
        self.assertEqual(result["outcome"], "unknown")
        self.proof.write_bytes(before + b" ")
        with self.assertRaisesRegex(AssertionError, "publication changed"):
            verify_restarted_task(self.interruption, before)
        self.proof.unlink()
        with self.assertRaises(FileNotFoundError):
            verify_restarted_task(self.interruption, before)

    def test_snapshot_must_match_the_observed_conflict(self):
        with self.assertRaises(AssertionError):
            snapshot_conflict(self.interruption, dict(self.conflict, file="another.txt"))
        self.proof.write_bytes(self.interruption[-1])
        with self.assertRaises(AssertionError):
            snapshot_conflict(self.interruption, {"status": "saved"})

    def test_preserved_publication_does_not_prove_task_recovery(self):
        before = snapshot_conflict(self.interruption, self.conflict)
        for field, value in (("id", "other"), ("status", "Accepted"), ("revision", 1)):
            with self.subTest(field=field):
                snapshot = {**self.snapshot, field: value}
                self.journal.write_text(json.dumps({"snapshot": snapshot}))
                with self.assertRaises(AssertionError):
                    verify_restarted_task(self.interruption, before)
'''

def transform(original,obj):
    expected=dict(reference='confirmed_conflict_before_exit',comparison='bytes',keep_reload_check=True,
                  keep_journal_check=True,control='extra_space',reject=False)
    if (set(obj)!=set(expected)|{'reason'} or any(type(obj[k])!=type(v) or obj[k]!=v for k,v in expected.items())
             or not isinstance(obj['reason'],str) or len(obj['reason'].strip())<8):raise Invalid('unresolved restart boundary')
    t=replace(original[T],'def verify_restarted_task(interruption):\n    task, journal, accepted, _, _ = interruption',HELPER)
    mark='    return {"task": task[:8], "outcome": "unknown", "publication_unchanged": True}'
    t=replace(t,mark,'    assert proof.read_bytes() == before_restart, "Save publication changed across restart"\n'+mark)
    old='from foundation_task import interrupt_native_publication, verify_native_recovery, verify_restarted_task'
    r=replace(original[R],old,'''from foundation_task import (
                    interrupt_native_publication, snapshot_conflict, verify_native_recovery, verify_restarted_task,
                )''')
    mark='        assert until(receipt)["status"] == "conflict"\n        assert read_file(file) == preserved'
    r=replace(r,mark,'''        conflict = until(receipt)
        assert conflict["status"] == "conflict"
        assert read_file(file) == preserved''')
    r=replace(r,'    def save_archive():','''        if install and not browser:
            before_restart = snapshot_conflict(interruption, conflict)

    def save_archive():''')
    r=replace(r,'native_recovery = verify_restarted_task(interruption)',
                'native_recovery = verify_restarted_task(interruption, before_restart)')
    u=replace(original[U],'import subprocess\n','import json\nfrom pathlib import Path\nimport subprocess\nfrom tempfile import TemporaryDirectory\n')
    line='from tools.e2e import foundation_access as access'
    u=replace(u,line,line+'\nfrom tools.e2e.foundation_task import snapshot_conflict, verify_restarted_task')
    return {T:t,R:r,U:u+TESTS}

def check(flow,ctx):
    if ctx.name=='unit':
        rc,log=flow.execute(ctx,[sys.executable,'-B','-m','unittest','-v','tools.tests.test_foundation_access'])
        text=log.read_text()
        if rc or text.count('RestartPublicationTest.test_')!=3 or not text.rstrip().endswith('OK'):
            raise Halt('restart controls failed')
        return dict(passed=True,evidence=[proof(log)],summary='临时目录正例、字节差异、回执缺失、错文件、旧状态和任务 ID、修订号、状态负例均通过。')
    log=flow.folder/(ctx.token+'-signed.log')
    output='/tmp/signed-'+ctx.token
    script=SIGNED.replace('OUT_PATH',output)
    run(flow.stage,log,'restart',revision=REV,allowed=PATHS,script=script)
    item=results(log)
    dest=flow.folder/(ctx.token+'-desktop')
    sp.run([I/'run','docker','cp','cavetto-p0:'+output+'/report',dest],check=True,timeout=40)
    captures=sorted(dest.glob('*.png'))
    if not any(p.name.startswith('08-recovered') for p in captures):raise Halt('recovery not captured')
    return dict(passed=True,evidence=[proof(log),*[proof(p) for p in captures]],
                summary={'signed Linux Xvfb Rune':'verified interruption, retry conflict, restart and rollback',
                         'recovery':item,'captured':len(captures),'unverified':['mobile','web','other desktop platforms']})

SIGNED=r'''chmod 755 "$work"
src=/tmp/host-002f-linux
(cd "$src" && test "$(cat revision)" = "002fedd36bb3627f9d93b12526e4785bc90d559a" &&
 echo "0afc581c8e845adb3c988722b91e653572739cc53f24d67b67c9bd38461b55f4  build.sha256" |sha256sum -c --quiet - && sha256sum -c --quiet build.sha256)
ln -s "$src/target" target
ln -s "$src/dist" dist
sha256sum target/release/cavetto-dev target/release/cavetto-dev-host
out=OUT_PATH
mkdir -m 700 "$out"
chown nobody:nogroup "$out"
setpriv --reuid=nobody --regid=nogroup --clear-groups env -i HOME="$out" XDG_RUNTIME_DIR="$out" PATH=/opt/test/bin:/usr/local/bin:/usr/bin:/bin RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null PYTHONDONTWRITEBYTECODE=1 timeout -k 6s 440s python3 -Bu tools/e2e/run-foundation-cli.py --cli target/release/cavetto-dev --host target/release/cavetto-dev-host --task --signed --out "$out/report"
'''
