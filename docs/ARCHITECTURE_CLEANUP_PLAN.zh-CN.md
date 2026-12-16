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
| EX-003 | deviation | `cavetto-gpui-host-renderer` → `cavetto-gpui-android-backend` | I6 | [#65](https://github.com/tims-SP/Cavetto/issues/65)已完成（PR #69） | 移除 L4 渲染器对 Android 后端的依赖与 `set_android_app` 转发，改由 `cavetto-dev-host-android` 在 L6 直接接线。 |
| EX-004 | violation | `cavetto-gpui-host-renderer`（dev）→ `cavetto-foundation` | I6 | [#66](https://github.com/tims-SP/Cavetto/issues/66) | 已完成：`examples/core_desktop.rs` 与 `tests/responsiveness.rs` 迁入 L6 开发宿主 `cavetto-dev-host`；L4 dev-deps 移除上层 app 依赖。L6 开发组装作为集成宿主显式允许 `app` 层依赖。 |
| EX-005 | violation | `cavetto-gpui-host-renderer`（dev）→ `cavetto-dev-runtime` | I4, I6 | [#67](https://github.com/tims-SP/Cavetto/issues/67) | 已完成：视觉对比模块 `visual` 下移为 `cavetto-evidence-store::visual`，`cavetto-dev-runtime` 再导出保持 API；L4 `visual_golden` 测试改依赖 L1 `cavetto-evidence-store`，L4 dev-deps 不再依赖 L5。 |
| EX-006 | violation | `@cavetto/app-settings-redux` → `@cavetto/devtools-redux` | I6 | [#68](https://github.com/tims-SP/Cavetto/issues/68) | 已完成：`apps/settings-redux` 重新定位为 `L6-dev-composition` 开发/测试组装示例，不再冒充生产 app；生产应用仍不得依赖 devtools。 |

> 状态以 policy JSON 与生成块 §3.3 为准；当前 `known_violations` 已完成清理（EX-001/EX-002 随 `cavetto-desktop-host` 迁入 L6 生产组装消除）。

## 3. 清理记录

EX-001/EX-002（#64）、EX-003（#65）、EX-004（#66）、EX-005（#67）、EX-006（#68）均已清理。

## 4. 关联待办与未完结任务台账（非 EX 越界）

以下事项来自 PR #63 治理收敛后的遗留工程尾项以及目标架构对照核查，均**尚未闭环**，不得标为完成：

### 4.1 明确过渡：桌面端原生 GPUI 视图退役与 SolidJS 唯一上层 UI 收口
- **`crates/cavetto-desktop-host`（`cavetto-desktop`）明确为阶段性过渡实现**：当前内部仍保留用 Rust/GPUI 直接编写的原生视图（包括尚未在 TSX 端覆盖的照片查看器、视频播放器、电子书阅读器，以及模块内直连的文件/WebDAV/媒体逻辑）。
- **既定方向与平权原则**：**后续所有上层 UI 只使用 SolidJS（TSX + SpiderMonkey + Scene/Host）编写**，不再新增 Rust/GPUI 直连上层应用视图。基础 App 与普通 App **权限完全一致**（仅在产品设计中承担更多默认角色与生态职责，不享有 Core 私有权限或免授权特权）。
- **待完成收口**：将照片、视频、电子书等能力迁入 SolidJS（TSX）+ Capability Gateway + `Surface`/`Feature` 应用生态后，退役 `cavetto-desktop-host` 中的原生 UI 视图，并同步清理 `apps/desktop/tests/` 遗留目录，使内置基础能力与普通 App 运行在同一平权权限边界上。

### 4.2 Rust 工具链与规范尾项（见 `RUST_STYLE.md` §5、§7.1 及 `docs/references/rust/`）
- **`spidermonkey.rs` 缩小 `unsafe` 作用域并补齐 `// SAFETY:` 注释**：PR #63 在 `crates/cavetto-spidermonkey/src/spidermonkey.rs` 为满足 `unsafe_op_in_unsafe_fn` 将 9 处 `unsafe fn` / `unsafe extern "C" fn`（`check_interrupt`、`track_rejection`、`console_log`、`emit`、`capability`、`callback`、`debug_exchange_pause`、`debug_reply`、`debug_eval_with_permit`）整个函数体包进了 `unsafe { ... }`，未缩小 `unsafe` 块边界也未逐块补齐 `// SAFETY:` 安全前提说明（对照 Google Rust Style Guide 与 Microsoft `M-UNSAFE`）。
- **3 个 Android 清单未使用依赖**：审计并清理 `cavetto-bench-android`（`cavetto-bench-core`）、`cavetto-dev-host-android`（`serde_json`）、`cavetto-gpui-android-backend`（`gpui`）在真实 Android 目标下的依赖必要性。
- **格式化与 Clippy CI 门禁**：仓库存量约 1239 处 rustfmt hunk 尚未完成一次纯格式化基线提交；`cargo fmt --all -- --check` 与 `cargo clippy --workspace --all-targets`（存量约 214 行既有告警）尚未接入 `.github/workflows` 作为 check-in gate（对照 Microsoft `M-STATIC-VERIFICATION`）。
- **视觉黄金基准复验**：`cavetto-gpui-host-renderer --test visual_golden` 的 `golden_button_dialog_and_negative_defects` 在软件 Vulkan 下存在像素差异记录，需在参考 CI 渲染环境独立复验。

### 4.3 TypeScript / SolidJS 工程与规范尾项（见 `TYPESCRIPT_STYLE.md` 及 `docs/references/{typescript,solid}/`）
- **清理 PR #63 及衍生代码中残留的 `any`**：替换 `packages/cavetto-test-sdk/src/index.ts`（`RuntimeResponse<T = any>`、`diagnostics?: any[]`、`catch (err: any)`）以及 `tests/ts/run-redux-property-tests.ts`、`tests/ts/run-contract-and-parity.ts`、`tests/ts/run-runtime-suite.ts` 中的 `any` / `as any` 为具体类型或 `unknown` + 边界收窄（若测试 mock 确需 `any`，须写明理由）。
- **JSX 类型所有权收口与消除全局污染**：目前 5 个应用的 `apps/*/jsx.d.ts` 使用全局 `declare global { namespace JSX { type Element = any; } }`；需按 `TYPESCRIPT_STYLE.md` §7 收敛为 `renderers/solid` 提供 `jsx-runtime`/`jsx-dev-runtime` 类型并通过 `jsxImportSource` 引用，消除全局命名空间污染及 `Element = any`（对照 VS Code 与 Google TS 规范）。
- **公共导出补齐 TSDoc**：为 `packages/cavetto-test-sdk/src/index.ts`、`apps/settings-redux/store.d.ts` 及 `packages/` 对外接口补齐摘要、`@param`、`@returns`、`@throws` 等 TSDoc 标签（对照 `tsdoc.zip` 与 Google TS Guide）。
- **单行 `export *` 垫片、Solid `props` 细节与基准入口**：逐步收拢 `packages/ui-kit` 的 10 个单行 `.js`/`.jsx` 再导出垫片、`renderers/solid.js`、`shared/workload.js`、`apps/solid/solid-renderer.js` 以及 `benchmarks/apps/solid/main.jsx`；清理剩余在组件体顶层读取 `props` 的遗留处（如 `packages/ui-kit/solid/motion.tsx` `MotionGroup` 的 `props.groupId || props.id`）；必要 JS（`apps/settings-redux/store.js`、`packages/cavetto-devtools-redux/index.js`、`shared/scene.js`）维持带 `.d.ts` 检查并按需评估。

### 4.4 目标架构与主线未完结任务（Issue #57–#61）
- **文档与归属历史项**：`crates/*/README.md` 32 个单元就近说明与顶层文档状态头已随 #70（PR #91）补齐；已退役 Hermes 文档保留历史对照口径，不作为现行架构依据。
- **Runtime 闭环（#57）**：SpiderMonkey 六端真机实测（iOS 真机 JITless/PBL、Android 真机、独立 Safari）、正式应用内 SM5 断点/栈帧调试与 6 端预编译 `libmozjs` 发布校验链。
- **应用生态与 Skin 组合（#58）**：独立可安装/可替换第二套 Skin 验收、`Surface` 之外的通用 `Component` 与 `Feature/API` 开放注册、跨根撤权、跨进程任务恢复与三方隔离（`CTR-APP-ECOSYSTEM-ARCH` 从 `draft` 转正）。
- **Capability 深化**：在现有 `Register`/`Bind`/`Invoke`/`Authorization`/`Lifecycle` 骨架上，补齐通用的 `Subscribe`/`Session` 语义，以及文件/通信/媒体领域契约与第三方服务接入。
- **Storage 同步**：`storage.sync`（宿主机目录按摘要增量同步、保留冲突副本、不静默传播删除）当前显式延后并在全平台返回 `UNSUPPORTED_CAPABILITY`，待后续专项开启。
- **Node 兼容 / 并发响应性 / GPUI 能力开放**：分别由 `#59`（Node v24.24.0 API 台账与 Linux 优先扩展）、`#60`（R6-C5 多应用公平调度与 IR01–IR20 验收）、`#61`（固定 GPUI `v1.30.2` P0–P1 能力经 Scene/Host 契约暴露）跟进；多图形后端（`#62` / R6.4–R8）与 MCU 方向当前明确不启动。
