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
