from agents import *
p='crates/cavetto-core/src/install.rs'
f='crates/cavetto-foundation-host/src/save_mounts.rs'
t=source(p,59,78)+source(p,529,547)+source(p,583,606)+source(p,689,723)+source(f,975,1003)+source('crates/cavetto-core/src/package.rs',274,283)
claim_wave('rebind',[p,f],[
('core','develop','签名的 Manifest 包保留数据重装出现旧授权所有者不一致，而独立签名 JS 已有重绑路径。在 select 现有身份/版本/墓碑检查后仅做最小修复。不得在启动时重绑，不更改自身无 manifest 的低级 install。仅回 {"summary":"原因","predicate":"对 revision 的 Rust 条件","check":"回归测试"}，最多120字。',t),
('test','test','用真实工作台测试检查首次、重装的用户数据、权限所有者和过期操作隔离，不直接修改许可。仅回 {"summary":"测试","code":"最少增量断言"}，总计240字。',t+source('crates/cavetto-capability-gateway/src/app_gateway.rs',168,196)),
('authorize','review','检查在通过身份、版本和同 schema 检查后将原 signed_app() 入口扩展到有清单的保留重装，保留 record.installation.is_none 和 Owned。分析不可变约束。严禁提出任何绕过检查的方法。仅回 {"summary":"核对结果","risk":"遗漏场景"}，不超过180字。',t)])
