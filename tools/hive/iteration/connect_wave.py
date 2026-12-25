from agents import *
rs='crates/cavetto-foundation-host/src/'
p=rs+'provider_access.rs';b='apps/foundation/staging-board.tsx'; m=rs+'save_mounts.rs'
paths=[p,b,m,rs+'permissions/provider_storage_tests.rs','tools/e2e/run-preview-offline-trace.py','crates/cavetto-dev-host/src/bin/cavetto-web-bridge.rs']
t='仅返回 {"summary":"结论","code":"最小具体修改片段或待证据","test":"回归"}，精确不超过240字。'
context=source(p,186,233)+source(m,58,80)+source('crates/cavetto-core/src/app/mounted.rs',101,131)+source('crates/cavetto-core/src/lib.rs',132,141)
claim_wave('routes',paths,[
('role','develop','两个签名安装真实工作台测试在 Installation::new 拒绝。给出保持内置 artifact 规则，签名仅允许 BOARD FILES 独立的精确同代且存活，不允许只看名称。'+t,context),
('identity','test','集成测试两种安装。签名应用新路径精确 Subject 比较，不能误接受同名重装。给一个原生反例与断言。'+t,context+source(m,991,1019)),
('board','develop','恢复同名兼容：从双栏恢复后 board-selected 为空。不改断言。'+t,source(b,302,334)+source(rs+'permissions/provider_storage_tests.rs',528,572)),
('startup','test','归纳空载/高负载必须测的可核验条件，哪些时长才受1200ms约束，避免错误理解。'+t,source('tools/e2e/run-preview-startup.py',24,81)),
('recorder','review','CLI record start UNSUPPORTED_CAPABILITY，一边独立 SDK 另一边 UI Kit。查找激活入口不一致；不能放宽安全校验。'+t,source(paths[-2],21,45)+source(paths[-2],96,110)+source(paths[-1],386,408)+source('tools/e2e/run-web-preview-recording.py',18,32))])
