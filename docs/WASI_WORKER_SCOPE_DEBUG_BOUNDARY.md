# WASI Worker Scope Debugger 边界决策

日期：2026-12-18  
关联：Issue #57 / FTR-FRM-010 / WP-57.2

## 决策

当前版本的 Web/WASI worker 路径**不提供** paused VM 栈帧/作用域变量调试能力。对 `debug.snapshot`、`debug.set_variable`、`debug.eval_frame`、`debug.breakpoints.set` 等需要 scope debug 的请求，Web bridge 与 WASI worker host 必须 fail-closed，返回协议错误码 `UNSUPPORTED_CAPABILITY`，不得返回伪造快照、静默成功或降级为空实现。

原生开发 Host（Debug/DevTools 路径）继续提供已实现的真实 paused VM 调试能力：断点、暂停、单步、表达式求值、帧变量读写与暂停快照。两条路径的差异必须在协议层显式可见。

## 原因

1. SpiderMonkey WASI Worker 当前没有跨 Worker/浏览器桥暴露可安全暂停、枚举词法作用域与写回变量的调试通道；在缺少该协议时伪造能力会误导应用开发者。
2. 调试通道涉及宿主授权、暂停期间消息处理、Worker 线程阻塞与内存安全边界，不能作为普通 Web bridge 方法的顺手扩展。
3. 与 `storage.sync` 等边界一致，Cavetto 对未实现能力采用显式 `UNSUPPORTED_CAPABILITY`，避免“看起来支持但实际无效”。

## 验证

- `crates/cavetto-dev-runtime/src/lib.rs` 中 web/WASI MinimalNoopHost 测试覆盖：
  - `debug.snapshot` 返回 `UNSUPPORTED_CAPABILITY`；
  - `debug.breakpoints.set` 返回 `UNSUPPORTED_CAPABILITY`；
  - 直接 host 调用 `debugger_snapshot`、`debugger_set_variable_in_frame`、`debugger_eval_in_frame`、`set_breakpoint` 返回明确 `UNSUPPORTED_CAPABILITY`。
- 原生命中路径由 `crates/cavetto-spidermonkey/tests/runtime.rs` 的真实 DevTools witness 覆盖。

## 后续进入条件

若产品需要 Web/WASI 真实断点调试，必须另立设计任务，至少明确：

- worker 到浏览器/宿主桥的调试控制协议与版本协商；
- 暂停状态下宿主事件、定时器、Promise/任务队列的隔离策略；
- 调试授权的来源、范围与撤销；
- 跨 Worker/跨线程暂停、恢复、断开与超时语义；
- 在真实 WASI Worker 与浏览器环境中的集成测试与证据格式。
