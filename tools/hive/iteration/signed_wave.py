from agents import *
u='tools/e2e/run-foundation-cli.py'
s='crates/cavetto-foundation-host/src/save.rs'
a='crates/cavetto-foundation-host/src/save/activity.rs'
t='crates/cavetto-core/src/tasks.rs'
r='tools/e2e/run-linux-save-receipt.py'
f='tools/e2e/foundation_task.py'
w='platforms/web/cavetto-web-runtime.js'
b='tools/build-core-web.sh'
i='crates/cavetto-core/src/install/first_install.rs'
v='tools/verify_core_targets.py'
err='原生签名安装回归：第621行首次读到 unknown，之后持续 unknown。Web 故障包启动控制台打印 trial-boot-failure，但校验等 90s 超时，bridge 帧 seq 2，nodeCount 0，无 hostErrors。禁止放宽权限、断言或重写持久化记录。'
jobs=[]
def item(name,kind,goal,src):
 fmt='返回 {"finding":"结论","code":"测试或最小方案"}，中文建议不超过150字。' if kind!='develop' else '返回 {"summary":"摘要","code":"Python 或指定语言的最小源码补丁"}，不超过30行。'
 jobs.append((name,kind,err+goal+fmt,src))
item('native','develop','设计 native 分支，用真实 accepted + provider 已发布状态，复用 hold_writer，在临时目录构造任务终态不可写，禁伪造。',source(u,600,638)+source(r,106,143))
item('native-test','test','指出保留已发布凭据与否的两个独立反例。',source(s,118,157)+source(u,372,390))
item('follow','read','确定真实恢复时 Activity 跟随必要条件和应怎样触发。',source(a,122,190)+source(r,106,143))
item('journal','read','判断为何当前的删 result 做法无效，定位最低层证据。',source(s,116,161)+source(s,425,459))
item('tasks','read','任务声明损坏和正常中断如何区分，如何在真实重启测试。',source(t,631,673)+source(t,305,322))
item('same-profile','read','不删除用户数据，如何让已成功保存后再接受一个新任务，复用同一临时库和输入，避免冲突。',source(u,588,654))
item('contention','test','给测试增加有锁保存与已取消记录并存时的原生回归选择，如何只切中后一次任务。',source(f,43,114)+source(r,105,144))
item('windows','read','分析跨 macOS/Linux/Windows 实际中断的 portable 方案和清理风险。',source(r,93,142)+source(f,11,54))
item('web-case','develop','针对试运行失败未被发现的问题，优先通过现有 Web 页面错误状态或 bridge 状态解决，保持成功判定。',source(u,257,282)+source(w,2574,2604))
item('web-report','develop','从 JS 启动时序出发修复首帧之前已有占位帧导致故障不上报，保留去重和禁迟到污染；写 JS。',source(w,2522,2606))
item('web-test','test','写 JS 回归反例覆盖首帧空场景时已发帧导致错误丢失。',source(w,2571,2606)+source(u,661,682))
item('boot-veto','read','严审启动失败回退下可以接受的错误来源，禁止扩大捕获异常。',source(u,252,280)+source(u,661,678))
item('pack-check','test','审查签名配对不可删掉的校验，避免允许伪造。',source(v,166,181)+source(v,212,240))
item('bash','develop','macOS Bash 3.2 严格运行会空数组报错。写 Bash 最小修复，不关闭严格模式，保留配置和窄路径。',source(b,1,40))
item('install','develop','非 Linux 出现 unused_mut 警告，请最小 Rust 修复，保证 Linux 禁止自动清理及失败不递归删除。',source(i,1,44))
claim_wave('signed',[u,s,a,t,r,f,w,b,i,v],jobs)
