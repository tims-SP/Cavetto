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
- `last_bootstrap_us` 包括上下文、自托管初始化、Realm 和宿主引导。`last_cache_read_us` 与 `last_cache_write_us` 包括摘要核验或计算。`last_compile_us` 包括编码，命中缓存时为零。`last_decode_us` 包括实例化。`last_eval_us` 只计首次脚本调用，后续 Promise 和 Scene 检查点仍计入启动总时长。

这些时间均为单调墙钟时间，包含调度等待。示例取得的 Scene 不能替代实际窗口首帧、交互或生产验收。启动和重载边界见[运行时规范](../../docs/specs/runtime-and-core.md)。
