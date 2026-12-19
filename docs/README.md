# Cavetto — 文档总索引

> 先读 [AGENTS.md](../AGENTS.md) 获取硬约束与熵控制流程；先读 [ARCHITECTURE_MAP.zh-CN.md](ARCHITECTURE_MAP.zh-CN.md) 获取六层边界与跨子系统耦合矩阵。全链路检索使用 `python3 tools/docs_catalog.py --trace <名字/ID/文件/符号>`。

## 1. 全局治理与工程规范

- [ARCHITECTURE_MAP.zh-CN.md](ARCHITECTURE_MAP.zh-CN.md) — 分层架构、执行流与 **§4.6 跨子系统耦合矩阵**
- [architecture-policy.json](architecture-policy.json) / [ARCHITECTURE_CLEANUP_PLAN.zh-CN.md](ARCHITECTURE_CLEANUP_PLAN.zh-CN.md) — 机器校验策略与待清理台账
- [PROJECT_NAMING_AND_REBRANDING_PLAN.md](PROJECT_NAMING_AND_REBRANDING_PLAN.md) — Cavetto 规范术语与命名边界
- [RUST_STYLE.md](RUST_STYLE.md) / [TYPESCRIPT_STYLE.md](TYPESCRIPT_STYLE.md) — Rust 与 TS/Solid 2 工程规范

- [standards-policy.md](standards-policy.md) — 规范权威、适用范围、上游采纳与冲突裁决；[`references/`](references/) 为非规范性上游参考

## 2. 现行规范与契约（[`docs/specs/`](specs)）

| 规范 | 覆盖范围 |
|---|---|
| [runtime-and-core.md](specs/runtime-and-core.md) | SpiderMonkey JS 运行时、WASI 调试边界、SM0–SM7、Core 协调与三空间存储 |
| [scene-and-host.md](specs/scene-and-host.md) | Scene 事务协议、`Mutation`、Host 节点/属性/事件与 GCP 语义投影 |
| [motion.md](specs/motion.md) | Motion 引擎四正交轴、H01–H20 架构硬场景与 DevTools 时钟/评估 |
| [gpui-backend.md](specs/gpui-backend.md) | UI 后端自治边界、Zed GPUI `v1.30.2` 固定基线、合成器/2D 变换/模糊 |
| [capability-and-platform.md](specs/capability-and-platform.md) | Capability Registry、动态权限、Network Gateway、Environment 与 Android 适配 |
| [dev-runtime-control-plane.md](specs/dev-runtime-control-plane.md) | DevTools 控制面、Session/Lease、实时介入、热更新与远程调试 |
| [evidence-replay-and-testing.md](specs/evidence-replay-and-testing.md) | SQLite Evidence Store、事件目录、确定性回放、覆盖账本与 Debug-First 测试标准 |
| [devtools-and-ci-runbook.md](specs/devtools-and-ci-runbook.md) | 最短调试回路、SSH Runner 调试与六端 G1–G5 验收门禁 |
| [node-compat.md](specs/node-compat.md) / [node-api-ledger.md](specs/node-api-ledger.md) | Node.js API 兼容策略（Linux 优先 / 六端对齐）与全量模块台账 |

## 3. 产品目录、视觉与非规范目录

- [全局功能地图](FEATURE_MAP.zh-CN.md) 从界面操作、功能名或控件 ID 查到规范、实现、测试、平台与任务。同步方式见[维护说明](product/README.md#feature-map)。
- [Cavetto 项目功能树（PR #167 快照）](evidence/CAVETTO_FEATURE_TREE_PR167.zh-CN.md) 按应用和页面列出操作，附组件、MCP 接口、Node.js 兼容台账和功能编号。
- **产品目录（SSOT）**：[`product/catalog.json`](product/catalog.json)（只读汇总与引用矩阵：[`product/feature-catalog.md`](product/feature-catalog.md) · [`product/README.md`](product/README.md) · [`product/feature-inbox.md`](product/feature-inbox.md)）
- **品牌、设计与组件体系**：[`brand/`](brand) · [`design-system/`](design-system) · [`ui-kit/`](ui-kit)
- **非规范目录（不约束现行实现）**：[`rfcs/`](rfcs)（待转正生态/Shell/TV 提案）· [`research/`](research)（研究交接）· [`evidence/`](evidence)（历史验证快照与基线数据）· [`archive/`](archive)（已退役 Hermes 与旧设计归档）
