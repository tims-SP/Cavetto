# Cavetto Rust Style

- **规范采纳与冲突裁决：** [standards-policy.md](standards-policy.md)；具体语言规则及已明确不采用的条款仍以本文件为准。

- **Status:** 现行工程规范；适用于新增和修改的 Rust 代码，存量代码按清理计划逐步收敛，不做无差别全仓重写。
- **范围：** 根 workspace 的 Rust crate/app，以及独立 workspace `crates/cavetto-spidermonkey`。
- **参考归档（仅作候选规则来源）：** [references/rust/README.md](references/rust/README.md) 收录的 Microsoft Pragmatic Rust Guidelines、Google Rust Style Guide、Rust API Guidelines，并结合 Zed 的现有工程实践。
- **与架构规则的关系：** 本文件约束代码风格；依赖方向和分层由 [architecture-policy.json](architecture-policy.json) 与 [ARCHITECTURE_MAP.zh-CN.md](ARCHITECTURE_MAP.zh-CN.md) 约束；方向与工程原则以 [AGENTS.md](../AGENTS.md) 为准。

上游规范只作为候选规则来源，逐条按 Cavetto 的实际需要取舍，不整体照搬，也不把上游或 Chromium 的特定限制升级为本项目约束。规则优先由现有 Rust 工具链执行；尚不能机械检查的条目由代码评审执行。

### 不采用的参考条款

- 不采用 Google Rust Style Guide 的 Chromium `[chrome]` 条款：**“Don’t use `async` / `.await`”**、**“Don’t start new threads through the Rust standard library”**、Chromium 的 flat file layout / small-crate 构建约定，以及 Fuchsia 的 `fuchsia_sync::Mutex` 规则。Cavetto 明确允许 `async`/`await`、`tokio`、GPUI executor 和 `std::thread`，并沿用 Cargo 常规目录结构。
- 不采用 Microsoft Pragmatic Rust Guidelines 中与 Cavetto 架构取舍冲突的绝对化条目：如“宁多勿少拆 crate”（按架构策略按职责拆分，不预建推测性 crate）、“所有项目都使用 mimalloc”、“新 crate 一律立即使用最新 edition”（当前 workspace 统一 2021，升级单独评估），以及与本项目无关的特定生态规则。
- 不把 Google Rust Style Guide 的 `[chrome]` 导入机制、Fuchsia 专属规则、Chrome/Fuchsia 测试框架约定搬入本项目。

### 明确不采用的条款

以下条款直接从参考材料中剔除，不作为 Cavetto 规则：

- **Google Rust Style Guide 的 Chromium `[chrome]` 条款：** 禁止 `async`/`.await`、禁止通过标准库起线程、Chromium flat file layout / small-crate 约定、Chrome/Fuchsia 测试框架与专用导入机制。Cavetto 明确允许 `async`/`await`、`tokio`、GPUI executor 和 `std::thread`。
- **Fuchsia 专属内容：** `fuchsia_sync::Mutex` 等平台特定类型与约定。
- **Microsoft Pragmatic Rust Guidelines 的绝对化条目：** “宁多勿少拆 crate”、所有项目默认 mimalloc、新 crate 一律立即升级最新 edition，以及特定生态/平台工具链约定。Cavetto 按架构职责拆 crate，当前 workspace 统一 edition 2021，升级单独评估。
- **Rust API Guidelines 中不适用于内部代码的条目：** 不要求应用内部/私有模块凑齐全部 checklist 或常用 trait；只为真实公共契约实现必要 trait，不为“规范完整”增加抽象。
- **与 Cavetto 无关的特定生态规则：** 不把上游的宏、benchmark、测试框架、平台工具链或目录布局约定升级为本项目要求。

除上述剔除项外，只把与 Cavetto 当前代码直接相关的通用规则写入本文件；参考归档本身不是规范性来源。

## 1. 总体取舍

- **不禁止 async/await。** 异步是 Cavetto 处理 I/O、并发任务、定时器和事件循环的正常手段；需要异步时直接使用 `async`/`await`，不得以“风格”为由禁用或绕回阻塞实现。
- 优先复用现有工具：`rustc`、`rustfmt`、`clippy`、`cargo test`。不引入新的格式化器或自定义 lint 平台。
- Dylint 仅在明确长期规则无法由编译器、Cargo 或 Clippy 表达、且反复遗漏的成本高于引入成本时，经单独评审再引入；当前不引入。
- 不盲目启用全部 `pedantic` / `restriction` lint；先审计当前 workspace 基线，再按实际价值选规则。
- 新增抽象、Trait、泛型、crate 或依赖必须有实际需求；不得以“将来可能用到”为由预建。替换旧实现后，在外部契约允许的范围内删除旧路径，不维护推测性兼容层。

## 2. 所有权、类型与可见性

- 明确表达所有权和生命周期：需要跨越所有权边界时再转移所有权，能用借用就不盲目 `clone()`；共享状态优先明确所有权与生命周期，不把 `Arc<Mutex<_>>` 当默认答案。
- 用类型表达合法状态：优先枚举、新类型和已校验的结构，避免用多个布尔值、字符串或“可能为空的字段”拼装隐式状态机。
- 最小可见性：默认私有，先考虑 `pub(crate)`，只有稳定公共契约才用 `pub`；不要把内部实现类型或第三方依赖类型泄漏到公共 API。
- Trait 和泛型只在确有抽象需求（多个实现、契约边界或消除重复）时使用；只有一个实现且没有扩展契约时优先具体类型。
- 避免无必要的复制和分配；只有对性能或边界有实际影响时才做局部优化，并用基准/测量证明收益，不追求理论上的零拷贝。
- 资源遵守 RAII 和明确的生命周期：句柄、连接、订阅、临时文件、子进程等由 `Drop` 或显式所有权结构清理，错误路径也不得泄漏或悬挂。
- **避免可变全局状态。** 优先通过显式参数、上下文或所有权传递依赖；确需进程级共享时使用集中封装的 `OnceLock`/`LazyLock` 不可变初始化、项目既有运行时上下文或明确同步原语，并在模块文档写清初始化、线程安全与关闭责任。
- 公共 API 不无故包一层仅作透传的 newtype/wrapper；需要类型安全或不变式时再引入。魔法数/魔法字符串抽成语义化常量或枚举并说明来源。

## 3. async/await、并发与取消

- 使用项目现有执行器：
  - 通用异步 I/O、服务和任务使用 `tokio`；
  - UI 相关任务使用 GPUI 的 foreground/background executor，并遵守其线程归属。
- 对外异步 API 优先写成 `async fn`，避免无缘由地手写返回 `Future` 的签名（需要组合器控制、对象安全或明确抽象时除外）。跨 `.await` 持有的公开 Future 和相关类型尽量满足 `Send`，以保证 `tokio` 等执行器兼容；确实只能在单线程/平台线程使用的类型要限制在其边界内。
- 不自行实现 executor/runtime，不平行引入第二套 async runtime（如 `async-std`、`smol`）而不做架构评审。需要创建 runtime 时，由拥有启动与关闭生命周期的宿主/服务入口负责，不在高频调用路径里临时创建。
- **任务所有权：** 每个 `spawn` 出来的任务都要有明确所有者，并保留可等待、可取消的句柄或取消信号；禁止没有关闭路径的孤儿后台任务。
- **取消：** 长生命周期任务、订阅、等待循环和 RPC 调用必须接受取消（如 `JoinHandle`、取消通道/token、协议取消信号），取消要与正常完成和失败区分处理。
- **超时与预算：** 网络、外部进程、I/O 等待等必须有 deadline/timeout；批量、扇出或循环任务要有执行预算和背压，避免无限增长。
- **线程归属：** 阻塞 I/O、CPU 密集或同步 FFI 调用放到 `spawn_blocking` 或专用工作线程；不要在 async executor 或 UI 线程上直接阻塞。
- **让出执行点：** 长时间运行的异步循环、批处理或大量同步计算之间要有合理让出点或切到阻塞线程池，避免独占 executor 线程；让出点不能破坏事务/锁/状态一致性，必要时在让出前记录或恢复上下文。
- **错误传播：** 任务错误通过 `Result` 和 `JoinHandle` 显式传播或记录；不得静默丢弃 `JoinError`、取消错误或后台任务失败。
- **可观测性：** 关键异步操作复用现有日志/证据/追踪机制记录超时、取消和失败，不在库代码里留临时 `println!` 调试输出。

## 4. 错误处理与 panic

- 可能失败的操作按错误语义选择返回类型：
  - 失败原因对调用方无区分价值、只需表示“不存在/不匹配”时可用 `Option<T>`；
  - 需要携带错误上下文、可恢复或跨层传播的失败返回 `Result<T, E>`，优先用 `?` 并保留错误上下文；
  - 程序 bug、违反不变量或明确不可恢复的内部错误使用 `panic!`，不用来替代正常的可恢复错误处理。
- **错误处理采用 Zed 工程实践（`anyhow` + `thiserror` + `ResultExt`）：**
  - 应用、工具、适配器与模块内部的错误传播优先使用 `anyhow::Result<T>`；需要补充失败操作或资源上下文时使用 `.context("...")` / `.with_context(|| ...)` 保留错误链，禁止用 `map_err(|e| format!("...{e}"))` 手工压平底层错误。
  - 公共/跨 crate 边界需要调用方分类处理时，使用 `thiserror::Error` 定义错误枚举或结构，按需使用 `#[source]` / `#[from]` 保留来源链并实现 `std::error::Error`；只有失败原因对调用方无区分价值时才使用字符串错误，且不得把敏感上下文拼入用户可见消息。
  - 禁止在非测试代码中静默丢弃可失败结果（例如对 `io`/`serde`/通道/锁等操作使用 `let _ =`）；应优先用 `?` 传播，或用 `match` / `if let Err(err)` 显式处理。确实需要忽略但保留可见性的错误，使用项目 `ResultExt` 的 `log_err` / `warn_on_err` 等价机制（参考 Zed `gpui_util::ResultExt` 语义），不在库代码里改用 `eprintln!`。
  - 非测试代码避免裸 `.unwrap()`；确属不可失败的不变量时用 `.expect("不变量说明")` 写清原因，或优先用模式匹配/`let else` 让编译器证明安全性。测试和示例可以使用 `.unwrap()`/`assert!`。
- `panic!`、`unreachable!` 只用于真正的不变量违反，并说明原因；合并后的非测试代码不得保留 `dbg!`、`todo!`、`unimplemented!`。
- 错误在跨层传播时保持可分类性：调用方需要区分错误种类时，不要把结构化错误过早压平成字符串。公共/跨 crate 错误类型按需要实现 `std::error::Error`，通过 `source()` 保留错误链，不把敏感上下文直接拼进用户可见消息。
- 库代码通过返回值或项目既有日志/错误机制报告问题；`println!`/`eprintln!` 仅用于 CLI 入口或有明确用户输出的工具代码。
- 存量 `Result<T, String>` 与错误路径按 crate 逐步迁移；新增与修改代码优先执行本节规则，迁移时同步更新调用方与测试，不保留两套并行的错误表示。

## 5. `unsafe` 与 FFI 边界

- 每个 `unsafe` 块紧邻 `// SAFETY:` 注释，说明为什么满足安全前提；公开 `unsafe fn` 必须有 `/// # Safety` 文档列出调用者义务。
- 最小化 `unsafe` 面积：把 `unsafe` 封装在尽量小的安全接口后面，不把未验证的裸指针、外部句柄或布局假设扩散到调用方。
- 新增 `unsafe` 原则上限定在明确拥有 FFI、平台或引擎边界的 crate（如 `cavetto-spidermonkey`、平台/GPU 适配）；L1–L3 核心新增 `unsafe` 必须经过架构/代码评审并说明不可避免的原因。
- FFI 边界明确记录 ABI、类型布局、所有权转移、生命周期、线程约束、空值/有效性校验和错误返回方式；跨边界前先验证，不信任外部输入。
- 存量约 113 处 `unsafe` 不要求一次性补齐注释；修改到相关文件时补上 `SAFETY`/`# Safety` 说明，并优先收敛不必要 `unsafe`。

## 6. 模块、API 与文档

- 模块和 crate 按职责拆分，避免单文件堆积多个互不相关的职责；修改大文件时，能自然拆分的部分优先拆出独立模块，不为拆分而拆分。
- 公共 API 的输入、输出、错误和副作用应清晰；新增 `pub` 项提供 `///` 文档，模块顶部用 `//!` 说明职责和边界。可能失败或 panic 的公共函数在文档中写 `# Errors` / `# Panics`，`unsafe fn` 写 `# Safety`；需要长期演进的公共枚举/结构按需标 `#[non_exhaustive]`。文档示例能作为 doctest 的优先运行验证。
- 公共入口显式列出 re-export，不用 `pub use ...::*` 把内部实现细节扩散到 crate 外。公共只读字符串/路径/切片参数在不增加泛型复杂度的前提下接受 `&str`/`&[T]`/`impl AsRef<...>`，避免强迫调用方分配。
- 公共类型实现 `Debug`；包含密钥、令牌、用户隐私等敏感数据的类型要使用脱敏的自定义 `Debug` 并验证不会泄漏原文。可读的公共错误/文本包装类型按需实现 `Display`。
- 注释解释“为什么”和关键不变量，不复述代码表面行为；删除过时注释而不是保留矛盾说明。
- 新增行为必须有对应测试或可复现验证；测试入口遵循所属 crate 的现有结构，不把未验证的路径标为完成。

## 7. 工具链与检查

- 当前 workspace 使用 edition 2021；升级 edition 单独评估和提交，不混用不同 edition。
- 统一使用 **rustfmt 默认配置**（4 空格、100 列）作为格式基准；`cargo fmt --all -- --check` 在完成一次纯格式化基线提交后作为后续门禁。
- 统一使用 `cargo clippy` 作为建议和门禁来源：
  - 先审计当前基线，再在 workspace 统一 lints（2026-12-16 基线：约 9.3 万行 Rust、1849 处 `.unwrap()` 含测试代码、107 行 `unsafe` 相关文本、无 `dbg!`/`todo!`/`unimplemented!` 命中；审计仅做文本统计，未代替真实编译）；
  - 已在根 `Cargo.toml` 与独立 workspace `crates/cavetto-spidermonkey` 的 `[workspace.lints]` 中启用并经各 crate `[lints] workspace = true` 继承：`rust.unsafe_op_in_unsafe_fn = "warn"`、`rust.unused_must_use = "warn"`、`clippy.dbg_macro/todo/unimplemented = "warn"`；其余规则待真实 `cargo clippy` 基线后再评估，不启用全部 pedantic/restriction；
  - 优先评估 `unsafe_op_in_unsafe_fn`、`unused_must_use` 等编译器/Clippy 已有规则；
  - 不把 `unwrap_used`、`expect_used`、`undocumented_unsafe_blocks` 这类 restriction lint 直接设为全仓阻断（存量太大），先按本文件的评审规则约束新增和修改代码；
  - 不启用全部 `pedantic` / `restriction`，不把历史告警一次性清零作为前置条件。
- 新增或修改代码不得引入新的编译警告；覆盖项目级 lint 时优先使用 `#[expect(lint, reason = "...")]`，不要用无理由的 `#[allow]`（生成代码/宏等无法使用 `#[expect]` 的场景除外），禁止无理由的长期 `#[allow(dead_code)]`。
- 提交前按改动边界运行相关 `cargo test` / `cargo check`；跨平台或引擎边界改动按仓库现有验证流程补充对应目标检查。

### 7.1 真实工具链验证基线（2026-12-16，Linux x86_64）

在 Ubuntu 22.04 / x86_64 上安装 Rust 1.100.1（rustup minimal，含 `rustfmt`、`clippy`）、Linux/GPUI 系统依赖，并用 `python3 tools/prepare_gpui_source.py --fetch --profile android` 拉取固定 Zed commit `610ea4b8de1c6e887f03563f067278002f41256e` 及补丁后，执行了真实 Cargo 检查（均在 `arch/direction-derived-governance` 当前提交上）：

- `cargo metadata --no-deps --format-version 1`：根 workspace 与 `crates/cavetto-spidermonkey/Cargo.toml` 独立 workspace 均 exit 0；完整 `cargo metadata --format-version 1` 成功解析（workspace members 23、本地包 45、解析图含依赖 879 个包）。该结果证明当前 Cargo 清单/feature 可解析；`tools/architecture_check.py` 的 G01 仍以清单解析+目标/feature 闭包近似为跨平台静态门禁，不以单次元数据解析替代六端编译证明。
- `cargo check --workspace --all-targets`：exit 0（约 26 分钟）。仅有 warnings，无 error：`cavetto-spidermonkey` 因新启用 `unsafe_op_in_unsafe_fn` 报 25 条既有代码告警；3 个 manifest 报未使用依赖（`cavetto-bench-android` 的 `cavetto-bench-core`、`cavetto-dev-host-android` 的 `serde_json`、`cavetto-gpui-android-backend` 的 `gpui`），登记为后续收敛项，不在本 PR 批量改依赖。
- `cargo clippy --workspace --all-targets`：exit 0（约 5 分钟），无 `error[`；默认 Clippy 告警约 214 行（以 `needless_borrow` 123 条为主，另有 `arc_with_non_send_sync`、`too_many_arguments` 等存量项）。按"存量逐步收敛、不做无差别全仓重写"保留，不将全仓告警清零作为本 PR 前置条件；新增/修改代码仍按上条不得引入新警告执行。
- `cargo fmt --all -- --check`：exit 1，仓库存量存在 1239 个 hunk 未按 rustfmt 默认配置格式化（涉及 `cavetto-core`、`capability-gateway` 等既有文件）。本 PR 不执行全仓 `cargo fmt --all`（避免混入数万行无关重排）；后续如需启用格式门禁，应先合并一次独立纯格式化基线提交，并在 `.github/workflows` 中增加对应检查。
- `cargo test --workspace`（`CARGO_PROFILE_TEST_DEBUG=0`，补齐 `libxkbcommon-dev`/`libxkbcommon-x11-dev` 与 `mesa-vulkan-drivers` 后）：全 workspace 测试运行，60 个测试二进制中合计 225 passed、0 failed、4 ignored；GPU `compositor_gpu` 8/8 通过。唯一失败为 `cavetto-gpui-host-renderer --test visual_golden` 的 `golden_button_dialog_and_negative_defects`：本机软件 Vulkan 下 `button-card` 像素不匹配率 0.031934 > 允许值 0.002（校准用例通过，疑为 Mesa/字体环境差异），与本次治理改动无关；使用 `--skip golden_button_dialog_and_negative_defects` 重跑得到 EXIT 0。该项需在 CI 对应的参考渲染环境复验。
- wasm 目标：`cargo check -p cavetto-scene-mutation --target wasm32-unknown-unknown` 与 `cargo check -p cavetto-gpui-host-renderer --target wasm32-unknown-unknown` 均 exit 0（2m28s）。Android/iOS/macOS/Windows 目标编译与真机验收仍未在本 Linux 环境执行。