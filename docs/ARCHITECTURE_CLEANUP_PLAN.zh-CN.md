# 架构待清理项与收敛计划（EX 台账）

> **Status:** 现行清理计划说明页；机器可读真源为 [architecture-policy.json](architecture-policy.json)，状态以生成块 §3.3 为准。

> 本文件是 [ARCHITECTURE_MAP.zh-CN.md](ARCHITECTURE_MAP.zh-CN.md) §3.3 的人工说明页：机器可读真源是 [architecture-policy.json](architecture-policy.json) 的 `known_violations`，校验由 `python3 tools/docs_catalog.py --check` 执行。本文不新增治理平台、不复制源码签名或构建清单，只记录清理顺序、退出条件与到期约束。

## 1. 规则

- **I1 硬性无例外**：应用与 Core（以及 L1/L2/L3/L5）不得到达 `gpui*` 或 `mozjs`。
- **「例外」一词仅用于 GPUI 上游补丁集**（§3.4，L4 adapter，固定 Zed GPUI v1.30.2）；其余历史越界一律称「待清理违规（`known_violations`）」，必须带 `tracking_issue` 与 `expires_on`。
- 新增未登记越界、重复 id、缺 Issue 或已过期登记都会使 CI 失败；修复后必须删除登记（stale 检测），不得把待清理项当长期豁免。
- 到期日统一为 **2027-06-30**；届时未清理的条目必须由架构评审决定是否续期或拆分为新的显式决定，不能静默保留。

## 2. 待清理台账

| ID | 类型 | 物理单元 | 违反不变式 | 清理 Issue | 退出条件 |
|---|---|---|---|---|---|
| EX-001 | violation | `cavetto-desktop`（`apps/desktop`） | I1, I5 | [#64](https://github.com/tims-SP/Cavetto/issues/64) | 移除对 `gpui` 的直接依赖与原生视图；桌面端由 JSX 本体应用 + Host 契约承载，随后退役 `apps/desktop` 临时实现。 |
| EX-002 | violation | `cavetto-desktop`（`apps/desktop`） | I1, I5 | [#64](https://github.com/tims-SP/Cavetto/issues/64) | 同上，移除 `gpui_platform` 直接依赖；组装根只保留在 L6。 |
| EX-003 | deviation | `cavetto-gpui-host-renderer` → `cavetto-gpui-android-backend` | I6 | [#65](https://github.com/tims-SP/Cavetto/issues/65)（PR #69 已提交方案 B） | 移除 L4 渲染器对 Android 后端的依赖与 `set_android_app` 转发，改由 `cavetto-dev-host-android` 在 L6 直接接线。 |
| EX-004 | violation | `cavetto-gpui-host-renderer`（dev）→ `cavetto-foundation` | I6 | [#66](https://github.com/tims-SP/Cavetto/issues/66) | 已完成（本分支待合并）：`examples/core_desktop.rs` 与 `tests/responsiveness.rs` 迁入 L6 开发宿主 `cavetto-dev-host`；L4 dev-deps 移除上层 app 依赖。L6 开发组装作为集成宿主显式允许 `app` 层依赖。 |
| EX-005 | violation | `cavetto-gpui-host-renderer`（dev）→ `cavetto-dev-runtime` | I4, I6 | [#67](https://github.com/tims-SP/Cavetto/issues/67) | 已完成（本分支待合并）：视觉对比模块 `visual` 下移为 `cavetto-evidence-store::visual`，`cavetto-dev-runtime` 再导出保持 API；L4 `visual_golden` 测试改依赖 L1 `cavetto-evidence-store`，L4 dev-deps 不再依赖 L5。 |
| EX-006 | violation | `@cavetto/app-settings-redux` → `@cavetto/devtools-redux` | I6 | [#68](https://github.com/tims-SP/Cavetto/issues/68) | 已完成（本分支待合并）：`apps/settings-redux` 重新定位为 `L6-dev-composition` 开发/测试组装示例，不再冒充生产 app；生产应用仍不得依赖 devtools。 |

> 状态以 policy JSON 与生成块 §3.3 为准；本表列出时点快照，若 PR 已合并某条而表未同步，以 policy 删除登记后的生成结果为准。

## 3. 建议合并/清理顺序

1. **EX-003（#65 / PR #69）**：最小改动，仅调整 Android 依赖接线，不触碰行为，先合入以缩小 L4 出边。
2. **EX-001 + EX-002（#64）**：退役 `apps/desktop` 临时实现，减少 App→GPUI 违规并推进 I5 单一实现。
3. **EX-004 / EX-005（#66 / #67）**：拆分 host-renderer 的示例与集成测试，移除 L4 dev-deps 反向边。
4. **EX-006（#68）**：收敛 settings-redux 对 devtools-redux 的依赖（删除或迁出上游依赖）。

每一步合并后：删除 `docs/architecture-policy.json` 对应条目 → 运行 `python3 tools/docs_catalog.py --generate && python3 tools/docs_catalog.py --check` → 提交生成块刷新与测试。

## 4. 关联待办（非 EX 越界）

- **A2 就近 README**：仅 `crates/cavetto-core/README.md` 已存在；其余单元 README 属文档补齐项，单独立项跟进，不阻塞架构门禁。
- **A4 历史文档口径**：已对声称 Hermes 为现行引擎的文档补充/更新引擎说明；彻底重写历史设计文档不在本 PR 范围。
- **命名对齐**：`crates/cavetto-foundation-host` 已完成目录名与包名对齐；Rust/TS 测试 SDK 已分别为 `cavetto-test-sdk` 与 `@cavetto/test-sdk`（本分支待合并同步相关引用与生成块）。
