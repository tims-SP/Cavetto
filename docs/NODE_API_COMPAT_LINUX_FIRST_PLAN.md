# Node.js API 兼容建设：Linux 优先 / 六端集中对齐

> **Status:** 现行 Linux 优先实施与六端对齐计划；实际覆盖以源码与产品目录为准。

> 状态：A01/A02 台账见 [NODE_API_LEDGER.md](NODE_API_LEDGER.md)（`tools/node-compat/generate-api-ledger.cjs`，Node.js v24.24.0）；A03/A06/A08 已落地：固定样本与分母见 `tools/node-compat/official-cohorts.json`（保留原 128 个 + 预先固定 R8.2 的 14 个样本，共 142），阶段入口为 `tools/node-compat/run-stage-a.py`（module / regression / acceptance），统一证据格式与校验见 `tools/node-compat/evidence-schema.json`、`tools/node-compat/validate-evidence.py` 和 `docs/evidence/node-stage-a-local.json`；A04 工作流分流与架构收敛已在 [PR #52](https://github.com/tims-SP/Cavetto/pull/52) 中落地。后续按 R8.2–R13 拆分为独立功能 PR 推进；现行架构和实际实现仍以源码、[Architecture Map](ARCHITECTURE_MAP.zh-CN.md) 与 [Node compatibility README](../tools/node-compat/README.md) 为准。

## 1. 决策、范围与起点

**本轮决策：先在 Linux 完成当前 Node.js API 兼容建设的完整目标范围，再集中对齐六端。** 日常 `push` 仅执行 Linux 快速实现、调试、回归与权限验证，完整六端验收通过 `workflow_dispatch` 按需触发；合并前必须针对最终候选提交跑通完整六端验收。

- 对照版本：Node.js v24.24.0；Node 兼容层已收敛至正式 `Runtime` / `SourceGeneration` / `Subject`、`AppGateway` 与三空间 `StorageSpaces`（`node-files` 固定挂载于 `<app_sandbox>/storage/node-files`），不再保留独立 `Core` 适配器。
- 严格 CSP 约束：全局 `APPLICATION_POLICY` 持续阻止 `eval`、`new Function` 与运行期 `WebAssembly.compile`（无旁路）。实测 Fastify 5.6 核心路由 `find-my-way`（`compilePrefixMatch` 与 `HandlerStorage.compile`）在无解释回退路径下无条件调用 `new Function`，因此记录为当前版本 CSP 受限框架（Express、Koa、ws、pg、mysql2、redis、jose、node-jose、jsonwebtoken 均在严格 CSP 下完整运行）；`ajv` 与 `fast-json-stringify` 虽有 standalone 预编译模式，但无法绕过 `find-my-way` 路由树构造。
- P0/R4/R5/R6/R7/R8.1 已有实际实现和阶段证据：TCP/TLS、HTTP(S)/WS(S)、作用域文件系统、DNS lookup、压缩、计时器、异步上下文、签名验签、对称加密及密钥句柄等。既有实现不是完整 Node 兼容，后续按独立功能 PR 推进 R8.2–R13。
- 当前光标：PR #52 完成 R8.1 架构收敛、安全边界与六端最终验收后合并至 `main`；后续独立 PR 从 A01–A03（完整盘点台账）及 R8.2 按序推进。
- 目标是 JavaScript/TypeScript npm 生态需要的 Node.js API、能力代理和行为契约；不是复制 Node.js 整个运行时。保持已定的 `vm` 不适配边界，Node-API/N-API 原生插件 ABI 不是当前目标。
- 本项目仍是显式启用的兼容研究，非默认生产 GUI Runtime；当前不宣称 GPUI 生产调度、真机移动端或 Web 网络网关已验收。

## 2. 总体路线与门槛

| 阶段 | 目标 | 进入下一阶段的条件 |
|---|---|---|
| A | Linux 开发基线、API 清单、测试和 CI 调整 | 清单、基线可复现；Linux 快速回归和完整六端工作流分离 |
| B | Linux 功能建设：R8.2–R13 | 每个子阶段目标在 Linux 通过实际运行、回归、安全及资源测试；所有目标 API 有明确处置 |
| C | Linux 收束验收 | 目标范围通过综合回归；性能、权限、资源、剩余风险及共享契约有证据；冻结待对齐的运行时提交 |
| D | 六端集中对齐 | 同一功能契约按平台 Provider 验证；逐端实际执行成功，或记录经过裁决的能力限制 |
| E | 统一验收、正式接入 | 验证生产 Runtime、能力网关、GPUI 调度及 DevTools 接入；不以 headless 或跨编译结果代替产品验收 |

每一轮记录当前提交、变更范围、测试命令、实际结果、剩余限制与下一任务。出现问题：定位 → 修复 → 针对性复测 → 判定；不能仅因为已编译或部分样例通过就关闭阶段。发现计划未覆盖的必要能力时先判断其对目标的实际影响，更新任务；不要以任务数量或 100% 形式覆盖为目标。

## 3. 阶段 A：Linux 开发与验证机制

| 编号 | 任务与交付物 |
|---|---|
| A01 | 从固定 Node.js 构建的 `node:module` 内置模块及公开导出生成完整清单，区分别名、子路径、版本和 API；同时读取 Cavetto 当前 registry、JS shim、Rust provider 和真实测试。 |
| A02 | 建立 API 台账：已实测、部分实现、未实现、明确不支持、未验证；记录行为/授权/平台限制、证据和目标阶段。模块存在或导出名称/类型匹配不等于行为兼容。全部内置模块均要盘点，以免遗漏。 |
| A03 | 保留原 128 个固定官方样本及 R8.1 历史证据；新范围预先固定新增样本和分母，单独记录官方 Node 参考及 Core 实际 verdict，不移除失败断言或将跳过视为通过。 |
| A04 | 调整现有 `.github/workflows/cavetto-node-async.yml` 常规开发流程为 Linux 优先；普通功能提交只执行 Linux 相关构建和测试。 |
| A05 | 保留六端完整验收入口（显式触发），共享原有构建与测试脚本，不删掉 Android/iOS/Windows/macOS/Web 的实际运行和工件验证。设计模式选择与事件行为时防止文档提交或普通 Linux 迭代隐式触发全量矩阵。 |
| A06 | 为模块级、回归级及 Linux 阶段验收提供入口，优先复用 `tools/node-compat` 现有脚本；针对改动跑最短可靠测试，关键契约或阶段收束时运行完整 Linux 回归。 |
| A07 | 优先实际使用既有 `.github/workflows/ssh-debug.yml` 及文档中的 SSH/Tailscale 调试能力处理无法本地复现的 CI 问题；复用 Runner 环境和针对性诊断，避免无原因反复全程重建。若工具无法使用则据实记录并选择替代方式。 |
| A08 | 统一证据格式：版本/提交、基准环境、运行参数、实际通过/失败/跳过/未验证、独立参考、性能统计、峰值资源、复制次数/字节、授权与撤销、GC/关闭后计量、CI run/job/artifact 链接；复用既有报告结构而非平行系统。 |

**A 阶段验收：** 可复现 R8.1 Linux 基线；证明普通开发触发只跑 Linux，六端入口仍独立保留；失败可定位；API 台账足以规划并查漏。此后才启动 R8.2。本文档写入时不修改工作流、不执行 A。

**阶段 A 执行进展：** A03/A06/A08 已交付并通过本地静态验证（`python3 tools/node-compat/run-stage-a.py --level module` 与 `tools/tests/test_node_stage_a.py`）；本地证据见 [evidence/node-stage-a-local.json](evidence/node-stage-a-local.json)（Node v22 本机上的 API 台账检查与官方报告校验如实记为 UNVERIFIED/SKIP，待 Linux CI 使用 Node v24.24.0 运行后补齐）。

## 4. 阶段 B：Linux 功能建设

### R8：Crypto 收束

| 阶段 | 目标 |
|---|---|
| R8.1 | 对称加密、流式处理、密钥句柄（阶段已验收，非完整 Crypto） |
| R8.2 | RSA-OAEP / RSA 加密与密钥管理 / PSS 参数 |
| R8.3 | ECDH、X25519 密钥协商 |
| R8.4 | scrypt、HKDF 等密码派生能力补齐与收束 |
| R8.5 | X509Certificate、加密 PEM、PKCS#8 |
| R8.6 | AEAD 流式语义、剩余 Crypto API（含参数/模式/错误与 WebCrypto 差异）、依赖与性能收束 |

R8.2 执行清单：

| 编号 | 内容 |
|---|---|
| R8.2.1 | RSA-OAEP 加密、解密 |
| R8.2.2 | `publicEncrypt` / `privateDecrypt` |
| R8.2.3 | WebCrypto RSA-OAEP |
| R8.2.4 | `generateKeyPair` / `generateKeyPairSync` 的 RSA 支持 |
| R8.2.5 | RSA-PSS 参数及盐长度兼容 |
| R8.2.6 | 密钥导入、导出与格式兼容完善 |
| R8.2.7 | 复用 Rust 密钥句柄及异步任务队列 |
| R8.2.8 | `jose` 的 RSA-OAEP JWE、`node-jose`、`jsonwebtoken` 实际验证 |
| R8.2.9 | Linux 官方测试、性能压测和全阶段回归（六端验收移至 D） |

比较 ring、RustCrypto RSA、AWS-LC，OpenSSL 作为参考基准；研究成熟实现的密钥生成、目标算法及未来 WASM/iOS 可移植性，不自行实现 RSA 底层数学运算、不为六端分别维护密码算法。Linux 实际验证 Node 双向互操作、2048/3072/4096 位、1000 并发、GC/取消/关闭/隔离、非法密钥、错误填充、篡改密文与异常输入。安全性和现有授权、配额、密钥所有权不可为提高覆盖率或速度而放松。R8.6 收束依赖与共享的密钥生命周期/任务系统，明确 ring 整消息 AEAD 与 Node early-output 的差异，不提前释放未经认证的明文。R8.1 遗留 AES-192-GCM、可变认证标签/IV、ChaCha WebCrypto 等纳入相应盘点。

### R9：网络与通信

在现有 TCP/TLS、HTTP 客户端与 R5 Hyper scoped ingress 基础上补齐，而非重写既有验证实现。

| 阶段 | 目标 |
|---|---|
| R9.1 | `net` 完整连接、监听、Socket 生命周期 |
| R9.2 | `tls` 握手、证书、会话复用和配置 |
| R9.3 | `dns` / `dns/promises` 查询能力 |
| R9.4 | HTTP/1.1、连接池、Keep-Alive、Agent |
| R9.5 | `http2` |
| R9.6 | `dgram` UDP 通信 |
| R9.7 | WebSocket、Web Streams、Fetch 相关生态 |
| R9.8 | 网络背压、权限撤销及大规模并发测试 |

动态授权与 scope 仍由既有 Capability/Permission Engine 决策；DNS 结果不扩张 TCP 权限，传输授权与 HTTP 策略接入边界明确，TLS 证书必须验证。实际 npm 客户端与服务端、错误/关闭/超时场景、1000 连接、混合负载和撤销均需 Linux 证据。

### R10：文件系统与存储

| 阶段 | 目标 |
|---|---|
| R10.1 | `fs` 同步与异步 API |
| R10.2 | `fs/promises`、FileHandle、文件描述符 |
| R10.3 | 文件读写流、随机访问、原子操作 |
| R10.4 | 文件监听、目录监听 |
| R10.5 | 符号链接、路径解析及隔离边界 |
| R10.6 | ZIP 相关生态、zlib、Brotli、Zstd |
| R10.7 | `node:sqlite` 与数据库相关能力评估 |
| R10.8 | 存储配额、权限撤销、资源回收 |

通过 Cavetto 的文件系统能力提供访问，不直接暴露宿主完整文件系统。保留 app 私有目录及 descriptor 所有权边界、配额、阻塞 syscall 的不可撤销副作用等事实，重点测试越界路径、符号链接竞争、撤销/关闭/背压及异常处理。

### R11：基础运行时

| 阶段 | 目标 |
|---|---|
| R11.1 | `Buffer`、TypedArray、ArrayBuffer |
| R11.2 | `stream`、`stream/promises`、`stream/web`、`stream/consumers` |
| R11.3 | `events`、`timers`、Promise 调度 |
| R11.4 | `async_hooks`、AsyncLocalStorage |
| R11.5 | `process`、`os`、`console` |
| R11.6 | `worker_threads`、MessagePort、数据传递 |
| R11.7 | `util`、`assert`、`path`、`url`、StringDecoder |
| R11.8 | `perf_hooks`、`diagnostics_channel`、资源观测 |

优先复用已有标准实现及第三方成熟库；先用实际负载定位瓶颈，再决定下沉 Rust。保持一份模块实例、Cavetto generation 隔离、原有 Core 调度与权限边界；不把 async context 当成独立授权，不产生隐式宿主权限。若某项基础能力是前置阶段的阻塞项，只提前解决必要依赖，不无故扩大整个阶段。

### R12：模块加载与 npm 生态

当前 esbuild 将 CommonJS 依赖处理为运行时可消费形式，当前构建 registry 只处理已知模块。此阶段研究安装期、编译期和运行期的职责划分，不预设必须移除 esbuild，也不以复制 Node Loader 所有机制为目标。

| 阶段 | 目标 |
|---|---|
| R12.1 | CommonJS 加载与 `require()` |
| R12.2 | ESM 与动态 `import()` |
| R12.3 | `node:module` 与模块解析 |
| R12.4 | `package.json`、`exports`、`imports` |
| R12.5 | 模块缓存与循环依赖 |
| R12.6 | CommonJS/ESM 互操作 |
| R12.7 | npm 包预处理、安装及启动性能 |
| R12.8 | 多应用模块隔离 |

验证加载语义、真实 npm 包、模块缓存/循环及异常、启动和运行性能；每个 App 的模块与权限独立，不通过加载器开放宿主权限。此处仍是方案待验证，不代表已经实现了无编译器动态 CommonJS。

### R13：特殊模块与宿主能力

| 模块类别 | 建议处理方式 |
|---|---|
| `child_process`、`cluster` | 宿主授权下的可选能力，区分 Linux 可用与跨平台限制 |
| `tty`、`readline`、`repl` | 按开发工具及应用需求实现 |
| `inspector`、`trace_events` | 与 Cavetto DevTools 对齐 |
| `node:test` | 评估用于上层应用测试的必要性 |
| `v8` | 仅提供有跨引擎等价语义的子集 |
| `vm` | 维持明确不支持，不通过 eval 假仿隔离 |
| `wasi`、`node:sea` | 按运行模型评估必要性 |
| N-API 原生插件 | 不作为当前兼容目标 |

A 阶段台账发现的其他模块、子路径、别名和 API 缺口（例如旧式辅助模块及其替代项）须在 R8—R13 中分配或明确裁决，不因未在表中举例而漏掉。对特殊模块先判定是否有真实 npm/应用需求、跨端语义及授权边界；不能直接推导为必须开放系统能力。明确不适用、拒绝及未实现状态，而非返回伪造结果。

## 5. 阶段 C：Linux 收束验收（冻结平台对齐输入）

| 验收维度 | 完成标准 |
|---|---|
| API 覆盖 | 当前目标范围内每项 API 已有状态、契约、证据及未支持原因；所有剩余项已裁决，目标内阻塞项完成 |
| Node.js 官方测试 | 保留原始断言及历史样本，参考端独立执行；逐项解释失败、跳过和不适用 |
| npm 生态 | 实际业务运行、真实 I/O、交叉结果校验，而非仅验证能导入、占位符通过或 fallback 被算成原生成功 |
| 并发能力 | 1000 并发连接、任务以及复杂混合负载；限额、背压与故障注入 |
| 性能 | Linux 相同硬件、版本、输入、release 配置下与实际 Node 对照；报告延迟、吞吐、启动、内存、GC 和桥接开销、重复测量及波动；不将不同 Runner 耗时直接排名 |
| 数据传递 | 区分同步借用、异步所有权快照、所有权转移、原地处理和必要复制；计量边界与有界 fallback |
| 生命周期 | 异常、取消、GC、关闭 Runtime/generation 后的任务、密钥、句柄、文件、连接、定时器、缓冲均正确收束；不误称已执行 syscall 或已交付数据可撤销 |
| 权限控制 | 拒绝、授权、撤销、并发竞态和跨 App 隔离；不因兼容或压测放弃能力边界 |
| 架构 | 合并重复实现、消除失效垫片和临时分支，维护共享契约与 Architecture Map；不为跨端做无依据的通用抽象 |

真实生态：在既有 pg、mysql2、redis、Express、Koa、Fastify、ws、jose、node-jose、jsonwebtoken 等回归基础上，按真实需求验证 SSH/SFTP、WebDAV、对象存储、RSS、认证加密等与内置应用直接相关的 npm 场景。不要为追求包数量引入无实际价值的测试或放宽授权。

冻结条件：Linux 全目标通过或明确裁决，性能/安全风险记录清楚，确定唯一待对齐运行时代码提交、依赖和样本版本，以及每平台 Provider 契约。开发期不要求六端整矩阵成功；冻结并不意味着未验证平台已兼容。

## 6. 阶段 D：六端集中对齐

| 平台 | 最终对齐重点 |
|---|---|
| Linux | 参考实现及行为基准，作为对齐过程中不回退的 anchor |
| Windows | 文件路径、文件描述符、Socket、进程和系统 API |
| macOS | 文件监听、系统接口及资源生命周期 |
| Android | 应用沙盒、文件访问、网络、前后台切换 |
| iOS | JITless 执行、沙盒、内存及应用生命周期 |
| Web | WASM、Worker、浏览器存储及受控宿主能力网关 |

尽可能共用同一套 JS API 适配层、Rust 能力接口、资源/权限模型、测试契约和核心计算代码；仅在 OS/浏览器能力限制处替换必要的 Provider。开发期也应避免把 Linux 路径、POSIX fd、线程及 raw socket 直接作为跨端公共契约；平台特有能力通过既有平台/能力机制表达，不强行人为拉齐最低公分母。

Web 不能伪造浏览器无法直连的 TCP/UDP、系统 FS 或进程能力。明确本地浏览器可用、授权网关代理、不可用三种语义；没有授权网关就不宣称网络能力已实现。WebCrypto WASI submission-time 串行执行不声称为原生并行。建立必要的 Provider 后逐端实际执行同一契约对应的测试；绝不能把 cross-build 当运行成功或把模拟器当真机。移动端真实进程、iOS JITless 以及真实浏览器 worker 为验收必需，真机和生产 GUI 验收单独记录。某端失败优先对该端定位修复，复跑 Linux 相关回归；必要时重新跑完整矩阵，不承诺只执行一次矩阵。

## 7. 阶段 E：统一验收与正式接入

完成六端实验后再核验实际生产 Runtime、Capability Gateway、GPUI 生产 scheduler 与 DevTools 对接；现有 headless Core 验证不能代替其功能、安全和性能。根据产品需求完成目标范围真实上层应用运行、应用隔离、调试观测/覆盖、故障恢复及跨端能力契约，更新架构图、文档、依赖治理及迁移状态。生产切换和合并需要独立验收依据；无未经授权的主分支合并。

## 8. CI 与开发循环（A04–A07 实施目标）

1. 本地 Linux：修改 → 相关单元/模块测试 → 真正 Core 运行。
2. Linux Actions：标准环境、npm 业务、官方样本和配对性能；阶段结束跑完整 Linux 回归。
3. 失败：保留并读日志、使用现有 CLI/SSH Debug/Tailscale 定位（必要时复用 Runner 环境）→ 修复 → 针对性复跑 → 相关回归；通过后继续下一项。禁止没有新假设地反复全程重跑。
4. R8.2–R13 开发期间普通推送默认 Linux，六端全量 workflow 独立显式触发并保留现有 target、工件与真实跑法。不因临时日志/证据/纯文档提交重复矩阵。
5. 全部 Linux 目标完成并完成 C 后，冻结一个可重现的 Runtime 提交 → 六端运行 → 平台差异修复和相关回归 → 最终矩阵验收。

当前可复用入口：

- `tools/node-compat/build.cjs`、`run-linux-ci.sh`、`run-p0-ci.sh`、`run-r5-ci.py`、`official-baseline.cjs`、`run-r81-perf.py`、现有各阶段独立 Node witness 验证器。
- Core `crates/cavetto-spidermonkey` 下的 `node_async`、`node_p0`、`node_fs`、`node_crypto`、`node_server`、`runtime` 测试及 release examples。
- `.github/workflows/cavetto-node-async.yml`（当前仍默认推送跑六端，A04 调整之）、`.github/workflows/ssh-debug.yml`、既有 mobile/Web scripts。
- 证据统一进入 `docs/evidence/`，指向实际 CI tested runtime SHA；纯证据或计划提交不得重写被测试的 runtime 代码。

## 9. 换窗口执行交接

1. 打开 PR #52，核对最新 head，读取 `AGENTS.md`、本文件、[兼容入口](../tools/node-compat/README.md)、[统一架构图](ARCHITECTURE_MAP.zh-CN.md)，以及 R8.1 最终证据。不要把历史 CI 状态当作新代码的验收结果。
2. **起步 A01–A08，之后连续执行 R8.2–R13**，以 Linux 实际验收为推进条件；各阶段有阻塞就修复和复测，阶段 C 前不要求每轮六端全量 CI。
3. 维护 A02 台账与阶段证据，记录明确的目标范围和不适用理由，逐项收束，不通过伪造兼容率或替代真实测试来达标。
4. 完成 C 后方进入 D，最后 E。若实际证据推翻某个技术选择，按开闭原则替换实现并更新其拥有的契约和架构说明，不增加长期无用兼容层。
5. 本次交接仅规划文档，没有实施 A04 的工作流、没有开发 R8.2、没有执行新测试、没有合并主分支。执行窗口从现有开放 PR 分支接续。
