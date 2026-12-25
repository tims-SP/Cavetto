"""Publish the two missing Foundation imports through the common Web asset list."""
from preview_assets import CORE,INTERACTIVE,WEB,COMMON,TEST,PATHS,REV,OLD,patch,SOURCES
from bridge_live import validate
from delivery import proof,Halt,I,Invalid
import subprocess as sp
GOAL='Core Web Preview 随包启动到真实画布，点击 Books 能进入书籍页。交互样例仍能操作，README 和启动帮助描述所带 Linux 桥接程序的实际架构，未知架构不猜测。'
CONTRACT='M1-CI、M2-BOOT。只改 tools 内打包与回归。静态站点和 Preview 共用已有运行时模块的显式清单，Preview 启动页仍单独添加。保留 ABI、源映射、缺失资源阻断与发布顺序。复用 inspect_elf，仅作说明，不替代平台验证。'
MSG='fix(package): 补齐 Web Preview 的 Foundation 模块并标明随包桥接程序架构'
CHECKS={'package':('npm:kit',),'launch':('docker:next','linux:display')}
def baseline(flow):
    for p in (*PATHS,'platforms/web/cavetto-foundation.js','tools/verify_package.py'):
        if sp.check_output(['git','show',OLD+':'+p],cwd=flow.stage)!=sp.check_output(['git','show',REV+':'+p],cwd=flow.stage):
            raise Halt('packaging sources have drifted')
    old=I/'logs/kit-linux-b.log'
    first=I/'logs/preview-imports-red.log'
    red=I/'logs/kit-doc-red.log'
    if 'FAILED (failures=2)' not in red.read_text() or 'FAILED (failures=2)' not in first.read_text():raise Halt('wrong baseline')
    for name in SOURCES:
        asset='cavetto-'+name+'.js'
        if asset not in first.read_text() or 'Core HTTP 404 http://127.0.0.1:8788/platforms/web/'+asset not in old.read_text():raise Halt('no reproduction')
    if 'Core startup Preview could not start' not in old.read_text():raise Halt('missing browser failure')
    return dict(summary='Linux arm64。旧版 README 错标 x86_64。先仅修文案后，实机打包进入 Core 时 Foundation 对 board-item-intake、builtin-access 的动态依赖各返回 404，启动屏幕等待超时。独立双反例均失败，原桥接程序不变、改共享资源后相同浏览器显示主页。',evidence=[proof(p) for p in (old,first,red,I/'logs/kit-linux-c.log')])
def context(flow):
    return '\n'.join((flow.source(CORE,12,25),flow.source(CORE,107,134),flow.source(WEB,18,33),
                      flow.source(INTERACTIVE,88,118),flow.source('platforms/web/cavetto-foundation.js',1,14),
                      flow.source('tools/verify_package.py',26,45)))
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
选择合理的职责和差异，核对现有静态资源、Preview 入口以及两个实际缺口。仅返回 {"missing":["board-item-intake","builtin-access"],"runtime":"shared 或 duplicate","platform":"bridge 或 packager","preview_ui_only":true,"reject":false,"reason":"理由与必要测试"}。真实冲突才 reject=true。'''
def transform(original,decision):
    if (set(decision.get('missing',[]))!=set(SOURCES) or decision.get('runtime')!='shared' or
        decision.get('platform')!='bridge' or decision.get('preview_ui_only') is not True or decision.get('reject') is not False):
        raise Invalid('unresolved Web runtime decision')
    return patch(original)
def check(flow,ctx):
    if ctx.name=='launch':return validate(flow.stage,flow.revision,'kit-'+ctx.token,compiled=True)
    rc,log=flow.execute(ctx,['python3','-B','-m','unittest','-v','tools.tests.test_package_interactive','tools.tests.test_package_core','tools.tests.test_package_web'])
    body=log.read_text()
    if rc or 'Ran 23 tests' not in body or 'skipped' in body or not body.rstrip().endswith('OK'):raise Halt('package checks incomplete')
    return dict(passed=True,summary=dict(packaging=23,assertions=['both Foundation modules included','missing module refuses to publish','ARM64, x86_64 and unknown platform','static site and CLI tests']),evidence=[proof(log)])
