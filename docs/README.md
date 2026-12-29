# Cavetto — 文档总索引

从根 [AGENTS.md](../AGENTS.md) 接手任务，按 [架构总览](ARCHITECTURE_MAP.zh-CN.md) §1、§2、§4.6 核对分层和联动关系。下面以文章保存为例，在仓库根定位功能、上游契约和共享组件的其他使用方。

```sh
python3 tools/docs_catalog.py --trace apps/foundation/file-manager.tsx | python3 -c 'import json, sys; print(json.load(sys.stdin)["matched_entities"])'
python3 tools/docs_catalog.py --context FTR-ECO-003
python3 tools/docs_catalog.py --impact FTR-ECO-003
python3 tools/docs_catalog.py --impact CMP-FOUNDATION-APPS
```

先查[功能验收](product/features/FTR-ECO-003-article-save.md)，再看实际调用方。只看功能依赖会漏掉同一组件承载的其他行为。需要历史、符号和测试时再看完整 `--trace` 输出。

## 产品使用入口

- **Linux 安装与首用**：从 [Linux 指南](../platforms/linux/README.txt) 安装、打开桌面，按 First steps 完成阅读、收藏、另存和重开。
- **正式 Web 与开发预览**：从根 README 的[独立静态 Web 入口](../README.md#use-the-standalone-web-site)构建并托管正式站点；[Browser development](../README.md#browser-development) 是 Web Preview 开发桥，两者分别验收。
- **授权与恢复**：沿[文章工作流](product/features/FTR-ECO-003-article-save.md#confirmed-local-saves)恢复访问并重新发起另存；[本地来源](product/features/FTR-ECO-003-article-save.md#local-sources-and-consent)说明导入授权，[存储边界](product/features/FTR-ECO-003-article-save.md#platform-storage-and-animation)说明浏览器资料保留。交付状态仍查[产品目录](product/feature-catalog.md#六端选型与验收)。

## 文档写在哪里

先按名称、别名和职责搜索已有页面。一个事实只在负责它的地方维护，其他页面链接过去。任务计划、调试流水、交接和完成总结留在对话或 PR，仓库中只保留可复用的结论。

| 要维护的内容 | 写入位置和边界 |
|---|---|
| 项目入口、全局边界、模块用法 | 根 [README](../README.md) 讲运行入口，根 [AGENTS.md](../AGENTS.md) 讲协作。架构只改总览和策略。模块内就近更新 README，不在根目录或源码旁另建方案、进度或总结。 |
| 产品行为与验收 | 按[产品目录规则](product/README.md)维护。候选进 [Inbox](product/feature-inbox.md)，简单功能只登记目录。领域页和复杂功能页分别登记为 `doc_path`、`spec_path`。状态、依赖、证据索引只写 `catalog.json`。 |
| 现行技术契约与操作步骤 | 在下表对应规范、Schema 或所属设计契约原位改。全局治理页和 `specs/` 新页从本索引直接链接。更新消费者与测试，删除已失效的现行说明。 |
| 方案、调研、验证记录 | 分别归入 `rfcs/`、`research/`、`evidence/`。证据标明版本、平台和复现方式。转正后将有效结论并回所属契约，确有保留价值的退役材料进 `archive/`。 |
| 上游资料 | 按[归档约定](references/README.md)保留上游资料。上游指令文件使用 `UPSTREAM-` 前缀，内部相对链接照常校验。 |

提交前检查新增文件和 `git diff`，运行 `python3 tools/docs_catalog.py --check`。检查能发现路径和登记错误，内容是否重复、其他功能是否退化仍要结合实际改动判断。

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
| [rune-backend.md](specs/rune-backend.md) | Rune 官方依赖、Host 渲染与输入边界、变换和合成效果的逐端验收 |
| [capability-and-platform.md](specs/capability-and-platform.md) | Capability Registry、动态权限、Network Gateway、Environment 与 Android 适配 |
| [dev-runtime-control-plane.md](specs/dev-runtime-control-plane.md) | DevTools 控制面、Session/Lease、实时介入、热更新与远程调试 |
| [evidence-replay-and-testing.md](specs/evidence-replay-and-testing.md) | SQLite Evidence Store、事件目录、确定性回放、覆盖账本与 Debug-First 测试标准 |
| [devtools-and-ci-runbook.md](specs/devtools-and-ci-runbook.md) | 开发流程与验证批次、最短调试回路、SSH Runner 调试与六端 G1–G5 验收门禁 |
| [node-compat.md](specs/node-compat.md) / [node-api-ledger.md](specs/node-api-ledger.md) | Node.js API 兼容策略（Linux 优先 / 六端对齐）与全量模块台账 |

## 3. 产品目录、视觉与非规范目录

- **产品目录（SSOT）**：[`product/catalog.json`](product/catalog.json)（只读汇总与引用矩阵：[`product/feature-catalog.md`](product/feature-catalog.md) · [`product/README.md`](product/README.md) · [`product/feature-inbox.md`](product/feature-inbox.md)）
- **品牌、设计与组件体系**：[`brand/`](brand) · [`design-system/`](design-system) · [`ui-kit/`](ui-kit)
- **非规范目录（不约束现行实现）**：[`rfcs/`](rfcs)（待转正生态/Shell/TV 提案）· [`research/`](research)（研究交接）· [`evidence/`](evidence)（历史验证快照与基线数据，含 [2026-12-19 GitHub 全量核对](evidence/github-audit-2026-12-19.json)）· [`archive/`](archive)（已退役 Hermes 与旧设计归档）
- 通用颜色 Token 提案 — [设计目标](rfcs/COLOR_TOKEN_DESIGN_GOALS.md) · [v1 规则、计算与组合场景](rfcs/COLOR_TOKENS.md) · [明暗输入、配对与状态样本](rfcs/color-tokens.v1.json)
- [Agent 指令与 MCP 设计对照](research/AGENTS_AND_MCP.zh-CN.md) — 平台加载规则、开源项目实例、Cavetto 工具清单实测与验收示例（调研）
