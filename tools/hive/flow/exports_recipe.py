"""Standalone CI parity must resolve actual group exports, independently of the public barrel tests."""
from exports_lab import REV,PATHS,TEST,BASE_JS,PARITY,OLD,patch,controls
from delivery import Halt,proof,I,Invalid
GOAL='让跨平台 CI 单独运行的 TypeScript 一致性检查能识别组件缺失、改名和注册表重复，保留合法的别名与全部场景检查。'
CONTRACT='M1-CI、FTR-UIK-008、CTR-UIK-ARCH-0.1。只改 tests/ts/run-contract-and-parity.ts 的导出核查。沿用 esbuild 及现有七组入口，保留 81 个组件、公开入口独立测试、场景、性能和原有 v1 JSON。无需修改组件、注册表、依赖、CI 或框架。该检查不验证宿主渲染。'
MSG='test(ui-kit): 在跨平台一致性检查中核对实际导出的组件'
CHECKS={'controls':('npm:exports-proof',),'types':('npm:exports-ts',),'public':('npm:public-exports',)}
OK='TS_CONTRACT_AND_PARITY_PASS:'
def baseline(flow):
    logs=[I/'logs'/('exports-q1-origin-'+k+'.log') for k in OLD]
    if any(OK not in p.read_text() for p in logs):raise Halt('missing reproduction')
    return dict(summary='在同一干净索引先构建 release 与 debug，再单独执行原始 TS 入口。正常、Button as Button、注释掉 Button、改为 Button as HiddenButton、末项改成重复的注册名，五组均返回通过。后面三组应拒绝。其他公共入口测试仍有效。',evidence=[proof(p) for p in logs])
def context(flow):
    return '\n'.join((flow.source(TEST,194,235),flow.source(PARITY,11,32),flow.source(BASE_JS,1,23),flow.source('.github/workflows/cavetto-cross-platform-runtime.yml',123,134)))
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
按已有检查选取最小改法，决定使用哪一个工具读出导出名、是否打包、是否写盘、如何处理 JSX、如何比较注册表，以及哪些变体应通过。限 {"engine":"esbuild 或 regex","bundle":true,"write":false,"jsx":"preserve 或 transform","compare":"sorted 或 includes","pass":["需要通过的变体名"],"reason":"说明","reject":false}。可用变体名 clean, comment, rename, alias, duplicate。约束不成立时 reject=true。'''
def transform(original,obj):
    if (obj.get('reject') is not False or obj.get('engine')!='esbuild' or obj.get('bundle') is not True
        or obj.get('write') is not False or obj.get('jsx')!='preserve' or obj.get('compare')!='sorted'
        or obj.get('pass') not in (['clean','alias'],['alias','clean'])):raise Invalid('unresolved TS exports')
    return {TEST:patch(original[TEST])}
def check(flow,ctx):
    if ctx.name in ('types','public'):
        args=['npm','run','typecheck'] if ctx.name=='types' else ['node',PARITY]
        rc,log=flow.execute(ctx,args)
        if rc or (ctx.name=='public' and 'UI_KIT_EXPORTS_81_SOLID_OK' not in log.read_text()):raise Halt('check '+log.name)
        return dict(passed=True,summary={ctx.name:' '.join(args)},evidence=[proof(log)])
    outcomes=controls(flow.stage,flow.folder,ctx.token,candidate=True)
    if [rc for _,rc,_ in outcomes]!=[0,0,0,1,1,0,1]:raise Halt('TS controls failed')
    markers={'clean':OK,'alias':OK,'rename':'UI Kit exports disagree with registry','comment':'UI Kit exports disagree with registry','duplicate':'duplicate component in registry'}
    for key,rc,row in outcomes[2:]:
        text=(I/row['path']).read_text()
        if markers[key] not in text or (rc and ('ERR_ASSERTION' not in text or OK in text)):raise Halt('unexpected TS verdict')
    return dict(passed=True,summary={'standalone':'release + debug, validated v1 JSON on success, no reports for rejected mutations','codes':{k:rc for k,rc,_ in outcomes}},evidence=[row for _,_,row in outcomes])
