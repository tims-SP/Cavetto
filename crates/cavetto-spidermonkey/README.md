# cavetto-spidermonkey

> 架构定位：`L4-adapter` · `DOM-FRM` · `CMP-CAVETTO-SPIDERMONKEY` · **SpiderMonkey JS 引擎适配器、Stencil 缓存与原生/WASI 执行**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 在独立 SpiderMonkey worker/线程拥有的上下文中运行受信任 JS，事务性交付输入与 Scene 变更，支持 Stencil/字节码缓存以及 Native/WASI（WASM Worker）执行路径；是当前唯一现行 JS 引擎适配器。

## 非职责与边界
- 不实现业务应用与 UI 渲染；Hermes/HBC/JSI 实现为已退役历史路径，不作为本 crate 的对应能力。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：SpiderMonkey 嵌入、上下文/worker 管理、缓存与调试接口；`examples/`、`tests/`：执行与集成验证；独立 `Cargo.toml` workspace 参与 `cargo metadata` 解析。

## 测试与验证入口
- `cargo test --manifest-path crates/cavetto-spidermonkey/Cargo.toml`（需 Rust 工具链与 SpiderMonkey 依赖）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。

## 原生启动测量

使用本机可信构建的应用和独立临时目录。示例要求同名 `.manifest.json`，只核对源码摘要，不建立发布者信任。应用运行时没有预先授予的能力。

```sh
npm run build
cargo build --manifest-path crates/cavetto-spidermonkey/Cargo.toml --features devtools --example startup
data=$(mktemp -d)
for phase in cold warm
do
  echo "$phase"
  cargo run --manifest-path crates/cavetto-spidermonkey/Cargo.toml --features devtools --example startup -- "$data" dist/settings-solid.debug.js
done
```

两次命令各启动一个新进程，第二次复用第一份 Stencil。比较 `stats.hits` 和 `stats.compiles` 确认实际路径。移除两个 `--features devtools` 可比较无调试器构建。性能报告需固定产物摘要、编译模式、机器负载和并发度。

- `elapsed_us` 从读文件起计到应用首次返回，含侧车清单验证、Runtime 初始化和激活。计时不包含 Cargo、进程装载或窗口绘制。
- `init_us` 包含共享引擎句柄获取时间 `stats.engine_init_us`。同一进程后续 Runtime 可能复用句柄。
- `activate_us` 包括权限准备及 worker 启动。`stats.last_startup_us` 从 VM 创建起计到首次 Scene 或失败。`last_source_bytes` 为 JS 的 UTF-8 字节数。
- `last_bootstrap_us` 包括上下文、自托管初始化、Realm 和宿主引导。`last_cache_read_us` 与 `last_cache_write_us` 包括摘要核验或计算。`last_compile_us` 包括编码，命中缓存时为零。`last_decodes` 统计本次启动从校验通过的缓存尝试解码的次数。首次编译直接实例化内存中的 Stencil，次数为零。`last_decode_us` 包括解码和实例化，即使未解码也可能非零。`last_eval_us` 只计首次脚本调用，后续 Promise 和 Scene 检查点仍计入启动总时长。
- `last_cache_failures` 只报告本次启动的缓存失败阶段和类别，包括清理失败。读写错误不计作内容失效，写入失败仍使用本次编译结果。

这些时间均为单调墙钟时间，包含调度等待。示例取得的 Scene 不能替代实际窗口首帧、交互或生产验收。启动和重载边界见[运行时规范](../../docs/specs/runtime-and-core.md)。

## 原生暂停与执行预算

启用 `devtools` 时，每个应用代次的 SpiderMonkey 所有者独立处理断点和单步。暂停后由该实例的 `DebugControl` 接收帧求值、继续与断开命令。只有等待下一条调试指令期间停止计算执行时间。帧表达式、从断点到下一个断点的执行和宿主检查点共享本轮剩余预算。预算耗尽时，宿主会中断该实例并使旧的暂停标识失效。

单次暂停最多 120 秒，控制者租约先到期时提前结束。调试端显式断开时清空断点及单步钩子，后续可以重新设断点。宿主退出时永久关闭该代次的调试入口，再等待工作线程退出。RPC 和 CLI 用法见[远程暂停调试](../../docs/specs/dev-runtime-control-plane.md#4-远程暂停调试debugpausecontroller)。浏览器 Worker 不提供原生作用域调试。

在仓库根运行 `cargo test --manifest-path crates/cavetto-spidermonkey/Cargo.toml --features devtools --test paused_turns` 可验证真实 VM 的断开重连、暂停租约和帧求值中断。该测试不经过窗口或网络传输。

同代阶段与执行额度机制见[运行时规范](../../docs/specs/runtime-and-core.md)。纯标准库生产状态模块可用 `rustc --edition=2021 --test crates/cavetto-spidermonkey/src/lifecycle.rs` 独立验证；这不替代真实 VM 的 `lifecycle_changes_live_budget_without_replacing_the_generation` 或 Host owner 集成测试，也不代表平台前后台事件已接通。
