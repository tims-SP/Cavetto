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

<a id="feature-tasks"></a>

## 4. 关联待办与未完结任务台账（非 EX 越界）

[按 Issue 反查涉及的功能](FEATURE_MAP.zh-CN.md#tasks)可定位规范、实现与验证证据。此处保留任务进度和退出条件，功能地图只登记关联。

以下事项来自 PR #63 治理收敛后的遗留工程尾项以及目标架构对照核查，均**尚未闭环**，不得标为完成：

### 4.1 明确过渡：桌面端原生 GPUI 视图退役与 SolidJS 唯一上层 UI 收口
- **执行状态：阶段 0 已冻结，破坏性清理执行中**。不保留 `cavetto-desktop` 作为长期兼容路径，也不维持 Rust/GPUI 与 SolidJS 双轨运行。
- **`crates/cavetto-desktop-host`（`cavetto-desktop`）明确为阶段性过渡实现**：当前内部仍保留用 Rust/GPUI 直接编写的原生视图（包括尚未在 TSX 端覆盖的照片查看器、视频播放器、电子书阅读器，以及模块内直连的文件/WebDAV/媒体逻辑）。
- **冻结规则**：`docs/architecture-policy.json` 的 `retiring_ui` 登记了唯一过渡单元 `cavetto-desktop`。架构校验器禁止新增 Rust/GPUI 上层应用界面；该单元只允许迁移、缺陷修复和删除，删除后必须同步移除冻结记录。
- **既定方向与平权原则**：**后续所有上层 UI 只使用 SolidJS（TSX + SpiderMonkey + Scene/Host）编写**，不再新增 Rust/GPUI 直连上层应用视图。基础 App 与普通 App **权限完全一致**（仅在产品设计中承担更多默认角色与生态职责，不享有 Core 私有权限或免授权特权）。
- **破坏性边界**：不保留旧 `cavetto-desktop` 二进制/CLI、旧 Rust GPUI 应用视图、旧 Python 桌面流程测试及旧私有状态格式的运行时兼容；用户资料库文件原位保留。旧私有状态需要时只提供一次性离线导出/导入，不进入双读路径。
- **存储接口复用原则**：业务状态（Feed 订阅/阅读状态、Board、Provider DB）由对应 Provider 在 `Core` 管理的 App Sandbox `business/` 内持久化（Host 私有入口 `Core::data_dir` / `business_dir`，Provider 自管 schema、迁移与保留策略）；可再生缓存使用 App Sandbox `cache/` 与 `Core::app_cache_dir` / `CleanupScope`，不得作为业务状态唯一来源；小型 KV 使用现有 `storage.app` capability，凭据走凭据能力，用户文件走 File Manager / `Cavetto Home`，`cavetto-evidence-store` SQLite 仅用于 Development Runtime 证据。**不新增 Feed 专用或通用平行数据库/缓存/平台持久化抽象**；平台差异只存在于既有 Core/AppGateway/Capability Provider 存储实现内部。
- **执行顺序**：
  1. [x] 冻结过渡实现并在架构校验器中禁止新增 Rust/GPUI 应用 UI。
  2. [x] 将原生视图中的文件/WebDAV、图片、电子书、视频、Feed/Home 能力收敛到 Capability Gateway / Foundation Host，并补无 UI 测试。已完成：文件/WebDAV 为 L2 `crates/cavetto-host-files`；电子书、图片、视频、Feed、Home 分别为 `crates/cavetto-host-{books,images,video,feeds,home}`；四个信任应用的状态机与三空间持久化在 `crates/cavetto-foundation-host/src/providers.rs` 编排并复用既有 L2 crates（未复制进旧 `apps/foundation/src`，避免 L6→app 违规与重复实现）；§4.5 的原生/Web 三空间存储问题已修正。
  3. [x] 在 `apps/foundation` 完成 Shell、Home、Feed、Board、Files、Image Library、Video Player、E-book Reader 的 SolidJS（TSX）实现与行为核对；新增 `home.tsx`、`images.tsx`、`books.tsx`、`video.tsx`，Shell 导航接入 8 个应用槽位。
  4. [x] 用 Foundation/Dev Host 无头流程测试替换 `apps/desktop/tests/` 旧流程，保留的有价值 X11/WebDAV/mpv 真实环境验证场景转为可选平台验证（按用户要求暂缓真机/真实输入执行）。
  5. [x] 破坏性删除 `crates/cavetto-desktop-host`、`apps/desktop/tests/`、旧文档、CI、打包和 catalog 引用，并同步清理 `retiring_ui` 记录（现为空数组）；`Cargo.lock` 已去除旧桌面包。
  6. [x] 已通过本地可离线门禁：`npm run test:protocol`、`npm run test:ts`、`cargo check --workspace --offline`、`python3 tools/architecture_check.py`、`python3 tools/docs_catalog.py --check`、Python 工具链测试 158 项与 Foundation 无头集成测试；Linux GPUI 真实输入验证按用户要求暂缓并作为未验证项保留。
- **最终退出条件**：仓库中不再存在 Rust/GPUI 直写的上层应用视图；六个内置应用与 Home 均由 TSX/SolidJS 编写；平台能力全部经由 Host/Capability Gateway；旧过渡 crate、测试、文档、打包和 CI 路径全部消失。

### 4.2 Rust 工具链与规范尾项（见 `RUST_STYLE.md` §5、§7.1 及 `docs/references/rust/`）
- **`spidermonkey.rs` 缩小 `unsafe` 作用域并补齐 `// SAFETY:` 注释（已完成）**：已处理 PR #63 指定的 9 处回调（`check_interrupt`、`track_rejection`、`console_log`、`emit`、`capability`、`callback`、`debug_exchange_pause`、`debug_reply`、`debug_eval_with_permit`），并顺带清理同文件 `structured_clone` 与 node 兼容回调中的同等告警；`unsafe` 块仅包围真实 FFI/裸指针操作并逐块写明 `// SAFETY:` 前提。`cargo check --manifest-path crates/cavetto-spidermonkey/Cargo.toml --offline --all-features` 通过且 `spidermonkey.rs` 无告警；其他模块（如 `async_context.rs`）的存量告警不在本 PR 范围。
- **3 个 Android 清单未使用依赖（已审计并修正）**：`cavetto-bench-core`、`serde_json`、`gpui` 及同 crate 其余依赖均在 `#[cfg(target_os = "android")]` 代码路径使用，Linux 下为假阳性；已将 `cavetto-bench-android`、`cavetto-dev-host-android`、`cavetto-gpui-android-backend` 的 Android-only 依赖归入 `[target.'cfg(target_os = "android")'.dependencies]`，并移除 `bench-android` 的全局 `allow(unused_crate_dependencies)`，对应三个 crate 的非 Android check 不再产生未用依赖告警。
- **格式化与 Clippy CI 门禁（未完成，明确保留）**：全仓约 1239 处 rustfmt 存量 hunk 与约 214 行既有 clippy 告警需要单独基线提交；本 PR 不制造巨量格式化噪声，`cargo fmt --all -- --check` 与 `cargo clippy --workspace --all-targets` 仍未接入 `.github/workflows` 作为 check-in gate。新增/修改的 `providers.rs` 已单独 rustfmt，其余改动按最小 diff 保持。
- **视觉黄金基准复验（未在本地执行）**：`cavetto-gpui-host-renderer --test visual_golden` 的 `golden_button_dialog_and_negative_defects` 在软件 Vulkan 下的像素差异需在参考 CI 渲染环境独立复验；本轮无图形硬件/参考渲染环境，保留为未验证项。

### 4.3 TypeScript / SolidJS 工程与规范尾项（见 `TYPESCRIPT_STYLE.md` 及 `docs/references/{typescript,solid}/`）
- **清理 PR #63 及衍生代码中残留的 `any`**：已完成（审计批次 P04/P05）：`packages/cavetto-test-sdk/src/index.ts` 的 `RuntimeResponse<T = unknown>`、`diagnostics?: unknown[]`、`catch (err: unknown)`，以及 `tests/ts/` 各测试的 `any` / `as any` 已改为具体结构类型或 `unknown` + 边界收窄；跟踪源码不再含显式 `any`。
- **JSX 类型所有权收口与消除全局污染**：已完成（审计批次 P06）：删除 5 个应用的 `apps/*/jsx.d.ts`，由 `renderers/jsx-runtime.d.ts` / `renderers/jsx-dev-runtime.d.ts` 提供渲染器自有 `JSX` 命名空间（`Element` 取 `solid-js` 渲染器中立类型），`tsconfig.json` 通过 `jsxImportSource: "@cavetto/renderer-solid"` 统一引用，不再声明全局 `JSX` 或 `Element = any`。
- **公共导出补齐 TSDoc（已完成）**：已为 `packages/cavetto-test-sdk/src/index.ts` 的类型、函数、客户端与全部公共方法补齐摘要及 `@param`/`@returns`/`@throws`；为 `apps/settings-redux/store.d.ts`、`packages/cavetto-devtools-redux/index.d.ts` 及 `packages/ui-kit` 公共导出补齐摘要/契约标签（对照 `tsdoc.zip` 与 Google TS Guide）。
- **单行 `export *` 垫片、Solid `props` 细节与基准入口（已完成可离线项）**：`export *` 垫片已显式化（审计批次 P05：`packages/ui-kit` 10 个单行入口、`renderers/solid.js`、`shared/workload.js`、`apps/solid/solid-renderer.js` 均改为具名再导出）；`packages/ui-kit/solid/motion.tsx` 的 `MotionGroup` 已改为响应式 `groupId()` 访问，不再在组件体顶层读取 `props.groupId || props.id`；必要 JS（`apps/settings-redux/store.js`、`packages/cavetto-devtools-redux/index.js`、`shared/scene.js`）维持带 `.d.ts` 检查。

### 4.4 目标架构与主线未完结任务（Issue #57–#61）

关联功能与验证入口见[运行时 #57](FEATURE_MAP.zh-CN.md#issue-57)、[应用生态 #58](FEATURE_MAP.zh-CN.md#issue-58)、[Node 兼容 #59](FEATURE_MAP.zh-CN.md#issue-59)、[并发响应性 #60](FEATURE_MAP.zh-CN.md#issue-60)和[渲染能力 #61](FEATURE_MAP.zh-CN.md#issue-61)。

- **文档与归属历史项**：`crates/*/README.md` 32 个单元就近说明与顶层文档状态头已随 #70（PR #91）补齐；已退役 Hermes 文档保留历史对照口径，不作为现行架构依据。
- **Runtime 闭环（#57）**：SpiderMonkey 六端真机实测（iOS 真机 JITless/PBL、Android 真机、独立 Safari）、正式应用内 SM5 断点/栈帧调试与 6 端预编译 `libmozjs` 发布校验链。
- **应用生态与 Skin 组合（#58）**：独立可安装/可替换第二套 Skin 验收、`Surface` 之外的通用 `Component` 与 `Feature/API` 开放注册、跨根撤权、跨进程任务恢复与三方隔离（`CTR-APP-ECOSYSTEM-ARCH` 从 `draft` 转正）。
- **Capability 深化**：在现有 `Register`/`Bind`/`Invoke`/`Authorization`/`Lifecycle` 骨架上，补齐通用的 `Subscribe`/`Session` 语义，以及文件/通信/媒体领域契约与第三方服务接入。
- **Storage 同步**：`storage.sync`（宿主机目录按摘要增量同步、保留冲突副本、不静默传播删除）当前显式延后并在全平台返回 `UNSUPPORTED_CAPABILITY`，待后续专项开启。
- **Node 兼容 / 并发响应性 / GPUI 能力开放**：分别由 `#59`（Node v24.24.0 API 台账与 Linux 优先扩展）、`#60`（R6-C5 多应用公平调度与 IR01–IR20 验收）、`#61`（固定 GPUI `v1.30.2` P0–P1 能力经 Scene/Host 契约暴露）跟进；多图形后端（`#62` / R6.4–R8）与 MCU 方向当前明确不启动。

### 4.5 三空间存储接口复用审计（2026-12）

以下为清理过程中对“是否另造数据库/缓存/持久化层”进行全仓核对后发现、需要随清理一并修正的同类问题：

- **原则**：三空间模型（`System` / `App Sandbox` / `Cavetto Home`）与 `storage.app` capability 是唯一应用存储边界。Provider 业务数据放 App Sandbox `business/`，可再生缓存放 `cache/`，用户文件放 `Cavetto Home`，开发/测试证据放 `cavetto-evidence-store` SQLite；不得在 TSX 应用、桌面视图或 Web 适配器中新建私有数据库/缓存接口或把应用私有状态写入用户 Home。
- **原生 Foundation Host（已修正）**：`crates/cavetto-foundation-host/src/lib.rs` 已不再把 `board.json`、`last-save.json` 写入 `root`（`Cavetto Home`），改为通过当前 Board / File Manager Provider 的 `Core::data_dir` 私有 `business/` 目录读写；`storage_usage` 的手工过滤已移除；`root/Documents`、`root/Archive` 只保留用户显式保存的文章导出。`permissions.rs`、`examples/library.rs` 与 `tools/e2e/run-foundation-cli.py` 已同步，且 `cargo test -p cavetto-foundation-host --offline` 通过。
- **Web Foundation 适配器（已修正）**：`platforms/web/cavetto-foundation.js` 已落地真实 OPFS 布局 `system/presentation/shell.json`、`sandboxes/<app>/{storage,business,cache}`、`home/{Documents,Archive}`；Board / Files 私有状态分别落入 `staging-board` 与 `file-manager` 的 `business/`，空间报告、缓存清理与卸载保留/删除按真实目录统计；IndexedDB fallback 使用相同语义的命名空间键路径。旧 OPFS Home 文件首次打开时迁移到 `home/`，旧私有状态不做运行时兼容；浏览器 e2e 注入路径同步更新。
- **文档措辞**：`docs/PLATFORM_CAPABILITY_INVENTORY.md` 的“Application database and business storage”条目不得被理解为新增通用数据库 Provider；由 Provider 在 Core 管理的 App Sandbox `business/` 内实现自有数据库，`storage.app` 仅提供有界 KV，Development Evidence Store 仅保存运行时证据。`docs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md` 与 `docs/ARCHITECTURE_MAP.zh-CN.md` 同步明确上述归属。
- **Node 兼容边界**：`node:sqlite` 仍为未实现/待评估（`NODE_API_LEDGER.md` R10.7）；若未来开启，也必须落在 App Sandbox `business/` / `cache/` 与既有配额/权限边界内，不开放任意宿主机路径，也不演变为通用数据库 Provider。
- **旧桌面过渡实现（已删除）**：`cavetto-desktop-host` 及 `apps/desktop/tests/` 已在 P5 破坏性删除；其原先通过 `core.data_dir(subject)` 取得 Provider 私有目录的边界已由 Foundation Host `providers.rs` 与 L2 Host crates 接管，三空间口径保持一致。
- **修订验收**：原生与 Web 宿主的三空间目录、清理/卸载行为、Provider 迁移及用户文件保留测试一致；Feed 业务状态不在缓存中；`cavetto-evidence-store` 不被应用业务代码引用；文档与 catalog 不再暗示平行存储层。

#### 4.5.1 分阶段修订方案与未完成任务顺序

> 约束：先打通逻辑、代码架构与自动化验证；用户已明确真机测试暂缓，因此本表除真机项外均作为当前可执行范围。开始任何一个 Rust Host 新功能/特性前，按 `AGENTS.md` 的“Rust Host 功能复用”先检索并复用现有实现。

| 批次 | 范围 | 具体修订/剩余任务 | 退出条件与验证 |
|---|---|---|---|
| **P0 基线** | PR #136 与清理分支 | 等当前 CI 收敛并修复失败项（曾出现 `web` job 失败）；保持 `refactor/drop-desktop-host` 单一清理分支；所有新修订补回归测试 | PR 检查可解释/通过；`architecture_check.py`、`docs_catalog.py --check`、Python 工具链测试通过 |
| **P1 原生宿主存储修订（已完成）** | `crates/cavetto-foundation-host` | `Workspace` 不再把 `board.json`/`last-save.json` 写入 `root`（`Cavetto Home`）：通过当前 Board/File Manager Provider 的 `Core::data_dir` 读取各自 `business/` 状态；移除 `storage_usage` 对 Home 的过滤 hack；保留 `Documents/`、`Archive/` 为用户导出；同步 `permissions.rs`、`examples/library.rs`、`tools/e2e/run-foundation-cli.py` 的断言/注入路径；补 Home 纯净与 Provider 私有状态重启/卸载测试 | `cargo test -p cavetto-foundation-host --offline`、桌面编译检查；Home 中不再出现私有状态文件；Provider 业务数据随 `DeleteAppData` 清理、随 `RetainAppData` 保留 |
| **P2 Web 宿主存储修订（已完成）** | `platforms/web/cavetto-foundation.js`、`tools/e2e` Web 分支 | 落地真实 OPFS 三空间目录（`system/`、`sandboxes/<app>/{storage,business,cache}`、`home/{Documents,Archive}`）；Provider 状态从发现层根目录迁入对应 sandbox `business/`，缓存迁入 `cache/`；`storage_usage`、`cleanup`、`uninstall` 返回真实路径与保留/删除语义；更新浏览器 e2e 对 `last-save.json` 的注入位置 | Foundation Web 协议/适配器测试与 headless 浏览器流程通过；空间报告不存在合成路径；`cavetto_home_preserved` 与缓存清理仍成立 |
| **P3 Host 能力抽取与复用（已完成）** | `crates/cavetto-desktop-host` 非 UI 逻辑 → L2/Host | 在 `cavetto-host-files` 已完成 local/DAV 抽取基础上，逐项审计并迁出：电子书解析（已完成：`cavetto-host-books`，含 `Book`/`Excerpt`/3 项解析测试）、图片元数据/缩略图与资产解码（已完成：`cavetto-host-images`，桌面仅保留 Library 文件边界适配）、视频会话/远程媒体/字幕请求（已完成：`cavetto-host-video`，含远程 HTTPS 校验、字幕/下载/投屏会话与 mpv 状态控制）、Feed 拉取缓存/导入（已完成：`cavetto-host-feeds`，统一 RSS/Atom/JSON/OPML 解析与业务状态/缓存拆分）、Home 布局与 Provider 状态（已完成：`cavetto-host-home`，版本/未知字段拒绝、20 项上限、排序/复制/缩放/隐藏/移除与损坏回退）；优先扩展现有 `cavetto-core`/`cavetto-capability-gateway`/`cavetto-host-files`，确需新 crate 时按 `AGENTS.md` 说明不复用原因；不新建平行数据库/缓存接口 | 每个 L2/Host crate 有纯逻辑单测且不依赖 `gpui*`/`mozjs`；业务状态落 `Core::data_dir`、缓存落 `Core::app_cache_dir`、小 KV 走 `storage.app`；架构校验器通过 |
| **P4 TSX 六应用与 Home 收口** | `apps/foundation` + 宿主 Feature 接线 | 保留并复核现有 Shell/Feed/Board/Files TSX；补齐 Home、Image Library、Video Player、E-book Reader 的 SolidJS（TSX）实现与宿主 Feature 调用；覆盖导入、浏览/阅读/播放、保存/导出、冲突/取消、Skin 切换与重载状态恢复；旧桌面会话恢复规则变为一次性迁移/明确丢弃 | `npm run test:protocol`、`npm run test:ts`；Foundation/Dev Host 逻辑与交互测试覆盖六应用 + Home；应用层无 Rust/GPUI 视图、无平行存储层 |
| **P5 测试替换与破坏性删除** | 旧桌面与仓库引用 | 以 Foundation/Dev Host 流程替换 `apps/desktop/tests/` 中 files/home/libraries/video/workspace 场景（保留 X11/WebDAV/mpv 有价值输入验证）；删除 `crates/cavetto-desktop-host`、`apps/desktop/tests/`、`FEEDS/FILES/LIBRARIES/VIDEO.md` 等旧文档、旧 CI/打包入口；更新 `Cargo.toml`、`package.json`、`catalog.json`、`architecture-policy.json` 的 `retiring_ui`/`CMP-DESKTOP-WORKSPACE`、`ARCHITECTURE_MAP.zh-CN.md` 及生成块 | 仓库搜索无旧单元/旧路径引用；`retiring_ui` 记录已移除；`architecture_check.py` 与 catalog 校验通过 |
| **P6 最终验证与其余未完结项** | 全仓与不阻塞清理的主线尾项 | 运行 §4.1 第 6 项全量验证与 Linux GPUI 真实输入验证；并行处理 §4.2（spidermonkey unsafe 注释、Android 未用依赖、格式化/Clippy 门禁、软件 Vulkan 视觉黄金复验）、§4.3（公共导出 TSDoc、Solid `props` 细节等）及 §4.4 中可离线/无真机的项；#57 真机实测、`storage.sync`、#58/#59/#60/#61 的硬件/真机与未启动方向继续显式保留为未完成，不伪装闭环 | 所有可离线验证通过并记录未验证项；最终工作树不残留过渡 UI/双轨存储叙事 |

**推荐执行顺序**：P0 → P1 → P2（与 P3 可部分并行，但先完成 P1/P2 避免把错误落盘模型带进新 Provider）→ P3 → P4 → P5 → P6；每一批独立提交并在 PR 描述中更新进度，避免把破坏性删除与尚不稳定能力抽取混在同一大提交。

### 4.6 剩余任务详细实施方案（P3 尾项 → P6）

当前基线：P1–P6 的架构与离线验证工作已完成（2026-12-18 全量收口）；P3 已迁出 `cavetto-host-files`、`cavetto-host-books`、`cavetto-host-images`、`cavetto-host-video`、`cavetto-host-feeds`、`cavetto-host-home`；P4 四个信任应用状态机/TSX/Web 桥接完成；P5 已破坏性删除旧桌面宿主与测试；P6 本地可离线门禁通过，真机/硬件及 §4.2/§4.3 中标注的存量门禁/渲染复验保留为明确未完成项。

#### 4.6.1 P3 尾项：Feed 与 Home 抽取

| 项 | 抽取目标 | 复用与边界 | 验收 |
|---|---|---|---|
| Feed 解析/缓存/导入（已完成） | 新 L2 `cavetto-host-feeds` | 统一 `apps/foundation/src/feed.rs` 的 RSS 2.0 解析与桌面 `news.rs` 的 JSON Feed/Atom/RSS、OPML 导入、公共 HTTPS URL 校验、限额与纯文本化逻辑，禁止保留两份解析器；订阅/收藏/已读/文件夹/错误状态按业务状态放 Provider App Sandbox `business/`，刷新得到的频道内容/缓存放 `cache/`，凭据走已有凭据能力；不建新数据库/缓存接口 | 解析/OPML/SSRF/限额/缓存重建/重启恢复单测；`apps/foundation` 与桌面 `news.rs` 都复用同一 crate；架构校验与 catalog 通过 |
| Home 布局状态机（已完成） | 新 L2 `cavetto-host-home` | 抽离 `Layout`/`Placement`/`Size`/`Edit`、版本与未知字段拒绝、20 项上限、前一份布局回退、添加/复制/缩放/隐藏/移除/排序纯逻辑；状态通过 `Core::data_dir` 进入 Home Provider `business/`，GPUI 只保留渲染与事件适配 | 布局编解码、损坏回退、版本不兼容、顺序/上限单测；桌面仅薄封装；无 `gpui*` 依赖 |

#### 4.6.2 P4：Foundation 六应用 + Home 收口

1. **Feature/App 契约与状态机**（先 Rust）：四个信任应用的纯逻辑状态机复用既有 L2 `cavetto-host-{home,images,books,video}` crates，在 `crates/cavetto-foundation-host/src/providers.rs` 编排三空间持久化与 payload（不复制到旧 `apps/foundation/src/`，避免 L6→app 违规与重复实现）；在 `crates/cavetto-foundation-host/src/lib.rs` 扩展 8 应用槽位、`Action`/`dispatch`、Exchange 授权、mount 与重启/皮肤切换恢复。每类状态只使用既有三空间：Provider `business/` 存图片目录/书架/播放列表/布局，`cache/` 存缩略图与可再生缓存，`storage.app` 只存小型设置，用户导出仍到 `Cavetto Home`。
2. **借道现有能力 Provider**：图片使用 `cavetto-host-images`，电子书使用 `cavetto-host-books`，视频使用 `cavetto-host-video`，文件导出使用 `cavetto-host-files`；启动/选择/取消/冲突/错误均映射为可测试的 Action + Receipt/Status，不复制桌面私有状态。
3. **TSX 应用**：新增 `apps/foundation/home.tsx`、`images.tsx`、`books.tsx`、`video.tsx`，在 `shell.tsx`/`shell-deck.tsx` 增加导航目的地，接入现有 `start`/`request` 模式与 `Action` 控件；保留现有 Shell/Feed/Board/Files，不引入 Rust/GPUI 视图。交互覆盖：导入/选择、目录筛选与编辑/导出、阅读/书签/摘录、播放/暂停/seek/字幕/远程输入、布局添加/移动/隐藏/恢复。
4. **Web 桥接与协议**：`platforms/web/cavetto-foundation.js` 与 `platforms/web/cavetto-spidermonkey.js` 补齐新应用的 Action 路由与真实三空间存储映射；协议/TS 测试覆盖所有 action、拒绝非法参数、取消与恢复。
5. **P4 测试门**：`cargo test -p cavetto-foundation-host --offline`、`cargo test -p cavetto-foundation --offline`、`npm run test:protocol`、`npm run test:ts`，以及无头 Foundation 集成测试覆盖四应用 + Home 的打开/操作/重启恢复/卸载保留；全部通过后才允许进入 P5。

#### 4.6.3 P5：替代测试 + 破坏性删除

1. 将 `apps/desktop/tests/{files,home,libraries,video,workspace}.py` 的有效场景迁入 Foundation/Dev Host 流程测试：保留 X11 真实输入、WebDAV/本地文件边界、mpv 真实播放环境测试作为可选平台验证，其余改为无头协议/状态机测试。
2. 在同一次清理提交中删除：`crates/cavetto-desktop-host/`、`apps/desktop/tests/`、旧 `FEEDS.md`/`FILES.md`/`LIBRARIES.md`/`VIDEO.md`（如仍在仓库）、旧桌面文档/CI/打包入口。
3. 清理登记与生成物：从 `Cargo.toml` workspace members 移除桌面 crate；删除 `docs/architecture-policy.json` 中 `retiring_ui` 的 `cavetto-desktop` 条目并确保校验器不再要求冻结记录；移除 `docs/product/catalog.json` 中 `CMP-DESKTOP-WORKSPACE` 及旧文件路径；运行 `python3 tools/docs_catalog.py --generate` 更新 `ARCHITECTURE_MAP.zh-CN.md`、feature catalog；同步根 README、`apps/foundation/README.md`、打包脚本与 CI job。
4. 全局搜索残留：`rg -n "cavetto-desktop-host|cavetto-desktop|apps/desktop/tests|CMP-DESKTOP-WORKSPACE|retiring_ui"` 仅允许出现在明确的历史清理文档/测试夹具说明中，不能出现在活动构建/CI/架构策略。

#### 4.6.4 P6：全量验证与尾项收口

- 必跑：`python3 tools/architecture_check.py`、`python3 tools/docs_catalog.py --check`、`python3 -m unittest discover -s tools/tests -v`、相关 `cargo test --offline`、`cargo check --workspace --offline`（按环境可行）、`npm run test:protocol`、`npm run test:ts`、Foundation 无头 e2e；PR #136 检查全部为通过或明确 skipped（真机项）。
- 并行尾项：§4.2（`spidermonkey.rs` unsafe 作用域与 SAFETY 注释、Android 未使用依赖清单、格式化/Clippy 门禁、软件 Vulkan 视觉黄金复验）；§4.3（公共导出 TSDoc、Solid 顶层读取 `props` 等）；§4.4 中可离线项。
- 明确不伪装完成：真机/多端硬件实测继续按用户要求暂缓；`storage.sync`、多图形后端、MCU、#57 P1 真机、#58/#59/#60/#61 中依赖硬件或尚未启动的方向保留为未完成，并在 PR 说明中列出原因与后续入口。

#### 4.6.5 本地验证基线（2026-12-18）与下一步执行队列

在清理分支 `refactor/drop-desktop-host` 完成本地全量收口验证（2026-12-18）：

- `python3 tools/architecture_check.py`：通过（34 components / 39 architecture units）
- `python3 tools/docs_catalog.py --check`：通过（11 domains / 34 components / 43 contracts / 75 features / 39 architecture units）
- `python3 -m unittest discover -s tools/tests -v`：158 passed（含更新后的架构策略反例测试）
- `cargo test -p cavetto-foundation-host --offline --lib`：9 passed（含四应用状态机、三空间导出/冲突/保留删除集成测试）
- `cargo check --workspace --offline`：通过（`Cargo.lock` 已无 `cavetto-desktop` 残留；Android 三个 crate 未用依赖告警已通过目标条件依赖清理）
- `cargo check --manifest-path crates/cavetto-spidermonkey/Cargo.toml --offline --all-features`：通过，`spidermonkey.rs` 目标回调无告警
- `cargo run -p cavetto-foundation-host --offline --example library -- dist`：`FOUNDATION_HEADLESS_PASS`
- `npm run test:protocol`：`CAVETTO_MUTATION_PROTOCOL_OK`
- `npm run test:ts`：typecheck、Solid contract/parity、Redux property、SDK R1 contract 全部通过
- `node tools/build.mjs --all`（release 与 debug）与 `tools/build_mobile_bundles.py` / mobile spidermonkey 相关测试：通过（8 个 Foundation 应用 bundle 产物齐全）

尚未在本轮本地执行：Linux GPUI 真实输入 Xvfb/Chrome 端到端、mpv/HTTPS 环境型测试、软件 Vulkan `visual_golden` 基准、PR CI 远端全量矩阵、真机（按用户要求暂缓）；全仓 rustfmt/clippy 存量门禁未接入 CI。

**执行队列（T1–T7 均已完成离线收口）**：

1. **T1 Feed Host（已完成）**：新增并测试 `cavetto-host-feeds`；统一 Foundation RSS 解析与桌面 `news.rs` 纯逻辑；拆分 `BusinessState`（订阅/收藏/已读/文件夹）与 `CachedState`（频道缓存/刷新错误）；桌面接线 `Core::app_cache_dir("feeds")` 并删除旧解析实现。
2. **T2 Home Host（已完成）**：新增 `cavetto-host-home`（5 项单测）；迁出布局编解码/编辑/恢复校验与端口名规则；桌面 `home.rs` 仅保留 GPUI 挂载、文件读写与事件适配。
3. **T3 Foundation 信任应用状态机（已完成）**：`cavetto-foundation-host/src/providers.rs` 复用 L2 host crates 编排 Home/Images/Books/Video 状态、Action、payload、三空间持久化与导出；`lib.rs` 扩展 8 应用槽位、Exchange 授权、重启/皮肤切换恢复；Rust 无头测试通过。
4. **T4 TSX 与 Web 桥接（已完成）**：新增 `home.tsx`/`images.tsx`/`books.tsx`/`video.tsx`，扩展 Shell 导航、Web bridge 8 应用路由与协议字符串门禁；`npm run test:protocol`/`test:ts` 通过。
5. **T5 P4 验证门（已完成）**：`cavetto-foundation-host` 集成测试覆盖跨 provider 拒绝、导入/选择/编辑/导出冲突、缓存清理、重启恢复与卸载保留/删除；无头示例对真实 release bundle 通过。
6. **T6 P5 破坏性删除（已完成）**：删除 `cavetto-desktop-host`、`apps/desktop/tests/`、旧文档/CI/打包引用，清理 `CMP-DESKTOP-WORKSPACE`、`retiring_ui` 与生成物，`Cargo.lock` 无残留。
7. **T7 P6 收口（已完成可离线项）**：本地全量验证通过；§4.2 的 SpiderMonkey unsafe/SAFETY 与 Android 依赖审计、§4.3 的 TSDoc 与 `MotionGroup` 响应式访问已处理；真机/硬件与 rustfmt/clippy 存量门禁按上文列为明确未完成项。
