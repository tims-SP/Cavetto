# Cavetto WASM、原生能力与统一开发调试选型研究
**日期：2026-12-29（UTC+8）｜研究与证据记录（非现行契约）**

> 已认可的后续选型方向登记于[交付目录](../product/feature-catalog.md#六端选型与验收)。现行 [Runtime & Core](../specs/runtime-and-core.md)、[Capability & Platform](../specs/capability-and-platform.md)、[DevTools 控制面](../specs/dev-runtime-control-plane.md) 和[架构总览](../ARCHITECTURE_MAP.zh-CN.md) 继续生效。JavaScript/TypeScript 仍是 Cavetto 的主要开发语言；SpiderMonkey 是当前 JS 执行实现，但不构成对未来多语言运行时的排他性限制。本研究不授权启用侵入式第三方补丁、扩大权限或绕过验收。历次实验修改仅限隔离验证，不是可直接合入的产品实现。

本文件汇总 2026-12-26 至 29 的原生能力/WASM 模块、动态依赖与资源控制、JS/WASM、运行时适配、C/Rust 与 Web 性能、Foxglove/Tracy/cavetto-dev 四轮独立实验及关联渲染/存储研究。记录已认可的方向、推荐技术栈、实验边界与尚未解决的产品问题。不是已经合并的实现或六端发行验收报告。所述实验均在隔离目录完成；本次归档只记录研究与决策，不包含产品实现或新的测试运行。

基准：tims-SP/Cavetto main `06c683d5b2e7e628d6582427ea515df46adc8e38`（最近实验固定快照，非本轮实时仓库核验）；真实宿主 CI 制品构建于 `967a90322246d42e68f1006b31271a87ba77dd33`，实验核对其与当时 HEAD 的运行时代码一致。

## 1. 决策摘要

| 领域 | 决策 | 成熟度 |
|---|---|---|
| 应用与宿主 | 统一 Cavetto 模块机制、能力授权、场景协议、应用包；原生平台 WASM 统一采用 WAMR AOT，Web 使用浏览器原生 WASM | 最终选型已确认；产品接入待验收 |
| 原生平台 WASM | WAMR AOT；iOS 使用嵌入签名 Mach-O 的 AOT XIP；其他原生平台按目标生成 AOT | iPhone 真机回放记录存在；对应 IPA 构建身份及六端产品接入待验收 |
| 嵌入式 / 受限原生目标 | WAMR AOT 为默认；仅 AOT 不适用的明确 profile 才评估 WAMR Interpreter | WAMR 低资源方向有独立实验；真实硬件待验收 |
| Web | 浏览器原生 WASM；可信 JS 直接执行，需能力隔离的 JS 使用受控 guest 或独立隔离源 | Chromium 实验支持；Web 现有 SpiderMonkey guest 不立即替换 |
| C/Rust | 可移植 wasm32，计算密集模块优先 SIMD、批量传输 | 独立实验支持 |
| TS/npm | 复用 esbuild；兼容优先，纯计算热点可选择 C/Rust 或经过验证的静态编译 | 实验支持 |
| 运行时适配 | 窄 Cavetto runtime contract；热路径绕开通用动态 Value 抽象 | 实验支持 |
| 原生库及能力模块 | 通用 WASM、内置且不可独立替换的平台原生 API 模块与可选跨平台抽象并存，复用既有 native provider；各平台无需共用同一接口，详见 §2.7–2.8 | E26 六端独立真实 API 探针 5/5；未接入产品 Host、复杂类型及真机未验收 |
| 动态依赖/资源 | 共享可编译 Module、独立实例状态；按 App 聚合资源、按需加载 | 共享与限制独立实测；完整 loader 未验收 |
| 无 JIT / XIP | 原生 WASM 统一采用 WAMR AOT；iOS 采用 AOT XIP；不启用 JIT，解释器不作为默认生产路径 | iPhone 真机回放数据存在；iOS 16.x 构建版本对应关系仍待核验 |
| 字节码控制 | 局部或开发期插桩；release 不默认全量 Asyncify | 原型通过部分控制；性能不达目标 |
| 图形后端 | Rune 图层体系、软件补足、可选 PocketJS 呈现 | 独立像素实验通过；真机尚未验收 |
| 可选网页内容 Provider | Gecko WASM + Wasmtime + Rune；不作为默认 GUI/浏览器运行时 | E21–E23：原生软件 GPU API 实验通过；真机、安全、真实网站、六端未验收 |
| 版本化存储 | 现有 provider + 原版 RocksDB 快路径、Unstorage 远端不可变备份候选、Web 有序事务 DB | 独立实验支持；在线并发等未验收 |
| 开发入口 | 扩展现有 cavetto-dev CLI，Agent 只需一个入口 | 认可；Round 4 真实 Linux/Web 验证 |
| 控制权 | 现有 Runtime Control、ControlTarget、HostDriver、InspectorRegistry | 认可；保留 |
| Foxglove | 可选只读观测/人类可视化适配；不建第二控制面 | SDK 真实数据订阅验证 |
| Tracy | 可选性能采样；先 CLI RPC，后按需真实宿主热路径 | CLI 真实 capture 已验证，宿主内部未插桩 |
| 正式发行 | 调试模块按构建 feature 选择性移除；内测可保留；不以默认启用替代授权 | 原型/CLI 裁剪通过，六端产品未完成 |
| NightMonkey MIR / Static Hermes | 保留实验检查点和专项优化，不作为通用默认方案 | 存在编译/体积/兼容性权衡 |

**现状说明：** JavaScript/TypeScript 仍是 Cavetto 的主要开发语言；当前 JS 应用执行路径使用 SpiderMonkey，但 SpiderMonkey 不是 Cavetto 唯一的语言运行时，也不限制未来增加其他语言适配。WAMR 选型确定的是原生 WASM 模块执行后端。真实 Cavetto 宿主尚未完成 WAMR 生产接入；本节为已确认的目标架构和实施计划，不代表产品切换或六端验收已经完成。Web 继续使用浏览器原生 WASM，不嵌套 WAMR。

## 2. 单一 WASM、多个运行时：究竟统一什么

统一开发、分发和应用对宿主的访问方式，不强求六端相同的底层 VM。

```text
Cavetto App（JS/TS bundle、可选版本化 HBC，C/Rust wasm32）
                         |
          Cavetto ABI / capability / scene / events
                         |
             窄 Host Runtime Adapter
              /              |                \\
     Native WASM       Web WASM          JavaScript
     WAMR AOT          Browser WASM      SpiderMonkey（现行）
     iOS AOT XIP       Worker            JS/TS bundle
              \\              |                /
     Shared Scene / Capability / Storage / Lifecycle
                         |
     共享现有渲染 / 存储 / 网络 / Worker / 生命周期契约

* JS 引擎或直接 JS 是按信任等级、兼容性、资源预算选择的路径，
  不等于所有 App 都需要 JS 引擎，也不等于 JS 引擎就是 WASM runtime。
```

- JS/TS 的标准源产物仍为 esbuild bundle；HBC 是按引擎版本约束的可选派生产物，保留可用回退路径，而非唯一通用格式。
- C/Rust 的主分发产物为规范 wasm32；原生平台的 WAMR AOT 为按 CPU、OS、ABI、WAMR 版本派生的目标制品，不能跨目标复用，也不替代规范 WASM 源产物。iOS 的 XIP AOT 随签名宿主包嵌入；Web 由浏览器执行规范 WASM。
- 默认每种产品 profile 只携带必要后端；不要为了抽象统一而让所有设备安装三套 VM。
- 统一能力发现、生命周期、事件顺序、内存/资源配额、场景消息、host import/export 语义；不要抹平真实平台能力差异。明确区分 trap、宿主拒绝、unsupported。
- Web 同源 Worker 可以隔离执行线程，但不能单独视为权限安全边界；可信/不可信 App 路线必须区别。iOS 非 JIT 和发行审核路径需单独验证；不承诺审核通过。AOT 只采用经过目标验证的构建、授权生成及分发流程。
- 尽量复用现有接口，避免新增平行渲染、文件系统、网络或调试协议。

### 2.1 原生能力 WASM 化：统一的是模块，而不是操作系统

上一版缺少从应用、原生库到系统能力的分层编译方案。结合 E11 统一模块加载器、现有 Cavetto capability 源码和基础编译工具链，建议按以下四类分别处理：

| 层 | 应包含的内容 | 交付形式 | 能否跨端共享 |
|---|---|---|---|
| App | JS/TS 应用、UI 状态、业务逻辑 | esbuild bundle / 选配 HBC / WASM | 尽量统一 |
| Portable native library | 原 C/C++、Rust 等原生库中的可移植核心，如算法、解析、压缩、图像与音频处理 | Core WASM library；可信热点可有 native build | 同源、常可共享 WASM |
| Platform capability module | 将能力协议、状态机、数据转换、业务策略、输入验证、事件整理编译为 WASM，并声明所需 host imports | 通用 WASM；提供平台原生 API 的部分仅由对应宿主内置，不作为可下载包 | 接口按模块独立，只有需共同语义时统一；可有不同实现 |
| Host native provider | 实际 OS SDK、驱动、权限弹窗、UI 线程、窗口、GPU device、文件/网络句柄、硬件采集 | 随 Cavetto 对目标 OS/CPU 编译的原生模块；Web 为浏览器 API bridge | 保持平台差异 |

**可以让原生能力模块本身成为一个 WASM 库**，由其他 WASM、有 JS runtime 的应用、宿主 CLI 等使用，不要求只有 JS 能访问它。原生能力库可拥有公共 WASM + 宿主构建时选定的内置平台原生 API WASM + 极薄 native provider；后两者由宿主发行制品确定，不经应用下载、安装或替换。若两平台都能使用同一个逻辑实现，不应为了“每个平台一个模块”复制代码。整个 Win32、Cocoa、Android framework、系统动态库或设备驱动，不能仅凭换编译 target 就变成独立、跨端可执行 WASM；真实调用仍由该目标的宿主在授权范围内完成。原生组件源代码和已有目标机器码 DLL/SO/dylib/ABI 不同，后者不能直接作为 WASM 当作通用库加载。

```text
应用（JS/TS，Rust，C/C++，其他已验证语言）
                  |
     统一 Cavetto 模块机制 / 各库自身 ABI
                  |
  公共 WASM 库 -> 依赖解析和查询本端内置 capability module
                  |
        通用 common.wasm / 宿主内置 target-provider.wasm
                  |
  host imports -> 已有 Capability Gateway / Platform Core
                  |
    Windows | Linux | macOS | Android | iOS | Web
    原生系统 API / 浏览器 API / 设备驱动（由宿主持有）
```

不要求所有能力都经过额外一层 WASM：已有成熟 native provider 可直接实现同一 ABI；如果额外 WASM 只做代理、没有可复用逻辑或隔离价值，保留直通适配。对于高频音视频、GPU 提交等，WASM 主要负责策略、命令生成和便携算法，native backend 可保留直达资源的能力。

### 2.2 平台原生能力分配和实际例子

下表是实现目标/候选系统入口，不是宣称现有各端都接入了所列 API。

| 平台 | 可从同一源代码编译到 WASM 的部分 | 需随该端宿主编译/适配的实际能力 |
|---|---|---|
| Windows x86_64/ARM64 | C/Rust 公共库、业务处理、能力 adapter 的可移植部分 | Win32/WinRT/COM、原生窗口与文件选择、D3D/设备资源、系统凭据/通知/硬件 |
| Linux x86_64/ARM64 | 同上 | Wayland/X11、DRM/KMS、DBus/portal、ALSA/PipeWire、系统文件/设备接口 |
| macOS | 同上 | AppKit/Foundation、Metal、AVFoundation、Keychain、OS 授权和生命周期 |
| Android | 同上（不是把整个 APK 转成 WASM） | Android Framework/Java/Kotlin/JNI/NDK、Activity、系统权限、SAF、设备传感器/媒体/GPU |
| iOS | 同上，解释器或符合实际发行约束的路径另行确认 | UIKit/Foundation、Metal、CoreMotion、AVFoundation、Keychain、系统沙箱及权限 |
| Web | 通用 WASM 算法/模块，可加必要浏览器适配 | 浏览器 JS Web API、Canvas/WebGPU/WebGL（按能力）、OPFS/IndexedDB、Fetch、Web Worker、设备权限 |
| 嵌入式（额外 profile） | 轻量通用算法、状态机、无 std/no-std 子集；WAMR WASM/AOT 变体 | BSP/HAL、RTOS/裸机任务、DMA/显示/音频/I2C/SPI 及板级驱动；按实际硬件注册 |

常见职责切分（并非强制新增能力清单）：

| 能力 | WASM 侧 | 宿主原生侧 |
|---|---|---|
| 文件与存储 | 路径逻辑、索引、版本/哈希、格式及冲突逻辑 | 沙箱目录、OS 文件选择/文件句柄、OPFS、远端 transport |
| 网络 | 协议数据、请求意图、数据解析 | 授权、DNS/TLS/连接、超时取消、目标地址策略，以及 Web 的跨源限制 |
| 渲染 | 场景、布局/可移植图形算法、命令、滤镜计算 | Rune/GPUI 对应现有后端、GPU/纹理/显示设备、合成与呈现 |
| 音视频 | 解码/编码、DSP、重采样等可移植库 | 系统采集/播放、硬件 codec、相机/麦克风、系统会话 |
| 传感器/系统 | 采样融合、状态、事件格式及算法 | 位置、加速度、陀螺仪、蓝牙等真实硬件、授权与系统生命周期 |
| UI/系统服务 | 应用 UI 状态/请求、输入数据与流程 | 原生权限/选择窗口、通知、凭据、剪贴板与显示 |
| Worker | 任务、消息协议、协作检查点和便携算法 | 平台线程/Worker 调度、生命周期、阻塞 I/O 取消 |

例如：同一个二维码识别 WASM 库在 Windows、Android、Web 可处理相同格式图像；实际相机帧需要由对应 host provider 获取，得到明确授权后使用句柄/批量缓冲传递。不能因此让模块获得任意摄像头/系统句柄。硬件加速用相同语义的 native provider，软件 fallback 需证明结果和可接受性能。能力不可用时明确返回 unsupported/unavailable，不以假数据模拟真实硬件支持。

### 2.3 复用 Cavetto 已有平台能力系统

固定快照 E10 的实际源码可查：

- `crates/cavetto-platform-core/src/lib.rs` 已导出 ProviderRegistry、ProviderDescriptor、ProviderRuntimeReport、ResolutionPolicy、EnvironmentService、OsPermissionProvider、SupportState、AvailabilityState、AuthorizationState、DeploymentReadiness 等。已有明确的支持性、当前可用性、授权、部署就绪四维状态，还含采样来源/版本/时间与 freshness。
- `crates/cavetto-capability-gateway/src/providers.rs` 的 DomainCapabilityProvider 已有 descriptor、capability_id、probe、invoke；ComposedHostBackend 联合 ProviderRegistry、EnvironmentService、OsPermissionProvider、DynamicPermissionEngine，不另造权限库。native_hosts、linux_host、network、file_dialog 等模块已存在。源文件存在不等于每项真机能力通过。
- `cavetto-capability-gateway/src/lib.rs` 已有 CapabilityBackend、LinuxHostBackend、WindowsHostBackend、MacosHostBackend、TargetProfileHostBackend、NetworkGateway 和 ResourceHandleEntry 等。WASM capability adapter 应调用现有 gateway 并保留原授权、数据和执行上下文，而不是新建系统 API 直通面。
- 按 E10 中对应版本的规范注释，相关权威入口是 `docs/specs/capability-and-platform.md`；实际后续实现须按当时仓库最新规范校对。已有 Provider 的选择政策出现冲突时显式处理，不靠任意优先级或从模块名猜测真实支持性。

**本次建议** 把宿主内置 WASM module 实现作为原生 API Provider 的一种实现形态，或者由已有 Provider 调用可移植 WASM 库；可安装业务模块只消费已注册原生 API，不拥有其注册或替换权。同一能力契约内统一经审核的逻辑能力 ID、参数、结果、资源句柄和版本；平台专用能力允许独立契约（§2.7）。保持 App / System / Home 等既有授权归属、权限撤销、生命周期、资源 owner 和批量事件。可移植模块不得绕过 OS 权限；模块选择与授权不是同一件事。一个实际设备有多个实现时仍用已有 ResolutionPolicy 决定；专用硬件不可用可尝试宿主发行时内置且经过验收的 portable fallback（涉及原生 API Provider 选择时），并报告实际选择的 provider。

### 2.4 编译、ABI 和分发链路

| 输入 | 推荐编译路径 | 适用边界 |
|---|---|---|
| Rust 可移植算法/库 | rustc/Cargo wasm32-unknown-unknown（最小 host ABI）或 wasm32-wasip1（需相应 WASI） | 根据 SDK 实际 imports 选择；不能把 std 文件/线程默认为跨端支持 |
| C/C++ 可移植库 | Clang/LLVM + LLD 或 wasi-sdk；浏览器依赖较重时评估 Emscripten | C 库的 OS 调用、线程、输出需 port 且用对应宿主能力；Emscripten glue 不是任意 WASI runtime 通用产物 |
| JS/TS | esbuild；通用语义交给选定 JS 引擎；可验证热点才静态转 WASM | 避免不完整编译器作为整个 npm 默认路线 |
| Java/Kotlin/Swift/ObjC/C# 等 | 能独立编译的纯逻辑按实际工具链评估；系统框架代码保留本端 native bridge | 不承诺 Android SDK、Apple Framework 或 .NET 原生依赖直接 WASM 化 |
| 平台专用能力 | 公共逻辑/适配部分用 WASM；平台 SDK 薄层按目标 native 编译 | 对应宿主构建时内置并固定原生 API 实现，不能作为独立可安装包，不能把本地原生二进制当 WASM |
| Runtime 部署 | 原生平台统一 WAMR AOT；iOS AOT XIP；Web 浏览器原生 WASM | 编译目标 feature、ABI、WASI 与 WAMR 版本必须匹配；AOT 机器码不能跨目标复用 |

优先 core WASM + 当前 Cavetto 现有 ABI，保持跨后端最小公共功能集。WASI 是可选择使用的一组 host 接口，并非整个系统 SDK；它也不能替代 Cavetto 的业务授权。WIT/Component Model 可作为中长期接口描述、类型化绑定生成候选，不把 Component Model 支持强制设为 WAMR/嵌入式/浏览器初期硬条件。不同 WASI 版本和组件适配不得无声混用。E26 后续设计确定 WIT 作为每模块的接口描述/生成主选，并已验证 Wasmtime 真实组件与 Core WASM 小型路径；正式采用仍受 §2.8、§8.1 验收约束。

构建链与交付建议：源 App/库 -> 统一 schema 生成必要的 SDK ABI 绑定 -> portable wasm32 + 应用 bundle -> 声明式依赖图、ABI version、能力需求、目标 profile、固定资源摘要 -> 按 profile 验证 imports、exports、WASM feature 及执行后端 -> 经现有安装与权限机制加载。应用/业务 WASM 字节码为可移植主制品；release AOT、平台专用 native provider 和可选 HBC 为版本化派生物。平台原生 API 的 WASM、绑定与 native provider 均随宿主发行时构建并固定，不能经上述应用安装链路引入、升级或回滚。只从可信的构建/发布流程接收 AOT 机器码；安装、升级、卸载、编译缓存本身不替代实例权限。正式发行时按模块选择优化/调试符号、来源映射及工具；支持开发构建与精简构建共用同一 ABI。新增 manifest 字段先核对已有 Cavetto 包格式，避免重复 schema。

### 2.5 原生能力库与 WASM 模块的实际链接研究（E11、E12、E13）

此前 Wasmi 统一加载器原型已按逻辑名递归解析 import/export、探测循环、缓存编译 Module、在需要时读取并加载 8 MiB 外部库。相同 common 模块选择不同 provider 得到 scale=2/3，optional 从未加载变成加载并得到预期结果 11。独立 C GUI WASM 接收实际 App mutation 批次并 import Rust common -> selected platform；3 个真实 App 的原 JS bundle/场景输出对应 Linux 与 Chromium Worker 的旧 golden trace（不是完整 GUI 渲染）。C、Rust、JS/TS 经显式检查点恢复也已验证。

但 **platform provider 是模拟值，不调用真实 Windows/Android/Apple API 或硬件**。Linux Native、Web Worker 做过实际原型运行；Windows x86_64、macOS aarch64、Android aarch64、iOS aarch64 的 Wasmi loader rlib 和 Cortex-M4 no_std rlib 交叉编译成功，**未链接对应完整产品、未在真实设备运行**。不能将跨编译成果记为六端原生能力 WASM 化已完成。

E12 的 WAMR 混合构建同时载入 AOT 和 Fast bytecode、同格式库依赖互调成功；默认依赖加载会检查格式，AOT 模块不能简单将 bytecode 改名当同格式库互调。宿主桥接/统一 resolver 另需验证。E13 独立 C caller 与 calc.wasm 的直接 import 在浏览器与 Wasmtime 可运行；未建立完整动态卸载、签名、权限、版本解析或跨模块通用 debugger。设计上优先现有 SDK/安装器接入可分发模块依赖，原生 API 模块只能在目标宿主内置，旧实验的外部动态 provider 仅是研究证据，不作为其发行机制；规则逐步以真实库验收。

### 2.6 iOS、Web 及非 JIT profile 的边界

iOS 技术可行性与 App Store 审核是两个不同问题。此前讨论 a-Shell、Code App 作为相关案例线索，未取得苹果对 Cavetto 的认可，未做 iPhone 真机验证。可在隔离实验验证 Wasmi 或 WAMR 解释器及其他受支持无 JIT 运行时；不能假定运行时解释 WASM、现场编译、签名或不执行 JIT 自然允许线上动态下发 App 功能或开放 native API。App Review Guidelines 2.5.2 与 4.7/4.7.2 对下载内容及非内嵌软件接入 native API 有专门要求，需要结合实际分发形态单独确认。Native provider 由受控宿主实施不等于已解决审核问题。

Web 同源 Worker 能保持线程和模块状态隔离，但不构成独立权限边界；使用 browser 原生 WASM 时仍须受限 imports 和宿主管理。可信 App 可以直接浏览器 JS/JS glue；不可信 JS 若要能力隔离，由现有 SpiderMonkey guest 或其他实际验收的 guest/独立隔离源执行。对 nested WASM 运行时可作为特定控制、移植、调试 fallback 检查，而不是在高性能 profile 默认二次解释。

工具链官方依据（本次查阅；技术文档而非本项目实测）：
- Rust targets: https://doc.rust-lang.org/stable/rustc/platform-support/wasm32-unknown-unknown.html 、https://doc.rust-lang.org/stable/rustc/platform-support/wasm32-wasip1.html
- Emscripten API 限制: https://emscripten.org/docs/porting/guidelines/api_limitations.html
- WIT world: https://component-model.bytecodealliance.org/design/worlds.html
- Apple App Review Guidelines: https://developer.apple.com/app-store/review/guidelines/ ；4.7.2 变更说明 https://developer.apple.com/news/?id=ey6d8onl


### 2.7 模块系统结构与平台专用接口（用户认可，实施前设计）

在 §2.1–2.6 的基础上明确：**跨平台是模块可以选择具备的属性，不是任何模块的强制义务。统一模块机制，不强制统一六端原生接口。** 每个平台可拥有一个或多个独立、随宿主发行内置且不可运行时变更的原生 API WASM 模块，它们可以声明不同 WIT package/world、签名和依赖。平台专用业务模块不因此成为原生 API Provider。跨平台抽象仅由有实际共同语义的使用方按需建立；两端有同源可移植实现时仍复用，不为平台划分而复制代码。

~~~text
App / GUI / 第三方模块 / 服务
             |
 Core（包、依赖、激活、代次）+ 已有授权契约
             |
 通用/平台专用业务 WASM ── 可选跨平台抽象 WASM（可授权安装）
             | 类型化 import/export；仅引用已内置原生接口
 ═══════════ 宿主发行信任边界 ═══════════
 本端内置且固定的原生 API WASM/Native Provider
             |
 按目标选择的实现：Wasmtime / Wasmi / WAMR / Browser WASM
             |
 Capability Gateway / Platform Core / Native Provider
             |
 Windows / Linux / macOS / Android / iOS / Web
~~~

| 模块形态 | 示例 | 分发与接口 |
|---|---|---|
| 通用计算模块 | 图像处理、解析、响应式核心 | 可移植 wasm32 库，尽量一次编译、多端复用 |
| 通用业务模块 | 文件索引、阅读器业务、数据库逻辑 | WASM 或现有 App bundle + 显式能力依赖 |
| 平台专用原生 API 模块（内置） | Win32、AppKit、Android SDK、UIKit、Linux portal、浏览器 API | 各自独立 WIT 接口，WASM/绑定/native provider 随对应宿主发行固定；不可独立下载、安装、更新、替换、卸载或注册 |
| 平台专用业务模块（可安装） | 仅 Windows 或 Android 可用的业务功能 | 可遵循现有应用包策略分发；只能声明 import 并经授权调用内置 API，不得成为同名内置 Provider |
| 可选跨平台抽象模块 | 文件选择、通知、剪贴板 | 在共同语义确实存在时封装多个 Provider；显式选择与 fallback，缺失能力如实报告 |
| 独立插件（未来可含原生扩展） | 第三方解码器、专业设备、应用未提供的能力 | 独立授权主体和插件接口；可选目标专用机器码扩展，不能替换或动态注册宿主内置 API；见 §2.10 |
| 原生加速 Provider | GPU、音视频、硬件、系统对象 | 可信宿主原生实现；若额外 WASM 只转发而无隔离或复用收益，保留原生直达 |
| 运行时实现 | JS 引擎、其他语言执行环境 | 按兼容性、目标资源和调用需求选择 WASM guest 或宿主后端；并非应用必须依赖 JS |

例如 Windows 可定义 windows:system、windows:graphics，macOS 可定义 macos:appkit、macos:metal，Android 可定义 android:device，Web 可定义 web:navigator。这些仅为命名示例，不是已注册接口，也不要求相互映射。实际命名、接口版本及能力 ID 按现有规范审查。平台专用 WASM 不等同于将系统动态库、驱动或系统 SDK 整体换 target 编成 WASM；原生声明的目标 ABI、线程、生命周期和系统许可仍由可信宿主处理。模块签名不是宿主权限，也不允许普通第三方业务包直接注册任意本机动态库；未来原生插件属于单独的显式扩展信任边界（§2.10）。

**平台原生 API 模块的不可变性（用户明确约束，强制设计要求）：**

- 每个目标的原生 API WASM、WIT 接口表、宿主绑定及 native Provider 都是 Cavetto 宿主发行的一部分，由目标构建与可信发布流程确定；不是插件、市场商品或应用安装依赖。可作为宿主内嵌字节或发行固定资源，亦可直接用原生绑定实现，不强制额外 WASM 转发。
- 内置模块代码、接口身份、绑定实现和注册表由宿主发行版本固定。任何应用、第三方 WASM、注册表服务器、应用安装器、远程内测、CLI/调试接口都无权下载后导入、动态注册、覆盖、热替换、单独升级或卸载该模块；即使拥有合法应用签名也不能改变此边界。开发变更通过重新构建宿主验证；发布变更只通过完整可信 Cavetto 宿主发行升级/回滚（非独立原生 API 模块更新）。
- 宿主启动/组装时建立受保护的内置接口表，运行时可按需实例化/缓存发行中已存在的制品；实例状态、系统能力可用性、授权和资源生命周期仍可正常变化，不等于允许修改模块代码或其身份。应用只能引用和调用内置接口，不能通过 Manifest、同名包、路径重定向、alternative、外部缓存或跨模块导出冒充/遮蔽该身份。
- 依赖解析先区分受保护的内置接口引用和可安装应用模块依赖；若原生接口缺失、版本不匹配、平台不支持或权限未获授，直接返回相应错误；禁止触发下载安装、自动补齐替代实现或绕开 Gateway 调用。内置实现的兼容版本及 fallback 必须均由宿主发行固定并复用既有 ResolutionPolicy。
- Web 的内置含义是构建时绑定在同一受信任 Cavetto Web 宿主发行中；浏览器加载该发行的固定、版本一致的 WASM/资源是正常页面加载，不是按应用需求从外部仓库下载原生 API 模块。不得由可安装 App 改写发行的接口表或将远程资源替代该制品。嵌入式以固件/宿主发行固定的内置表为准。

该约束只针对提供平台原生 API 的可信模块，不禁止普通通用/平台专用业务模块及可选跨平台业务抽象遵循既有安装和授权政策。业务模块不得自行注册或替换宿主内置原生 API；GUI/其他 WASM 可消费内置模块的已授权 WIT 接口。未来独立原生插件仅能在自己的命名空间提供扩展服务，不得冒充、覆盖内置 Provider 或作为内置接口缺失时的隐式下载 fallback（§2.10）。

**必须复用的现有归属（核对 main `a8dfab2793767ddba0f73456993a6bc7d97e17c5`）：**

| 现有边界 | 本方案使用方式 |
|---|---|
| `cavetto-core`（L3）及 `cavetto-install`（L1） | 扩展现有可安装包/依赖、签名、版本、激活和卸载契约；内置 API 仅支持依赖引用，不可成为安装/更新/卸载对象；保留应用身份、信任、试运行和回滚 |
| `cavetto-registry-client`（L3） | 仅为可分发业务模块复用发现、目录、下载与版本；原生 API 模块不进入可下载安装目录，也不存在独立市场或安装器 |
| `cavetto-platform-core`（L1） | 复用 ProviderRegistry、ResolutionPolicy、EnvironmentService；内置原生 API 仅由目标宿主受控注册，保护接口身份和实现不被安装包替换；区分目标支持、当前可用、授权、部署就绪 |
| `cavetto-capability-gateway`（L2） | 复用 AppGateway、DomainCapabilityProvider、ComposedHostBackend、动态权限、OS 许可和资源所有权；保留唯一网络/数据授权路径 |
| Core `Exchange` | 复用跨主体 Feature 授权、代次与资源租约语义；扩充经过版本化审查的接口调用，不把任意调用塞进已有 Collect/Save 业务数据路径 |
| `cavetto-runtime`（L3）及 `cavetto-control`（L1） | 复用会话、HostDriver、控制租约、观察与干预契约；不新增模块专属管理服务 |
| L4 引擎适配器、L6 组装根 | WASM/runtime-specific 公开 API 和平台实现只在所属适配边界接线，Core/App 不依赖具体引擎类型；平台专有原生 API 模块及其注册在对应宿主发行组装时固定 |
| `cavetto-dev-cli`（L5），Scene / Rune / Motion | 统一开发入口；GUI 仍经既有场景与输入协议，禁止另建渲染树、动画时钟、存储或网络体系 |

源码核对：[`package::Manifest`](../../crates/cavetto-core/src/package.rs)、[`Exchange`](../../crates/cavetto-core/src/exchange.rs)、[`Execution`](../../crates/cavetto-core/src/execution.rs)、[ProviderRegistry](../../crates/cavetto-platform-core/src/provider.rs)、[DomainCapabilityProvider](../../crates/cavetto-capability-gateway/src/providers.rs)。现有 Manifest 已含 publisher/version/schema/provides/dependencies/capabilities，Feature 的 Operation 却是固定 Collect/Save 与整数版本，现行包导入不动态执行第三方 payload。因此所需的是扩展同一个模块契约的标识、版本和执行适配，不是假定现有 Exchange 已是通用 WASM 函数路由。现有 Manifest 拒绝未知字段；新增格式/接口标识要版本化，保留旧包校验、原操作权限和迁移/回滚，旧宿主不得误解释新包。既有 SDK 的能力声明白名单也不能仅因生成绑定而自动扩大。

**模块声明及解析（概念字段，不提前冻结新 schema）：**

| 声明 | 语义 |
|---|---|
| Identity / Version | 可安装模块使用现有包 ID、发布者、发行版本和数据 schema；内置原生 API 身份由宿主发行固定且不得被包占用；与接口版本分别管理 |
| Targets / Runtime requirements | 实际支持的 OS/架构/最小系统版本、WASM feature、WASI、运行时/目标 artifact 兼容约束；不可用即明确拒绝 |
| Imports / Exports | 具名 WIT package/world/interface、精确版本及类型签名；各平台接口独立，不能从同名推断 ABI 或语义相容 |
| Capabilities | App 或独立插件声明并取得授权，模块的潜在/实际能力使用按 imports 与运行来源归因；由既有 Subject/Execution/Gateway 裁决；接口存在或模块导入不等于获授权（§2.9） |
| Dependencies | 可安装模块复用已有 Required/Recommended/Optional 及显式有序 alternatives；内置 API 依赖只解析宿主内置表，不触发下载或替代；检查缺失、循环、冲突，不自动降级或偷换实现 |
| Resources / Artifact | 可安装模块资源声明和摘要、源 WASM、可选目标 AOT 与绑定版本复用既有信任；内置 API 制品及其绑定由宿主发行固定，不通过应用安装/外部缓存获得或替换；不随意下载/执行未经信任的本机机器码 |

按目标宿主的真实支持条件解析所需模块，先核对适用平台、版本、imports/exports、权限及资源预算，再激活。共享已编译代码不共享未经授权的实例状态、线性内存或资源。跨主体调用采用现有受信任执行上下文，不能借被调用模块的权限代替调用者授权；结果交付、取消、撤销和代次退役仍核对权限及资源所有权。可安装业务模块按需加载、更新与卸载独立执行；内置 API 仅能按需实例化宿主发行内的固定制品，不能独立更新或卸载；旧应用代次句柄和调用租约失效；有副作用操作不因 trap 自动重放。聚合计量与超时/抢占能力仍按 §5 及各 profile 实测。

**调用路径及性能原则：** 同一模块内普通函数；同一兼容执行域的模块优先类型化 import/export（仅在满足隔离/授权边界时直连）；WASM→原生走生成的类型化宿主绑定；跨 execution store、runtime、Worker/进程按实际边界桥接，不能承诺等同直接调用。控制面使用现有结构化协议，热路径不要求通用 JSON、RPC、JS、动态 Value 或每元素跨界；大数据用受控 buffer、资源句柄、流与批量调用（不同线性内存/线程并不保证零复制）；GPU/音视频可保留授权后的 native 资源直达和批量命令。任何快路径优化不得绕过权限、生命周期、输入验证与内存安全，并以真实端到端对照验证收益。

### 2.8 平台专用 WASM 接口生成（E26 独立六端实测与产品路线）

**生成流程：** 现有 SDK/头文件/元数据及已生成绑定 → 原生签名提取 → 人工审核的语义标注与允许暴露的接口集合 → 各模块的 WIT 描述 → 生成 guest 多语言绑定、native adapter、runtime 注册、接口文档与兼容性校验数据 → 在目标宿主构建/可信发行时内置固定的 API 模块与注册表 → 应用 SDK 仅分发接口声明及消费者绑定，复用现有依赖及 Gateway。共享生成设施而不是共享全部 API；简单生成应是确定性的，绑定/接口版本、目标和生成器版本可追溯。不编写通用 C++/Swift/JNI 编译器；不依赖私有 SDK 或修改上游私有实现。

| 目标 | 尽量复用的工具链 | 实际验证与下一步 |
|---|---|---|
| Windows | Windows Metadata、windows-sys/windows-bindgen | E26 使用现有 Win32 绑定；再验证目标 metadata 提取、版本/COM 生命周期 |
| Linux / C / C++ | LibClang、bindgen、libc | E26 实际提取 Linux 头文件与 scalar raw WIT；复杂 C/C++ 类型、回调及对象所有权待验 |
| macOS | objc2 / Foundation、必要的 Swift/C ABI 工具 | E26 Intel macOS 真实 Foundation 调用；AppKit/Metal、纯 Swift、ARM 桌面待验 |
| Android | NDK/ndk-sys、Android SDK/JNI 生成器候选 | E26 x86_64 API35 模拟器实测 NDK/libc；未来按需验证 Kotlin/JNI、Activity 与移动设备 |
| iOS | objc2 / Foundation/UIKit、必要的 Swift/C ABI 工具 | E26 ARM64 iPhone Simulator；真机、纯 Swift、系统授权及发行边界单验 |
| Web | WebIDL / wasm-bindgen / web-sys | E26 实际 Chromium，原生 browser WASM + JS Web API 绑定；Worker、其他浏览器及发布宿主另验 |
| 第三方库 | 已公开头文件、ABI 描述、生成的 language binding | 仅为实际能力导入必要符号；纯可移植逻辑直接编译，复杂 host API 明确适配；不尝试暴露任意系统 SDK |

WIT 作为跨语言、每模块可独立版本化的接口描述层；用 wit-bindgen、wasm-tools 和现有 native bindings。Wasmtime 可选择真实 Component Model（自动 Canonical ABI lifting/lowering）；Core WASM + 生成的 typed adapter 是 Wasmi、WAMR 和浏览器候选，按目标已有功能与特性验证。不要为了 WIT 把全端 runtime 强制替换成组件运行时，也不能假定 WAMR 已验证本轮组件/生成路线。字符串、数组、record/variant、result、资源句柄、回调、异步任务、线程 affinity、错误映射、取消/释放、SDK 版本及 OS 授权需要明确约定；先针对使用到的类型与能力扩充生成器，不追求整个 SDK 的无审查自动导出。

**E26 验证结果（独立 lab，非 Cavetto 产品宿主）：** Rust guest 使用 wit-bindgen 0.64.1；同一个 16,577 B core guest 的 SHA-256 为 `2add39a84d2b24ba9817ab4e537d370d1264a29b0728ab04bcafeed0a4189816`。以下为真实运行、非交叉编译或 dummy provider：五项断言包括四个实际系统/浏览器探针（时钟、CPU 数量、平台探针、诊断字符串）及一个 5 字节 checksum ABI 探针；每端 mask=31。平台探针/诊断字符串本身语义有意不同，验证统一调用机制，不证明接口语义可以互换，也不要求生产统一这五个 API。

| 平台及实际环境 | 平台 API 示例 | 时钟直接/经 WASM（ns） | 平台字符串直接/经 WASM（ns） | 验证 |
|---|---|---:|---:|---|
| Windows x86_64 CI | GetTickCount64/GetSystemInfo/GetCurrentProcessId/GetUserDefaultLocaleName | 1.68 / 26.37 | 49.90 / 277.10 | 5/5 |
| Linux x86_64 CI | clock_gettime/sysconf/getpid/uname | 21.65 / 43.22 | 259.03 / 477.30 | 5/5 |
| macOS Intel CI | NSProcessInfo | 129.72 / 177.50 | 1030.28 / 2535.57 | 5/5 |
| Android x86_64 API35 emulator | libc + android_get_device_api_level | 53.36 / 73.25 | 858.16 / 1582.93 | 5/5 |
| iOS ARM64 Simulator | NSProcessInfo + UIDevice | 65.70 / 78.21 | 1442.79 / 1797.21 | 5/5 |
| Chromium Web | Performance、Navigator、devicePixelRatio | 238 / 414 | 4750 / 9150 | 5/5 |

原生是 Wasmi 2.0.6 宿主直接调用与经 guest 调用对照；Web 是直接 JS 浏览器 API 与两个 WASM 模块经真实浏览器绑定调用对照。每 case 七轮中位数，原生 50,000 次（字符串 1,000 次），Web 100,000 次（字符串 2,000 次）；含真实 API 自身、guest 循环和数据转换，不是纯 FFI 指令延迟，不能跨机器比较或直接等同真实 App 帧时间，也未含产品 Gateway 的完整授权开销。Android 先经历 SDK 命令、API24 链接及 AVD 路径失败；API29 外部符号最低级别修复、显式 AVD 目录后在 API35 实际通过；iOS Simulator 不算物理 iPhone，macOS Intel 不算 ARM 桌面，Web 不算任意浏览器。CI 原始结果：[Windows/Linux/iOS](https://github.com/tims-SP/github-actions-lab/actions/runs/52436868338)、[macOS Intel](https://github.com/tims-SP/github-actions-lab/actions/runs/52437833473)、[Android 最终通过](https://github.com/tims-SP/github-actions-lab/actions/runs/52438820771/job/162216486872)；[Android API24 链接失败](https://github.com/tims-SP/github-actions-lab/actions/runs/52437525153)、[API29 编译通过但 AVD 路径失败](https://github.com/tims-SP/github-actions-lab/actions/runs/52437920638)保留作为负证据。Android external symbol 版本依据见 https://developer.android.com/ndk/reference/group/apilevels 。

| 自动化样本 | 实测 |
|---|---|
| Linux LibClang 19 读取 24 个原生签名 | 24/24，有 6/24 标量形状可机械生成 raw WIT 且通过解析/绑定生成；这不是无需授权的安全能力覆盖率，也不是整个 SDK 的比例 |
| 选定 4 个真实 Linux API | 4/4 签名提取、2/4 可机械标量投影；其他 2 项输出指针/结构体需语义适配 |
| WIT → Rust / C guest 绑定 | 各 5/5；Rust 已编译运行，C 仅成功生成未编译运行 |
| WIT → Wasmi / Browser 宿主注册 | 各 5/5，生成代码在 Linux 与 Chromium 重新运行通过 |
| Wasmtime 51.0.0 Core + 真正的 Component Model | Linux 各 5/5；组件另编译、WIT 声明 verify/bench exports，Python host 无手写 canonical lowering/lifting，此处只证明兼容性，不作为生产 Rust host 性能 |
| 最小原型手写量 | WIT 13、Wasmi 生成器 27、ABI helper 19、五原生端适配 28、Web 生成器 21、Web ABI helper 11、Web API 实现 5、映射文件 2，共 126 紧凑源码行；不含测试、生成代码、依赖、浏览器测试初始化和生产完整权限/资源/异常/异步实现 |

E26 使用现成 SDK 声明，而非六端都从原始 SDK 自行生成；尚未验证 COM、C++ 对象、JNI、Swift-only、资源型/异步/回调、长 buffer、权限撤销和实际 App。不能从这个小原型推算整套平台 SDK 代码成本，不把标量形状或生成绑定覆盖率冒充安全暴露覆盖率。将原有共享探针实验作为生成机制可行性证据，下一批改成每平台独有 WIT 接口实测，验证没有六端公共接口也能加载及互调。

**统一开发入口（拟议命令，不是已实现 API）：** 在现有 cavetto-dev 增加 `module init/generate/build/inspect/test/bench`，分别复用 SDK 脚手架、现有构建、接口生成、依赖与目标诊断、测试和计时设施；已有 `package` / registry 路径仅负责可分发业务包的安装、签名、发布、升级与回滚；原生 API 生成及构建只用于宿主开发/发行，不提供 CLI 安装、热替换或远程变更入口；`debug` / state / trace / perf / batch 仍走 Runtime Control，Foxglove 与 Tracy 仅为可选观测/采样。生成器可在开发机调用各官方工具，CLI 本身不拥有应用会话，也不另建独立 CLI 或调试权限。命令的最终命名、错误枚举及 JSON schema 在对应现有开发控制面和 SDK 规范实施时审查。


### 2.9 应用级授权、模块级权限使用归因（用户认可）

**权限边界等于信任主体，不等于代码拆分边界。** 普通应用内部 WASM、依赖库、GUI/计算模块即使拆分成数百实例，也默认共享应用授权主体，不建立逐模块 ACL、逐模块用户授权弹窗、权限数据库或额外沙箱。单独安装、独立信任的插件可以拥有自己的 Subject 和授权范围，插件内部仍不必逐模块授权；不同主体不能自动继承对方权限，确需共享能力时采用既有 Exchange/Gateway 的显式作用域及委托/资源租约，不能借插件权限越权。

- **潜在能力**：构建/加载时从 WIT、实际 imports、可解析依赖接口及 SDK 能力映射收集可能使用的能力，生成诊断及清单供应用开发者审核；间接调用、动态分派及静态链接内部分解可能无法完整归因，报告未知或聚合范围，不冒充完整证明。依赖导入不会自动获得授权，也不要求所有依赖逐个手写权限声明。
- **用户授权**：沿用 App/独立插件的 Manifest 声明、安装身份、运行代次、动态权限与 OS 授权。宿主能力调用找到对应授权主体，未授予按该主体既有策略拒绝或申请；模块数量、拆分或合并不引起额外权限申请，新增能力仍要遵守原有权限申请规则。原生 API 内置不可变约束保持。
- **实际使用记录**：在现有 Gateway 能力入口绑定宿主生成、不可由 guest 自报的模块实例 ID（包/版本、实例/代次），关联主体、能力 ID、动作/脱敏范围、请求/允许/拒绝及授权变化；区分实际 API 执行结果与授权结果。记录直接调用者；有可信因果上下文才记录上游模块/异步任务链，缺失标记未知，不将依赖图当动态调用链。静态合并模块只保证可识别的制品粒度，函数/库级细分可选符号映射。
- **性能和隐私**：在本来就需要经过权限入口的调用上归因，初始化解析能力 ID，尽量记录紧凑标识；同一可信执行主体内的纯计算及普通模块调用不追加权限检查或强制全量 trace。复用原有必要安全审计（权限申请、拒绝、撤销等），不以采样替代必须保留的事件；普通成功调用可按主体/模块/能力聚合统计首次/最近/次数，详细调用链、参数（敏感内容禁止采集）和性能 trace 仅为可选开发观测，有界缓冲、异步读出并报告丢弃/不完整状态，不在热路径同步落盘、JSON 序列化或新增全局锁。撤权和资源失效仍由已有网关处理。无实测的低成本仅是目标。
- **后续观测**：沿用同一套主体/模块/实例/任务标识，未来接入 cavetto-dev/Runtime Control、Foxglove/Tracy 的 CPU、内存、调用图及火焰图；暂不新增性能可视化子系统。审计结构、日志保留期、采集开关与可信调用边界以实际实现和风险决定，避免记录令牌、文件内容、个人数据。

现行 `Execution` 以 Subject 和 App 能力声明限制访问，`AppGateway` 负责授权调用，`DynamicPermissionEngine` 已有授权与撤销审计（见 [Execution](../../crates/cavetto-core/src/execution.rs)、[AppGateway](../../crates/cavetto-capability-gateway/src/app_gateway.rs)、[权限引擎](../../crates/cavetto-capability-gateway/src/permission.rs)）。只扩展现有调用来源及审计关联，不建立平行授权系统；模块能力使用归因不是模块级安全隔离证明。产品验收应比较归因关闭/必要记录/开发完整追踪的实际性能、内存与调用开销，并覆盖应用授权未改变、未获授权调用、跨插件调用、异步发起者与静态合并粒度。尚未实现或测量。

### 2.10 独立插件的原生扩展（远期方向，非当前实施范围）

用户提出类似 Node.js 的 Node-API（常见 .node 原生扩展），使独立插件能够提供应用或宿主尚未提供的原生功能。Node-API 的可借鉴之处是面向原生插件的稳定 C ABI 并与 JavaScript 引擎细节解耦（[官方说明](https://nodejs.org/api/n-api.html)）。Cavetto 的候选设计应面向 WASM、多语言、现有模块系统而非仅 JS；不承诺加载现有 .node 文件，不需要引入 Node.js，也不将 Node-API 的 JS 对象模型直接照搬为 Cavetto ABI。

| 层 | 设计边界 |
|---|---|
| 内置原生 API | 继续由目标 Cavetto 宿主发行固定，不允许任何插件安装、修改、替代或冒充 |
| 普通应用模块 | 使用现有 WASM/JS 模块机制，引用并调用已授权的内置接口或插件服务；不自动获得执行本机机器码的权利 |
| 独立插件 | 具有自己的身份、发行制品、显式依赖、版本、接口名称及授权边界；允许按目标提供可选 native addon，接口由插件自己的命名空间独立导出 |
| 原生扩展 ABI（候选） | 按平台/架构/宿主 ABI 版本编译 C ABI 与目标动态库或其他受支持制品，使用显式类型、错误、资源句柄、所有权、线程/回调与生命周期契约，必要时配套独立 WIT 供 WASM 消费，不向插件暴露宿主内部 Rust/C++/JS VM 对象 |
| 信任与发行 | 独立原生能力需显式安装/信任及宿主策略批准；签名校验确认来源与完整性，不等同于安全或权限。插件制品不能成为普通 WASM 自动下载并执行的内置依赖替代物。 |

原生机器码与 WASM 不是同一种安全边界。把任意原生插件装入主进程意味着代码可在 OS/进程权限范围内直接使用系统调用和进程内存，无法仅靠 Cavetto Gateway、WIT、应用权限清单或调用记录保证限制/归因。因此默认候选是独立受控进程/服务、可验证的 OS 隔离、明确授权及必要资源代理；原生直接系统调用的权限与可观测性以实际平台隔离能力为准，不宣称全部纳入 Gateway。宿主进程内原生扩展仅可作为后续宿主完全信任的特例另行审查，不作为普通第三方默认方案。插件访问真实 OS 额外能力应有可查的主体、范围和生命周期，不能把权限记录冒充约束。跨主体调用仍按明确契约和授权，不能绕过内置 API 的不可变性。

先以有实际需求的桌面插件验证稳定 ABI、独立权限及隔离、崩溃/卸载/升级、资源释放、跨语言 WASM 调用及性能；安卓/iOS 及 Web 的原生扩展加载、隔离与发行可行性分别研究，不默认所有平台支持第三方目标机器码。在浏览器中使用宿主允许的 Web API / WASM 插件而非任意平台动态库。若目标平台不能满足安全或发行条件，明确标记 unsupported，保留 WASM 插件方案。具体包格式、ABI 名称、安装 UX、开发 SDK 和隔离选型均留待有真实需求时另行设计；不加入本轮三个 WASM 实施批次的必做范围，不新增 CLI 或改动现有内置注册表。此前 E26 没有验证原生插件能力。

## 3. JS 引擎选型与实测

### 3.1 计算与应用脚本的性能

以下有多个不同批次。只在同一行、同一组输入和测量口径内作比较。单位为 ms，均不是六端真实 GPU 帧时间。

| 测量组 | QuickJS-ng | Hermes HBC | Static Hermes |
|---|---:|---:|---:|
| 历史 WAMR AOT O3，逐 case CPU 中位求和 | 2352.434 | 1517.862 | 1107.657 |
| 新交错批次 WAMR，CPU 中位求和 | 3110.61 | 1895.63 | — |
| 同新交错批次 Wasmtime | 2230.15 | 1419.06 | — |
| Chromium：JS 嵌套 WASM，init+run 汇总 | 3318.53 | 1897.23 | 2039.59 |
| 原生引擎批次（含启动退出） | 1525.38 | 779.91 | — |

同原生组 Node 为 704.91 ms；同 Chromium 组直接浏览器 JS 为 457.64 ms。新 host 交错批次 112/112（28 校验、84 计时），Chromium 168/168（28 校验、140 计时），原生 126 个有效记录。历史批次与新批次环境/调度不同，不能横向混算加速率。

历史 WAMR O3 结束时 guest 线性内存 QuickJS-ng 3.5–5.9375 MiB、HBC 配置 20 MiB、Static Hermes 约 17.5 MiB；三个 App 已存 AOT 计划体积分别约 3.28/6.04/48.20 MiB，属于对应实验产物，不是完整产品安装包。新批次 WAMR CLI 进程 RSS 约 NG 49–51/HBC 68 MiB；Wasmtime CLI 约 NG 19–22/HBC 30 MiB，构建与宿主不同，不能替代嵌入式实际 RAM。Wasmtime 预编译 NG 1.138 s、HBC 1.436 s（两个并发编译测量）。

判断：Hermes HBC 性能方向明确，QuickJS-ng 低内存方向明确；Static Hermes 虽在历史 WAMR 批次较快，但专用 AOT 体积明显上升，且不能把编译器生成代码当作通用 JS 解释器的生态保证。选择两个用途不同的候选 profile，而不是强制全平台共享某一引擎。精简 HBC guest 为实验修改过的宿主适配及单线程对象构建，不能等同完整原生 Hermes；缺失 eval/new Function/Intl 等能力需要纳入真实应用验收。

应用测试：Foundation 阅读器、暂存板、文件管理器保留真实业务 JS/响应式/事件和场景批次，校验原始轨迹，但跑分宿主不真正完成 GPU 绘制或普通文件/网络 I/O。浏览器 WASI shim 0.4.2 使用内存文件；fresh Worker，每次测量不含 Worker 创建及网络下载。Chromium Headless 159.0.8154.112/Linux x86_64，不代表 Safari、Firefox、Android、iOS 或低端硬件。

### 3.2 npm 与语言兼容性

- 固定版本、单个功能用例的 17 个 npm 依赖：QuickJS-ng 和 Hermes HBC 在对应实验组均 17/17；需要宿主提供微任务等接口。历史 Wasmtime Static Hermes 17/17、NightMonkey 16/17。
- ScriptC 0.6.0 直接 TS、关闭 Node islands 为 5/17；先 esbuild IIFE 再编译为 3/17；默认策略 7/17，多配置并集 8/17。不是通用 npm 执行路径的合理默认值。
- 历史 NightMonkey/Static Hermes 语言/API 探针为 19/25、18/25；NightMonkey Unicode 不完整但部分 Web API 更好；Static Hermes Unicode 较好而 Web API 较少。历史测试中的 Zod 遇到 V8 单函数体积限制，不应据此宣称所有 npm 均兼容。
- 17/17 只意味着固定用例行为符合预期，不保证整个 npm 包、动态代码生成、模块加载、DOM、Web API、多线程、Unicode 或其他入口。
- 维持 esbuild 为项目 npm 打包入口，宿主 API 由 Cavetto 实现。仅对确认收益的热点使用静态 JS/TS 编译或 C/Rust，不另造完整 npm 工具链。

### 3.3 为什么暂不选择 NightMonkey MIR

**修正早先中断时的状态：** 本次重新翻阅保存的最新 v4 检查点后，确认 NightMonkey 阅读器与暂存板已在后续恢复中运行成功；只有文件管理器仍无可用 AOT 产物。不可沿用“三个 App 均未完成”的早期描述。

同 v4 交错批次 CPU 中位数（每个已完成 case 五次计时），AOT 与线性内存见检查点：

| App/计算 | NightMonkey MIR WAMR O3 (ms) | Static Hermes LTO WAMR O3 (ms) |
|---|---:|---:|
| 阅读器 | 288.087 | 161.920 |
| 暂存板 | 207.514 | 115.691 |
| 文件管理器 | 未完成 | 851.206 |
| 整数 | 164.248 | 721.680 |
| 浮点 | 83.922 | 45.984 |
| 单次接口基准 | 65.096 | 33.547 |
| 数组接口基准 | 68.845 | 35.492 |

NightMonkey 阅读器 AOT 62.73 MiB、暂存板 57.97 MiB；Static Hermes 对应 16.58、15.98 MiB。NightMonkey 文件管理器两次编译 SIGKILL/137，复试编译器 RSS 约 7.92 GiB，无制品；强烈指向资源限制，内核 OOM 日志不可读，不能断言其精确原因。两次已完成 App 编译约 1755/1450 秒；文件管理器尝试约 2556/2483 秒。两者整数/浮点和接口负载各有差异，不能只依据单个计算用例选引擎。

因此 NightMonkey 仍值得保存为静态编译专项研究，尤其是整数计算和 Wasmtime 方向；但实际通用 App 完整性、编译周期及体积目前不足以成为默认产品链路。Static Hermes 也保留为专项选项，不需要立即删除现有成果或继续投入无条件优化。

## 4. Rust/C 与 WASM 的可达性能

六个类型化等价算子实验共 396 个 host + 168 个 browser 记录通过 checksum。示例：向量计算，ms（不含初始化）。

| 类型/后端 | scalar | SIMD |
|---|---:|---:|
| C 原生优化向量基准 | — | 25.67 |
| C WAMR AOT | 101.70 | 27.94 |
| C Wasmtime | 72.21 | 28.44 |
| C 浏览器原生 WASM | 73.15 | 26.24 |
| Rust WAMR AOT | 107.70 | 62.65 |
| Rust Wasmtime | 74.15 | 32.01 |
| Rust 浏览器原生 WASM | 71.58 | 27.88 |

C 优化向量原生与 WASM SIMD 在本次该核接近；不代表所有算子。原生 GCC 14.2 与 WASI Clang 23.1.6 的编译器不同，Rust 1.101 O3 fat LTO；访问模式、内存布局、自动向量化、编译器版本、CPU 都会改变结果。类型化计算不实现同等动态 JS 对象语义。

浏览器直接模块：C 789 B、Rust 777 B（最小 raw wasm 函数，不含运行时/标准库/完整 ABI）；观测线性内存 64 KiB。117 个有效 warm browser 记录。一百万次 host 循环中 JS→WASM 约 17.6/17.8 ms，WASM→JS 约 22.5/21.1 ms；批量 recurrence 约 0.17 ms。这些含载荷和优化差异，不是纯 FFI 延迟。特定整数负载直接 JS 62.26 ms、C/Rust WASM 6.92/6.78 ms；浮点直接 JS 约 17.5 ms、WASM 17.4/17.1 ms。

**工程结论：** 不追求把所有 JS 改成 WASM。把计算密集的稳定热点下沉到 C/Rust、SIMD 与连续缓冲区；UI 控制、事件、动态生态留在已有合适的 JS 层。性能瓶颈更可能来自过于频繁的 host 边界调用及数据搬运，不仅是 VM 运算速度。真实 GPU、冷加载、移动端、P95 帧时间和端到端业务仍要实际验证。

## 5. WASM Runtime Adapter：抽象层不应拖慢热路径

固定 1072 B C/WASM guest、相同校验 oracle，6 种执行路径：Wasmtime direct、wasm_runtime_layer、WAMR AOT/解释器、browser direct、js_wasm_runtime_layer（实验补丁）。每 case 七轮。三份历史真实 App 各 803 batches 重播并计算 FNV-1a，不等于真实 App 渲染。

| 后端 | 10万 host→guest (ms) | 10万 guest→host (ms) | 文件管理器轨迹回放 (ms) |
|---|---:|---:|---:|
| Wasmtime typed direct | 3.082 | 0.377 | 25.139 |
| Wasmtime generic layer | 41.256 | 19.706 | 24.196 |
| WAMR AOT | 7.753 | 3.160 | 31.416 |
| WAMR interpreter | 11.861 | 4.471 | 83.700 |
| Browser direct | 2.370 | 2.700 | 21.535 |
| Browser generic layer（本地修补） | 30.820 | 25.665 | 31.570 |

10 万次逐调用通用层比直接调用明显慢；大量单次数据处理的差异并非同等倍数。WAMR AOT 样例运行库 516160 B、桥接 17368 B，Linux x86_64 共享库，不是 MCU 实际占用。实验 wasm_runtime_layer 0.7.0 / Wasmtime 51.0.2 / WAMR 2.4.6；浏览器 stock layer 发生 current_pages panic、host 拒绝被错误返回 Ok(0)，本地补丁纠正页数、边界和错误传播。此环境中 guest OOB 测试导致浏览器 renderer 崩溃，browser guest OOB 标为未验证，不能宣称六路边界安全已全部通过。

推荐：热路径 Wasmtime typed function、浏览器原生 WebAssembly、WAMR 原生 API，控制低频可复用通用层；按场景批处理，不给每个 widget 建动态 Value 调用。WAMR 目前仅固定 2 imports / 9 exports 原型，不是通用 WasmEngine 实现。实验 browser patch 未获上游批准。线程、安全资源生命周期、完整动态导入、实际 Cavetto guest、各平台产品仍需验收。

### 5.1 动态模块、依赖共享和内存预算（E11、E14）

不是每个 App 都静态内嵌 FFmpeg、图形、数据库等完整公共库；可按实际依赖加载共同的 WASM Module 并复用已编译代码，实例/state/memory 默认按应用或明确资源 owner 隔离。大库不使用时不实例化（需要时再加载）；保留必要的实例生命周期和依赖引用，卸载须检查仍在调用和引用的对象。共享一份下载/编译制品不等于共享一块可写 data/linear memory；不得为节约 RAM 而破坏不可信 App 之间的隔离。

E14 synthetic Node/V8 lazy 编译实验：同编译 module 的独立实例，基线是 caller module 已编译但未实例化。单位 MiB，调用后增量 RSS 中位数：

| 合成依赖 | 1 实例 | 8 实例 |
|---|---:|---:|
| tiny | 0.32 | 0.37 |
| 8 MiB code（4096 未调用函数） | 10.45 | 21.30 |
| 8 MiB reserve（大部分未触碰） | 0.33 | 0.41 |
| 8 MiB active-data | 16.33 | 72.39 |
| reserve 全页主动写后 | 8.34 | 64.39 |

Wasmtime 52.0.1 CLI 相应 tiny/code8/zero8/data8 峰值 RSS 分别 20.27/75.70/20.51/44.28 MiB，含编译临时内存，不和 Node 增量 RSS 直接比较。不是实际 FFmpeg、真实手机或 MCU 的数据，不保证每个运行时相同计账。E11 实测独立 Store 状态不串，释放 A 后 B 可运行；Web 两个 Worker 可独立终止。no_std Cortex-M4 仅 rlib，曾验证 Linux 模块线性内存 cap 2 MiB 时 Reader/Board 80 次通过、Files 失败，4 MiB 三个通过；800 次 Files 线性内存合计 7405568 B。不是整应用真实 RAM。

设计建议：公共只读代码/不可变资源与每 App 数据分开计费；无依赖不加载、可共享编译缓存、禁默认共享可写内存；记录线性内存 declared initial/max、已增长页、运行时栈/heap、编译缓存、host handles、I/O、GPU 等，确保汇总到同一应用配额；内存预算不能只数 WASM 页。

### 5.2 CPU、暂停、内存、线程和资源控制（E15、E16）

各 VM 的控制原语不同，统一 Runtime Control 能力语义，不将不同 Fuel 单位或线程 CPU 案例直接等同于百分比配额。

| 能力 | Wasmtime 原生/Pulley | Wasmi | WAMR 2.4.6 |
|---|---|---|---|
| 纯 guest 指令预算 | Fuel 可计量/耗尽；epoch 可针对纯 guest 执行产生超时 | Fuel 可计量，用可恢复调用分段执行 | Classic/Fast 支持实验 instruction count（每次调用）；AOT 忽略该设置 |
| 暂停/恢复 | 在对应可恢复执行机制/安全点验证；epoch trap 不等于恢复 | 可恢复 fuel continuation 通过 | 经典解释器能暂停；Fast/AOT 的原生暂停能力有明显限制 |
| 内存限制 | 独立 Store/per-memory cap；累计及 shared memory 要另外限制 | 独立 Store/per-memory cap；累计要处理 | 每实例线性页限制；低于初始内存会被实验 API 向上调整 |
| Native host 阻塞 | 不可由普通 guest 预算立即抢占 | 同样需要宿主 I/O 取消 | 50 ms 预算下阻塞 import 约 500 ms 才结束/报告 |
| 线程/栈 | stack 限制、pooling 实验有效；WASI threads 容量未完成 | value stack 限制、线程模块支持需另验 | WASI threads 限 1/2/4/8 workers 成功；AOT 的 operand stack cap 不等于 native stack cap |

E15 WAMR：不同 16/64 pages 限额实例独立；AOT 非共享普通死循环超过外层 watchdog（不能依赖通用 AOT deadline），启用 shared 配置的 AOT 在特定试验约 50 ms终止；Classic 的内部 suspend 占空实验期望 100/50/25%，实际约 98/50/25%，Fast/AOT 没有对应效果。内部 Thread Manager 不是稳定公共 API，不直接采用作通用产品调度。128 KiB 全局 pool 未限制 guest mmap 增长到 4 MiB，说明 allocator pool 不是应用总 RAM cap。

E16 Wasmi/Wasmtime：同一 1M finite increments 可分片恢复；纯 loop Wasmtime epoch 50ms trap、第二 Store 仍可执行。独立 Store 16/64 pages 验证通过；同 Store 里两个 memory 各可达 16 pages，因此每 memory 限制不是整 App 汇总；Wasmtime 一次 shared memory 容量试验绕过原 per-store 限制，需要单独验证/约束。减少未来 growth cap 不会自动释放旧页。不能以 trap/reset 冒充事务回滚。

正式设计：提供应用级聚合预算、合适的 runtime-specific 计量或切片、事件循环协作、可取消的宿主 I/O、明确超时语义。对尚无可靠抢占的 AOT 路径，不承诺与 Wasmtime Fuel/Epoch 相同的可控性；是否采用进程等额外隔离由目标平台和信任模型决定。资源限制是验收能力，不是单独的安全审计证明。

### 5.3 WASM 字节码级控制与统一调试的取舍（E17、E12、E13）

历史共有两条不同的思路。一条是修改 WASM bytecode 做跨运行时控制（计量、检查点和可恢复切片），另一条是工程层 Runtime Control + 各引擎调试功能 + Foxglove/Tracy。两者不应混为一种机制。

E17：6 个执行模式的微型计算均输出 49995007、spent 170013、35 slices；5 个模式独立模块跨调用输出 49995018（WAMR AOT cross 未测）；两个 TS->C/WASM 小算例 browser/Wasmi 的 50/184 slices 与输出匹配，32 MiB 通过、4 MiB 失败。实验依赖单 memory、已知布局和额外 64 KiB 页，非通用可安全处理任意输入的 binary transformer；其他 WASI host 路径的 spent 有差异。全量计量+Asyncify 的浏览器性能为 baseline 8.54×/6.59×耗时，未达到发布性能目标，AOT O3 编译还发生 120s timeout。

E12/E13：C/Rust 开发期合并成一个 WASM 时，真实 LLDB source breakpoint 命中 Rust calc.rs line 9，输入 20/倍增 40/结果 47、返回 C caller 结果 48。独立 C/Rust 模块时，WAMR 和 Wasmtime guest debug 组合未绑定库断点，不能靠工具声明直接认定跨模块调试已完成。Chromium 独立 C WASM 的受限 DWARF/CDP 原型读到正确变量且验证修改后的结果；Wasmtime 单模块暂停读值通过，原生表达式修改未成功，linked module debugger 未完成。上述为小型自有程序测试，不是生产跨语言任意变量编辑能力。开发期可选合并/保留符号作为辅助，但发布时仍应维持清晰的模块 ABI 与独立分发。不要因为 debugger 目前不能跨模块，就让生产架构强制单体化。

**结论：** 通用全量 AOP 式 bytecode instrumentation 不作为 release 默认机制。开发者可以按需开启、保留必要调试映射、检查点；优先已有 VM 支持与应用层可移植 debug providers；确实需要时才在局部或开发产物使用 bytecode instrumentation，移除后仍保持 ABI 和业务语义。后续 Tracy/Foxglove/CLI 采用统一调试上层，不能用 profiler 替代源码调试。

### 5.4 XIP、AOT、嵌入式与低资源实际边界（E11、E15、E16）

WAMR --xip x86_64 AOT 456 B 小计算执行通过；Cortex-M4 756 B AOT 与 no_std loader 仅交叉编译，未在 Flash 上真实 XIP。E15 的 Linux 直接 file-backed RX mapping 失败；不能把实验中其他映射方式的诊断当作生产可执行内存布局方案。E16 Wasmtime native/Pulley 的可信内部序列化产物从文件映射执行，观察到 clean mapping（native r-xp、Pulley r--p），这是 OS page cache/file mapping，不是 MCU Flash XIP，也不等于零物理 RAM。目标架构重定位、Flash/PSRAM、权限、带宽、资源配置均要硬件验证。

嵌入式 profile 优先 WAMR AOT + 低资源 QuickJS-ng、可移植 C/Rust 模块；Classic/Fast interpreter 或 Wasmi 作为需要无 JIT/更明确资源控制时的候选，不强行带上所有引擎。每个硬件目标单独验收 RAM 峰值、栈、外部内存与 IO、真实 display/DMA、能源/启动和载入，未测量的硬件不填入通过矩阵。

### 5.5 Web 运行时隔离与双层解释（E18、E12）

E18 40 次测量在 Chromium、Wasmi 和 WAMR classic/fast nested WASM 路径上运行相同 TS→C→WASM 产物；Worker 独立 state、拒绝缺失 import、逐实例 host capability 决策与撤销、memory maximum、终止一个 Worker 后另一个继续的原型通过，位置数据是模拟值，不是传感器。初期 WAMR Web 释放时报 munmap 错，后续 E12 修正移植后 66 次双轮记录无该错误，其中主配对 36/36 正确；仍未验证长期复用实例增长与安全性。测试浏览器关闭 OS sandbox，仅用于本地实验，因此本结果不能作生产安全认证。此前 Wasmi + QuickJS 双层解释明显慢于直接原生 JS，未成为默认高性能方案。Web 默认浏览器原生 WASM 的理由就是避免不必要的第二层解释；遇到特殊隔离、资源计量、调试需求才评估额外 guest VM 的收益。


## 6. 统一开发调试架构

### 6.1 设计目标

用户要的是软件架构本身提供统一开发调试能力：六端可以使用同一开发入口观察实际参数、状态、事件、运行位置，进行受控修改、协作暂停和恢复，并服务 Agent；而非要求开发者掌握每个平台 OS debugger。开发体验优先；正式发行是否保留诊断能力由开发者和产品场景决定。

```text
开发者 / Agent -> 唯一 cavetto-dev CLI
                         |
                  Runtime Control
      ControlTarget / HostDriver / InspectorRegistry
                         |
       渲染        存储        网络        Worker / VM
                         |
       可选 Foxglove（只读观测） / Tracy（性能时间线）
```

Foxglove 与 Tracy 互补，不替代已有控制契约。实际 Round 4 两个适配器运行在 CLI 侧，未改宿主；将来如有模块内部观测需求，应在既有 Provider 和性能测点扩展，仍只经 Runtime Control 控制状态。

- Foxglove：结构化通道、状态/事件、可视化。当前 CLI 实装只读、loopback、六类选定指标；人类若使用 GUI 可另开 viewer，Agent 无须接入 Foxglove CLI 或协议。
- Tracy：时间线、区间、性能分析。当前实装是真实 CLI RPC 往返，不是宿主内部函数、GPU 或 WASM 内部栈；需要时在已确定的真实热路径增加可选 hooks。
- 模块状态：复用 InspectorRegistry、Provider schema 和现有 state.list/read/edit。仅注册明确可见、可编辑的类型化字段，确保线程 owner、revision、生命周期及校验；不把能力声明当作真实已注册 Provider。
- 断点：原生 VM 源码级 debugger 与跨语言协作 checkpoint 是两种能力。后者可以在明确安全边界挂起/继续/单步一项工作，不能冒充任意源码行断点。Web Worker 不阻塞 Web 主事件循环或控制通道。
- 内测：现有 authenticated Runtime Control / cavetto-dev-mcp 已有身份、角色、租约契约。限定授权的测试设备、正式的身份与最小权限、短会话、审计和敏感字段处理；默认远程只读，未经批准不修改参数。Foxglove/Tracy 不开独立公开控制端口。当前未部署或验证真实 WAN 连接。

### 6.2 四次实验及真实证据

| 轮次 | 实际结果 | 边界 |
|---|---|---|
| R1：SDK 原型 | Foxglove 0.34.0、Tracy 0.15.1；最终 20/20；Rust/C++/浏览器 JS/真实 C/WASM checkpoint；实际按钮控制；受控 loopback WSS | 404 行原型/fixture；未测真实宿主或公网；非任意源码断点 |
| R2：现有控制契约 | 原 cavetto-control 9/9；3 套×3 后端×803 = 7227 guest 帧哈希；63/63 控制 fixture；296 host-call zones | 真实 WASM guest，但并非真实 HostDriver/App；可编辑参数来自 fixture |
| R3：真实宿主 | Linux native + Web 8 SpiderMonkey WASI Workers，Reader→Board→Files，实际 Rune CPU、磁盘/OPFS、Web 本地网络回声 | 原生暂停/单步是真实；Web 暂停不支持；线上未验证 |
| R4：CLI 统一 | 31/31 真实宿主预期检查；双宿主各 8/8 module observation、14/14 业务批次，Foxglove 60 实际消息，Tracy 真实 capture，SDK on/off 单测 | 含预期负向用例；未修改宿主；不代表全部调试能力已经支持 |

R3/R4 使用相同真实 CI 宿主。R4 独立核验真实磁盘及 OPFS 单条 193 bytes，SHA-256：
`568220dc3deb9ba8a0ee44fcbd6a47abee793518dba50ca2d822718f9362d30b`。
R3 Web 页面错误 0，刷新后 8 个 Worker 重建、文件仍存。R3 实际 Web 本地回声与 gateway 策略检查通过；Linux 实际网络请求、跨公网调试、外部网络性能未验证。

| 真实能力 | Linux | Web |
|---|---|---|
| 真实 Reader/Board/Files 场景运行 | 通过 | 通过 |
| Rune CPU 绘制及输入 | 通过 | 通过 |
| 本地磁盘 / OPFS 实际内容校验 | 通过 | 通过 |
| 实际网络请求 | 未验证 | R3 本地回声通过 |
| Worker 生命周期 | 未专项验证 | 8 Workers，刷新后重建 |
| Inspector catalog | 1 个 runtime_host 元数据模块 | 0 模块 |
| 真实业务 Provider 可编辑 | state.list 为空，未通过验收 | 同左 |
| 原生源码暂停 / 单步 / 继续 | bootstrap.js line 12→13→continue 通过 | unsupported |
| 任意源码断点设置 | 未实际验证 | 不支持当前源级调试 |
| 接入 Foxglove 观测 | 6 topics / 30 消息 | 同左 |
| Tracy CLI 往返 capture | 11.667 ms zone | 201.220 ms zone |
| 真实宿主函数/GPU/guest 内部 profiling | 未验证 | 未验证 |
| 线上内测调试 | 未验证 | 未验证 |

R4 的真实业务批次 host elapsed 单次 Linux 696.463 ms、Web 1809.659 ms；只说明流程执行完成，不能比较引擎速度。R3 代理 Tracy 37 个实际 RPC zones 平均 54.009 ms，范围 0.516–288.382 ms，包含 UI settling，不是插桩开销。

### 6.3 Agent 单一 CLI 的落地

直接扩充 L5 cavetto-dev-cli，保留原有 batch/test/debug/inspect/state/trace/perf 等命令体系，不重写已经存在的功能。R4 所有 Agent 控制使用重建真实 CLI；独立浏览器与文件检查只用作验真。

已试验命令（授权开发目标 ready file 设定后）：

```sh
cavetto-dev --ready-file <ready> acquire --ttl-secs 120
cavetto-dev --ready-file <ready> batch --file batch-business.json
cavetto-dev --ready-file <ready> inspect stream --foxglove-port 8765 --samples 5
cavetto-dev --ready-file <ready> perf capture --file batch-modules.json --out capture.tracy --seconds 4
cavetto-dev --ready-file <ready> debug pause
```

串联测试用现有 operation.batch，保留每项结构化 receipt、顺序、fail-fast 或 continue 语义。修复原 CLI 顶层 ok=true 但 data.allOk=false 时仍返回 0 的问题；失败批次和 unsupported 返回 2，成功 0，本地执行错误 1，json/compact 将本地执行错误结构化（stderr 仍保留）。Clap 参数解析错误尚未结构化，不将错误吞掉或仅凭进程启动成功验收。

Tracy CLI 在内部调用固定同目录配套 capture/export 工具；Agent 无须直接接触它们。生成 .tracy、CSV 和 JSON，原 host batch 提供逐步 receipt；未打包完整开发者 OS 配套二进制。Foxglove 不绕路代理 Agent 的直接控制请求，仅输出选定只读指标；不传原始 App 内容、凭证、文件路径。

### 6.4 实现代码量与合并边界

Round 4 实际 patch：`cavetto-dev-integrations.patch` 已对固定上游快照验证可应用。

| 文件 | 新增 | 删除 |
|---|---:|---:|
| integrations.rs（含两项测试） | 318 | 0 |
| main.rs（含两项测试） | 64 | 10 |
| Cargo.toml | 8 | 0 |
| 源码/配置合计 | 390 | 10 |
| README（另计） | 18 | 0 |

净增源码/配置 380 行，宿主改动 0 行。29/29 SDK enabled 单元测试，27/27 disabled 单元测试，六项本地负向/feature check 通过。默认 feature 空，optional Foxglove 0.34.0、tracy-client 0.19.1、CSV 在禁用时不出现在依赖树。真实 SDK 二进制由隔离源码工作区构建（111 个源文件 Git blob 验证），不是 shell mock。Tracy Rust SDK 内嵌 0.15.0，与测试 capture/export 0.15.1 配套。

仍缺主仓库完整 Cargo.lock 解析/更新、完整 architecture audit（环境缺 tree_sitter）、全部开发者 OS 工具制品打包。隔离工作区缩减 member，因 TLS 失败排除未启用的 Linux Secret Service Git 依赖；这些隔离修补不是主仓库接入内容，不应合并。不要将本 patch 误当作完整宿主调试改造，也不要将 380 行当作剩余全平台工作量。

## 7. 开发、内测与正式发行

开发时优先易用性：可接受额外观测成本，但界面仍应可用、观测有界、长会话不无限累积完整快照。R2 原 InspectorRegistry 10000 次 module 更新、history 256 个记录、旧 generation/teardown handle 被拒绝，属于原注册器实验，不是主产品 RSS 保证。

建议明确构建策略而非强制一刀切：

| 能力 | 开发构建 | 内测可选构建 | 正式发行按需求 |
|---|---|---|---|
| 基础产品错误诊断 | 保留 | 保留 | 按产品需求保留 |
| Runtime 开发控制 | 开启 | 显式授权可选 | 可编译期裁剪 |
| Foxglove | 可选 | 可选只读 | CLI 工具侧可独立存在，产品默认不新增依赖 |
| Tracy | 按需 | 性能测试按需 | 可编译期裁剪 |
| Provider、检查点和源码暂停 | 按能力 | 限定权限 | 不需要时裁剪 |
| 线上连接 | 授权开发目标 | 限定内测范围 | 不默认开启 |

运行时开关与编译期移除不同。关闭 listener 不自动删掉 SDK、控制代码、符号、调用点；开发版 `--release` 优化不等于生产产品。R1 standalone 同优化构建与 Web fixtures 已验证裁剪；R4 CLI feature off 已验证可选依赖不进入依赖树；R3 实际 Linux bundled product `--check` 成功、实际窗口与截图、无自身 TCP listening socket，指定 debug 标记未见，但 state.edit 仍存在一个字符串。原生 dev 288963040 B / bundled product 108568976 B 为不同构建集合，不能把体积差归因于调试。Web 开发 bridge 还含调试层；其 release benchmark 不是打包产品。Web 开关 listener 三次中位分别 on 1910.33/off 2248.97 ms，分布重叠，不能据此宣称调试零开销或开启提速。

**六端实际发行状态（仅针对本轮）**

| 端 | 本次真实运行/调试 | 完全裁剪/真实 release |
|---|---|---|
| Linux | 已完成真实宿主 R3/R4 关键流程 | 真实 bundled product 启动与部分 marker 核验，非完全证明 |
| Web | Chromium 实际宿主、WASI Worker 及 OPFS | 开发桥验证；正常 release 产品未验收 |
| Windows | 未运行真实宿主 | 仅 PE benchmark 静态扫描；产品 CI 失败 |
| macOS | 未验证 | 相应 CI 失败 |
| Android | 未验证 | 相应 CI 失败 |
| iOS | 未验证 | 相应 CI 失败 |
| 嵌入式附加 profile | Linux x86_64 WAMR guest 实验 | 真实硬件未验证 |

正式验收看实际打包产品、依赖树和产物（符号/调用点/JS bundle/服务是否存在）、关闭后正常业务行为，以及同构建条件的 frame time、CPU、RSS、大小 A/B。区分用户明确需要保留的基础诊断；不要求任何正式产品永远禁止调试。

## 8. 后续实现范围和验收顺序

以下是将已认可方向落地所需的缺口，不新增与当前目标无关的功能。

1. **先收敛 CLI patch。** 以原 Round 4 实验补丁为输入，在完整固定源码工作区构建 enabled/disabled、更新真实 lockfile、执行正常架构 gate，再合并。复用原测试和实际宿主批次；稳定退出码、JSON、可选依赖。禁止将实验 isolation diffs 合入主仓库。先完成这一独立、低风险、已有真实证据的部分。
2. **实际宿主模块调试。** 扩展现有 InspectorRegistry/Provider，在渲染、存储、网络、Worker 中注册必要的明确状态、参数和安全检查点；在真实 HostDriver 验证修改后业务结果与暂停/继续。Web 协作暂停不能冒充原生任意源码断点；新增引擎可声明能力但必须实际验证。跨语言仅共享调试语义，不保证每种 VM 可读任意源码作用域。
3. **运行时接入。** 用统一 Cavetto ABI/Host API 执行真实 Reader/Board/Files，不再只重放 C 轨迹。原生平台统一接入 WAMR AOT（iOS 使用 XIP），Web 使用浏览器原生 WASM；JS/TS 继续作为主要应用语言，当前由 SpiderMonkey 执行。三款目标 App 按既定迁移范围逐步转为 Rust/WASM，完整接入真实平台 API、Capability Gateway、Scene、Motion 与 Rune。验证授权、异常、取消、模块依赖、实例隔离、资源汇总和真实 I/O；同步测量启动、帧时间、RSS、包体和兼容性。不得因某目标平台的 AOT 能力缺失而静默切换另一套 Runtime；需要例外时须显式登记 profile 和验收证据。
4. **实际六端发行验证。** Windows/macOS/Linux/Android/iOS/Web 分别跑完整产品的 Build、Run、Render、存储与网络、Worker/任务生命周期和同配置 release A/B。嵌入式作为额外目标单列。仅对明确授权的线上内测环境验证远程会话，公网未测不计为远程通过。

退出标准：统一入口能准确报告模块能力、成功/失败及真实证据；各已发布 profile 达到对应目标的功能、兼容性和资源要求；开发/内测/精简发行三种需求按开发者配置成立。未通过项单独列明，不为统一而维护重复协议或无限做微基准。

### 8.1 平台专用模块系统实施批次（用户认可，依赖原 §8 的实际产品验收）

以 §2.7–2.8 为模块子系统入口，按根 AGENTS.md 的批量实现、风险驱动验证组织三个内聚批次；与原 §8 中已有 CLI/调试收敛工作共用交付与证据，**不**新增平行任务清单、重复控制面或将历史待办强行放进本次开发。以下为后续实施计划，不代表已实施或已改变交付队列状态。

| 批次 | 解决的问题与工作内容 | 实际完成标准 |
|---|---|---|
| 1. 模块契约与加载 | 检查现有 Manifest/Feature/Exchange/Execution 的扩展点，版本化模块描述和接口标识；在现有 Core 依赖解析、签名、代次和 Gateway 下接入一个可选 runtime adapter，加载通用/平台专用业务模块与目标宿主内置原生 API；保护内置注册身份，业务模块处理显式依赖替换、缺失、冲突、循环、按需加载/卸载，原生 API 只允许固定制品按需实例化；验证授权撤销、模块级权限使用归因（非逐模块授权）与汇总资源 | 一个真实 Cavetto 应用实际调用两个独立 WASM 模块；按不同接口版本互调并证明错误拒绝、旧代次失效与现有 Collect/Save、SDK 安装升级行为不回归；先 Linux，另在实际目标宿主验证平台专用路径；覆盖同名伪装、外部签名包冒充、缺失/不匹配接口、安装/替换/卸载/调试请求均无法改变内置表且不触发下载，正常应用依赖和授权调用不受影响；验证多个模块仍共享 App 授权且实际来源可识别，独立主体的授权不得自动继承，异步/未知来源如实呈现；未测平台不得填通过 |
| 2. 原生接口生成与宿主接入 | 用 E26 的真实 SDK 声明、WIT、wit-bindgen/wasm-tools 及必要平台生成器开展真实六端独立接口；扩展第一个实际使用的资源/结构体/错误/异步回调类型和句柄所有权，生成结果固定内置目标宿主，接入现有 Provider 与 CLI 的生成/诊断而非动态注册；按需求复用已有剪贴板/通知/文件等能力，不另造平行服务 | Windows、Linux、macOS、Android、iOS、Web 分别在真实 Cavetto Host 运行各自内置的独有接口与必要通用依赖；从干净发行制品开始，不连接模块下载服务也能解析内置接口（Web 同发行资源正常加载除外），升级只能经宿主发行；实际 API、输入/输出及权限/版本/线程/取消/释放验证；记录原生签名提取、可投影/待标注、生成成功、编译、运行、手写量分别的覆盖率，区分 SDK、平台/模拟器和物理设备；不允许用统一假数据代替各端能力 |
| 3. 完整 App、性能与发行 | 选实际 Reader / Board / Files 的业务能力逐步接入 Scene、Rune、Motion 及现有数据/网络/Worker 边界；按目标 profile 对照已有工作路径、类型化热路径、跨模块/跨 runtime/Worker、批量 buffer；共用现有统一调试，实测状态/参数、安全暂停/恢复、许可的远程内测；按开发者配置可保留或裁剪 Foxglove/Tracy 及调试构建；测量必要权限归因和可选详细追踪的额外成本，不要求实现后续性能图形界面 | 三完整真实 App 功能及持久化/重启/更新/卸载、真实输入和渲染通过，保持现有用户行为；记录启动、帧时间分布、调用延迟、资源/内存峰值、包体和长期稳定性，按同环境同业务基线判定回归，性能目标在首轮真实基线后确认；调试版、内测版、精简发行分别验证结构化 CLI/evidence、权限与实际裁剪或保留效果；六端 Build/Run/Render/发行不以模拟器、实验 lab 或预计算代替，iOS 真机与发行审查、嵌入式物理硬件单列 |

首个实现以最小真实功能闭环为目标。不同平台使用相同的模块生命周期/授权/证据语义，但不要求相同的 native 功能；不要求六个平台全部完成才能给某个平台提供经过验收的独有能力。优先复用现有代码，若当前契约确实不支持通用接口才在其归属处扩展；只把经过真实消费者验证的共性提取为共享抽象。各批次开工前固定当时目标基线并运行 architecture plan/audit，按 `docs/architecture-policy.json`、实际调用关系及对应规范联检；成形后集中运行受影响 Rust/SDK/真实宿主测试、文档生成检查与独立合入门禁。失败或未测明确记录，不将 C 绑定生成、独立六端探针、交叉编译、Mock、JS 调用结果或组件兼容单项测试计为产品通过。现有 SpiderMonkey/Solid 2 与 Scene/Rune/Motion 默认实现保留，直到实际迁移有收益且正式验收。

### 8.2 原生 WASM 生产执行后端最终决策：WAMR AOT / iOS AOT XIP（2026-12-31）

**决策状态：用户已确认最终选型。** 原生平台的 WASM 生产执行后端统一采用 WAMR，默认执行模式为 AOT；iOS 使用 WAMR AOT XIP。该决策取代本研究早期“桌面 Wasmtime、低资源平台 WAMR”的并列生产 profile 建议。Web 不采用嵌套 WAMR，继续由浏览器原生 WebAssembly 执行。

#### 选型边界

#### 主要语言与多语言扩展方向

**JS/TS 是主要语言，不是唯一允许的语言。** Cavetto 的主要应用开发体验、UI 生态和默认示例仍以 JavaScript/TypeScript 为中心；这不意味着所有业务代码都必须由 JS 执行，也不意味着 SpiderMonkey 永久垄断应用执行入口。

- **JavaScript / TypeScript：主要语言。** 保持现有 JS/TS、Solid 2 与宿主集成路径；SpiderMonkey 是当前 JS 引擎实现。未来是否增加其他 JS 引擎，属于独立选型，不影响本次 WAMR 决策。
- **Rust / C / Go：优先评估编译为 WASM。** 通过对应工具链生成规范 WASM，再由各原生平台的 WAMR AOT 执行；Web 由浏览器原生 WASM 执行。按语言和工具链核验 WASI/Host ABI、标准库、线程、异步、FFI、调试符号、包体及性能，不假设三种语言的 WASM 产物具有相同能力。
- **Python / Lua：作为后续语言运行时适配方向。** WAMR 本身不会直接执行 `.py` 或 `.lua` 源码/字节码。需要分别验证把对应解释器/VM 编译为 WASM Guest、或通过明确的语言 Runtime Adapter 接入的可行性；重点检查解释器体积、启动时间、内存、标准库、原生扩展、异步与调试能力。未验证前不宣称原生支持。
- **统一宿主契约，不强行统一语言语义。** 各语言通过版本化 Guest ABI/WIT 绑定访问 Lifecycle、Event、Scene、Motion、Storage、Network、Files 和 Diagnostics；权限主体、代次、资源预算及取消语义由 Cavetto 统一管理。语言级对象模型、GC、异常、模块系统和包管理仍由各自语言运行时负责。
- **逐语言、逐平台增量启用。** 先以 Rust/WASM 完成三款既定真实 App 的迁移闭环，再以真实应用和生态需求评估 C、Go、Python、Lua；每种语言均需独立建立兼容性、性能、内存、安全、调试和发行证据。不为“支持语言数量”预先引入多个常驻 Runtime。


- **WAMR 只负责 WASM 执行。** 它不是 JavaScript、Python 或 Lua 源码解释器。JS/TS 仍是主要开发语言，当前 JS 执行由 SpiderMonkey 承担；其他语言可经各自工具链或语言运行时适配后接入统一 Guest ABI。
- **原生平台统一 WAMR AOT。** Windows、Linux、macOS、Android、iOS 按目标 OS、CPU、ABI、WAMR 版本分别构建 AOT；AOT 是目标专用派生产物，不是可跨平台分发的 WASM 源文件。
- **iOS 采用 AOT XIP。** XIP AOT 随宿主签名发行包嵌入 Mach-O 只读段（当前实验使用 `__TEXT,__cavetto`），运行时通过 WAMR XIP 加载。iOS 不使用 JIT，不在 App 运行过程中生成可执行机器码。
- **Web 使用浏览器原生 WASM。** 共享 Guest ABI、接口描述、模块语义和一致性测试，不为追求“统一 Runtime”而再嵌套一个 WAMR 实例。
- **WAMR Interpreter 不是默认生产路径。** 只有某个明确目标无法采用 AOT，且有独立兼容、安全与性能证据时，才允许登记例外 profile；不能静默回退。
- **wasm2c 退出生产双轨。** 保留既有基准、原始数据和诊断能力，不再维护为与 WAMR 并列的产品执行后端。Wasmtime / Wasmi 可以继续用于独立研究、工具或特定实验，不再作为 Cavetto 原生业务 WASM 的另一套默认生产 Runtime。
- **模块与权限边界不变。** 每个 App Instance 独立拥有可变 Linear Memory、执行环境、任务和资源预算。可复用不可变 Module 代码不等于共享应用状态；所有宿主能力仍经现有 Capability Gateway，不能因模块导入而取得权限。

#### 现有真机证据及限制

2026-12-31 上传的 iPhone 实测记录显示，设备标记为 iPhone15,2 / iOS 16.2，`simulator=0`；WAMR AOT XIP 三个工作负载的热身后中位数为：

| Guest workload | WAMR AOT XIP |
|---|---:|
| feed-reader | 4.236 ms |
| staging-board | 2.662 ms |
| file-manager | 3.912 ms |

每个执行模式均完成 131/131 回放记录，输出匹配；测试为 8 轮，首轮不计入中位数。此次 WAMR 比 wasm2c 慢约 19%–26%，选型不是因为 WAMR 在该基准中最快，而是接受这部分差距，换取统一、可维护的 WASM Runtime 与 AOT 执行模型。

**不得超出证据作结论：**
- 测试说明是 Guest Scene/Rune application replay，不是 GPU 帧渲染；不能据此宣称端到端 UI 帧率通过。
- Peak RSS 是整个进程的高水位，不是 WAMR 独占内存；两种方案的资源占用尚不能据此做等价结论。
- 测试数据记录 iOS 16.2，但当前实验构建脚本声明的 Deployment Target / Mach-O minimum OS 为 iOS 17.0。该份实测记录与待交付 IPA 的构建身份、最低版本尚未形成完整可追溯链，不能直接作为 iOS 16.2 IPA 安装兼容性证明。
- 三个名称代表三个真实应用工作负载回放；当前 C 测试 Harness 仍通过固定 Guest WASM 执行回放，不等于三款独立生产 App 已迁移成独立 Rust/WASM 应用。
- 这组实测不证明六端 WAMR AOT 接入、完整宿主权限、资源隔离、GPU 绘制或 App Store 发行合规已经完成。

#### 实施计划与退出门槛

按现有 Cavetto 架构、任务台账和批量交付流程推进；不新增平行任务总表，不在本研究 PR 中直接改产品实现。

| 阶段 | 工作 | 退出标准 |
|---|---|---|
| **P0 · 固定基线与证据链** | 固定 WAMR 与 wamrc 版本（以当前实验 WAMR 2.4.6 为初始基线）；保存源码提交、工具链、编译参数、目标 triple、WASM/AOT/Mach-O/IPA SHA256。核对 iOS Deployment Target、Mach-O minos、Info.plist MinimumOSVersion 和实测 IPA 身份。 | 同一构建 SHA 可追溯到源 WASM、AOT、签名包和实机报告；iOS 16.2 安装/执行结论以实际对应产物为准，矛盾未消除前标记未验证。 |
| **P1 · WAMR 适配层** | 在 L4 建立专用 WAMR adapter（新建 crate 前先核查现有适配器归属及架构策略）；封装 Runtime 生命周期、Module/AOT/XIP 加载、Instance/ExecEnv、函数调用、Trap、异常、销毁与诊断。WAMR C API 和 unsafe 仅留在适配边界。 | L3/Core/App 只依赖 Cavetto 自有契约；能真实创建、调用、取消、销毁 Guest；初始化失败和异常可恢复，不污染其他 App。 |
| **P2 · 统一 Guest ABI** | 核对并复用现有 Manifest、Execution、Capability Gateway、Scene、Motion、Host Provider 和 WIT 设计；定义稳定版本化 imports/exports、生命周期、事件、批量 Scene、Storage/Network/Files、诊断、时间/随机数和异步任务。WIT 可作为接口描述与绑定生成来源，但不把 Component Model 支持假设为 WAMR 已具备。 | 至少一个真实 Cavetto Guest 通过统一 ABI 调用宿主能力；版本不匹配、缺失导入、非法参数、撤权和旧代次调用均明确失败；热路径批量化并测量边界开销。 |
| **P3 · AOT 构建与发行** | 将规范 WASM 作为可校验、可重建源产物；CI 使用固定 wamrc 为各原生目标生成 AOT。iOS 生成 XIP 并嵌入签名宿主 Mach-O；其他原生目标按各自加载方式随可信宿主发行。产物 Manifest 记录 Guest ABI、WAMR ABI、目标架构、优化/安全选项与摘要。 | 干净构建可重复生成目标 AOT；拒绝错架构、错版本、摘要不符及未授权产物；iOS 签名后 XIP 段仍完整且可在真机加载运行。动态下发原生机器码不是默认能力，须另行评估平台规则。 |
| **P4 · 资源、安全与性能** | 实测 Runtime 初始化、Module 加载、Instance 创建、Guest 执行、Host Boundary、Scene Commit、Motion、Rune 绘制。按 App 统计 Linear Memory、栈、ExecEnv、Host 分配、任务及聚合 RSS/Physical Footprint；验证 OOM、越界、trap、死循环、超时取消、线程退出、并发和实例回收。 | 资源预算能够对每个 App 聚合并强制执行；一个 Guest 失败不影响其他 Guest；真实边界检查与终止机制通过负向测试。AOT 不假定可使用 Interpreter 专属的 Instruction Metering；必须验证实际可用的中断/取消机制。 |
| **P5 · 三款完整 App 与六端产品验收** | 将 Feed Reader、Staging Board、File Manager 的完整业务逻辑迁移至 Rust/WASM，消除这三款目标 App 对 JS 执行业务逻辑的依赖；接入统一 ABI、Capability Gateway、Scene、Motion、Rune、数据持久化和真实平台 I/O。Web 端以浏览器原生 WASM 运行相同 Guest 契约。 | 六端分别检查 Build、Run、真实输入、Scene Commit、Motion、Rune Render、存储/网络、应用重载与恢复；记录 P50/P95/P99、CPU、每 App 内存、进程内存、包体、冷/热启动和长稳。模拟器、Web Preview、CI 交叉编译不能替代物理设备证据。 |

#### 统一验收矩阵

| 维度 | 必须有的证据 |
|---|---|
| 执行正确性 | 三款完整 App 的原有功能行为、状态和输出一致；正反例、失败恢复与旧代次失效通过 |
| 宿主调用 | 真实用户输入 → WAMR Guest → 类型化 Host API → Capability Gateway → Scene 原子提交 |
| 绘制链路 | Scene → Motion → Rune Host 实际绘制；记录帧时间分布，不用回放耗时代替 GPU 指标 |
| 隔离与安全 | App 独立实例/内存/任务/权限；越界、OOM、超时、trap、撤权、并行和销毁负向测试 |
| 资源 | 分离 Runtime、Module、Instance、Linear Memory、ExecEnv、Host 与进程统计；报告冷/热及峰值 |
| 发行 | 固定 WAMR/wamrc、目标 AOT、完整性摘要；iOS 签名 Mach-O XIP 和最低系统版本真机验收 |
| 平台 | Windows、Linux、macOS、Android、iOS、Web 逐端记录 Build / Run / Render；未测项保持未验证 |
| 可维护性 | wasm2c 不再是生产并列路径；不引入第二套 Scene、权限、生命周期、调试或安装控制面 |

本决策只确定 WASM 执行后端，不改变 JS/TS 作为主要开发语言的定位；当前 SpiderMonkey 是 JS 执行实现而非唯一语言运行时，未来可按统一 ABI 增加其他语言支持。应用安装信任、平台原生 API 内置且不可独立替换的既有约束，以及原产品任务状态均不因本决策改变。各阶段开工前按根 AGENTS.md 固定目标基线并运行 architecture plan/audit；交付前完成受影响的 Rust、ABI、真实 Host、文档生成和独立复核门禁。研究文件和本 PR 的记录本身不构成产品验收或合入许可。


## 9. 其他关联技术选型

### 9.1 Rune × PocketJS 图形后端、低端设备与显示一致性（E19）

原生渲染 backend 不应为了 WASM 化而重复实现。保持 Rune 负责布局、字形、绘制顺序与图层、Cavetto Motion 负责动画时间线；优先现有 CPU/GPU renderer，当底层缺失能力时在宿主做完整图层软件合成，PocketJS 仅作为可选呈现/backend 适配。Rune GPU device/queue 并不可以原样换成任意 PocketJS 图形设备，真正跨后端资源共享和零复制未验证。抽象边界应在现有绘制记录/图层/资源，不在底层硬件指令的假等价。

独立 Rune Runtime（**不是完整 Cavetto App**）真实像素实验：16 个静态场景+两组 31 帧动画，共 78 帧、1,397,760 像素。Rune CPU 强制降级相对于软件 Vulkan 参考 285265 超差像素（8-bit 通道差 >2），软件补足变换、离屏与模糊后为 0，最大差 2；Pocket CPU、GLES2、wgpu 各自输出相同 RGBA8 整帧逐字节一致。RGB565 量化回 8 bit 124534 超差像素、最大差 7；不同颜色精度、硬件色域与刷新不能保证完全一致。测试合成分辨率 160×112，GPU 为软件 Vulkan/GLES；动画内容正确不代表达到 60fps。软件 Raster、EGL GLES2、桌面软件 wgpu 实际回读通过；DRM/fbdev 内存输出、HPM6880/ArtInChip 模拟执行器、SiFli 记录器和 ESP32-P4 回退分别仅相应级别验证，PSP/Vita/3DS 为源码评估。完整 GPU、MCU、实体显示、输入命中、Cavetto Motion 和端到端性能仍需要真实宿主验收。

工程建议：保留原始变换矩阵和滤镜参数，GPU 及软件路径共用 scene 语义、截图/窗口复用同一图层处理，像素/颜色差、正确背景与边界、低端帧预算均验收。硬件驱动必须原生实现，WASM 可以负责便携合成算法而非直接控制原生 GPU。GPUI/其他呈现后端的跨设备接口继续作为独立架构研究，不能在此宣称已替换上游。

### 9.2 Hyperdrive × Unstorage × Cavetto 存储（E20）

- 独立实验已复用 Cavetto 原始 Local/Rust、WebDAV provider 或 Unstorage S3 接入测试服务；原版 Hyperdrive/Hypercore 无源码改动。Chromium 通过实际 OPFS 和强制 IndexedDB fallback、重载后版本/hash、Native↔Web Noise/签名二进制复制。没有完整六端 App Gateway 接入、没有 Hyperswarm/DHT 端到端验证。
- 113 行 JournalDB 提供 KV、有序范围、快照与原子批次日志，依赖 hypercore-storage 私有状态；删除中间日志可静默恢复到旧前缀，不能作为生产内核。保留本地原版 RocksDB 快路径；Unstorage 仅用来复用 Cavetto 远端存储 Provider 做不可变备份/对象传输。Web 采用有序事务型 DB，统一业务对象、版本语义和存储契约，而非把整个 RocksDB 和本机文件系统强塞进浏览器 WASM。
- 冷备份对关闭后的数据库分片与 manifest，Local/WebDAV/S3 三种路径恢复到原版 RocksDB 后历史校验通过；并非正在运行时备份、远端并发一致性或生产跨设备写入。S3rver/Garage 没有落实测试中的条件写，两次竞争 PUT 均成功，precheck 不能代替 CAS/锁；作为生产在线写路径确有阻塞，不标为通过。条件写/原子提交、可信 head、密钥、回收、故障恢复与生命周期另验。
- 8 MiB 随机文件单字节变更：默认整文件新增 8 MiB；固定 64 KiB 去重在同位置改动新增约 65 KiB，头插导致错位又新增约 8 MiB；Rabin+dedup 示例两种改变各约 678 KiB。具体文件类型与分块决定结果。并非真实云端性能/所有二进制格式的版本化效率。
- R3/R4 通过的 Linux 磁盘/Web OPFS 真实业务一致性，和 E20 独立分布式存储测试分开计证据。仍复用既有能力网关和 System/App/Home 权限边界，不因库支持 provider 便绕开 Cavetto。


### 9.3 Gecko WASM 可选网页 Provider：原生 Wasmtime、Rune 纹理共享与普通浏览器对照（E21–E23）

**选型结论（2026-12-29 用户认可）：** 保留 Gecko WASM 作为可选网页内容 Provider 的研究方向，不作为默认浏览器、Cavetto GUI、应用 JS 引擎或低资源嵌入式运行时。优先用于富文本、文档、阅读器等内容型场景；普通网页、复杂 Web App、WebGL/媒体及真实网站兼容性须另行验收。此处是研究结论，不是新增已交付能力，不改变既有运行时、Scene、Rune、Capability Gateway 或六端任务状态。Web 端宿主实验和本地原生宿主实验不能合并为同一性能结果。

**实际接入证据：**

- E21：原始 HeyPuter Firefox/Gecko WASM 153.0a1 在 Chromium 的原 Emscripten glue 中真实运行；软件模式 20/22 兼容探针、GPU compositor 19/22；WebGL1/2 未通过，GPU 模式 WAAPI 完成超时；WebGPU/部分 Web API 缺失。Rune 接收真实 PNG 并重绘，但该路径不是共享 GPU 纹理，也不是完整三个 Cavetto App。普通 WASI 直接链接失败（473 imports 中多数为 Emscripten env）；不据此断言自定义原生 ABI 不可能。
- E22：原版、不修改的 Gecko WASM 在 Linux x86_64 原生 Wasmtime 52.0.1 中实际运行，修补仅在独立宿主；无 Chromium、浏览器或 WebView 进程。Rune 固定 pin `dbc123fea7ed079d32b496bfdcfea5623bf8735a`；实际 Gecko WebRender 的 EGL/GLES FBO 导入 Rune Vulkan 设备分配的 opaque FD，直接采样同一 VkImage；完整红/绿画面与独立 Gecko SWGL 逐字节一致。后续采样无应用侧像素复制、额外纹理上传或 CPU 回读；最终合成仍需绘制。现有 Scene media_surface 与 NativeSurface/SurfaceRenderer 分别验证，非完整生产 Cavetto host media renderer。
- E23：在上述真实本地链路中补齐实验 Emscripten pthread 回收（待 worker store 结束后由宿主调用 guest 释放接口），修复前重 DOM/动画可触发缺失导入退出；修复后 NONE、SPEED 各三轮完整测试正常退出，90 rAF 回调与红绿整帧诊断均通过（6/6）。这只是已测生命周期原型，不代表生产线程、GL span、网络、存储或浏览器安全完整。公开 Gecko 构建禁用内容 JS JIT，并缺少部分安全隔离机制；只用于受控本地 fixture，不加载不可信网页或真实账号。生产必须恢复隔离、授权和资源生命周期。
- **硬件边界：** 实验设备 AMD EPYC 9V74，9 个可见逻辑 CPU，未提供 /dev/dri，EGL/GLES 使用 llvmpipe、Vulkan 使用 Lavapipe。实际共享 API 及像素验证成立，但不是物理 GPU 零拷贝吞吐证明。DMA-BUF 导出及 external semaphore FD 在该设备不可用；实验用 opaque FD + 串行同步，未验真机 fence、resize、context loss、输入到屏幕呈现或多平台。

**E23 原生浏览器性能对照（同一 640×360 fixture，同一 JS 表达式，三轮各五次取中位数再取轮中位）：**

| 项目 | Chrome 159 Headless | Firefox 153 原生 | Firefox 配置关闭 JIT | Gecko WASM NONE + Rune | Gecko WASM SPEED + Rune |
|---|---:|---:|---:|---:|---:|
| 整数 400 万次，ms | 12.3 | 10 | 279 | 1152 | 822 |
| 浮点 150 万次，ms | 31 | 4 | 103 | 595 | 441 |
| 6×6000 对象 JSON，ms | 11.8 | 26 | 23 | 81 | 54 |
| 1200 DOM 创建及两次布局，ms | 44.3 | 45 | 47 | 129 | 92 |
| 90 帧颜色动画 rAF，Hz | 60.3 | 59.2 | 59.9 | 51.5 | 53.0 |
| rAF P95 间隔，ms | 17.7 | 20 | 19 | 33 | 29 |
| 活跃共享纹理发布，Hz | — | — | — | 50.1 | 51.0 |
| 进程树观测峰值 PSS，MiB | 220.5 | 469.9 | 448.2 | 445.4 | 544.6 |

- 四项校验值分别为 `452912771`、`0.8720364432`、`2172960`、`6996`，最终每组均 3/3 全部相同且完成 90 回调。原生 Firefox 153.0 与 WASM 153.0a1 同主版本但非相同构建，no-JIT 组通过 user.js 配置三个 SpiderMonkey 执行层开关，未独立探针验证所有执行层。原生先计算后动画，WASM 相反；不同预热与共享 CPU 调度影响数值。初始 Firefox viewport 640×274 已补测为 640×360；表中使用补测与修复后的终轮数据。
- Cranelift `WASMTIME_OPT_LEVEL_SPEED` 使该批计算耗时降低 26%–33%，但相对原生 Firefox 整数/浮点仍为约 82×/110×，JSON/DOM 约 2.1×/2.0×；相对配置关闭 JIT 的 Firefox 为约 2.95×/4.28×/2.35×/1.96×。差距主要集中在 JS 计算，优化整个 Gecko WASM 不等于恢复 SpiderMonkey JIT；无法严格从非同构建数据拆分全部损失。
- SPEED 90 rAF 三轮区间 44.26–53.10 Hz，共享帧发布 41.78–51.69 Hz；不是稳定 60 FPS 或屏幕呈现帧率。Firefox headless SWGL framebuffer 有告警，未比较原生屏幕实际呈现。PSS 是每 250ms 采样整个测试进程树的观测峰值，非完整产品稳态内存；SPEED 比 NONE 高约 22%。原 WASM 143.24 MiB、zstd 32.52 MiB，NONE 本地编译缓存 425.52 MiB / 43.56 s、SPEED 385.48 MiB / 55.85 s；缓存不是通用分发包体，受版本、机器与配置约束。SPEED cached boot+load 中位 416.18 ms，与 Chrome/Firefox 进程启动至页面 ready（502.76/2684.36 ms）计时边界不同，不直接排名。

**后续进入条件（保持现有产品默认路径）：**

1. 优先解决 JS 执行层：比较公开 API 可用的原生 SpiderMonkey/原生 Gecko embedding 与 WASM guest 的现实边界和收益；跨引擎 JS/DOM 语义、对象与 GC、同步调用、权限及错误必须保持一致，不假定可以简单拼接原生 JIT；不得绕过第三方公开 API 或产品平台安全限制。
2. 复用现有 Rune NativeSurface、SurfaceImporter、UiMediaStream 与 Scene mount；平台资源句柄留在宿主、遵循主体授权，不把原生句柄或每帧像素序列化进 Scene。物理 GPU 验证同设备共享、正确 format/modifier、acquire/release fence、多缓冲、释放/崩溃/resize、1080p/4K 输入到呈现 P95/P99。优先 DMA-BUF/既有跨端资源接口，必要时重新评审 opaque FD 的宿主适配。字节帧作为有明确成本的降级路径。
3. 精简引擎与资源占用并实测受控网页、标准套件、真实应用；关注多语言内容、HTML/CSS/JS、Canvas/WebGL、Worker、网络/存储、可访问性及授权。Linux 试验不是 Windows/macOS/Android/iOS/Web 证明；各端按现有契约独立验收，低内存 profile 不默认包含 Gecko。

## 9.4 浏览器 / WebView：JS 执行与兼容性补充（E24–E25）

**状态：独立 Linux x86_64 Lab 实测；设计候选，不是六端已交付功能。** E21–E23 的原始基线及负结果保留；E24–E25 是后续实验，不能用新一轮的数字替换历史结果。不依赖 Chromium 的 Gecko 路径继续研究，WebView 调用与完整浏览器产品的功能、权限和发行策略分别设计。

### 9.4.1 Gecko 内部 JIT 与其他 JS 引擎的角色（E24）

实际实验复用了 Gecko 原有 JS→WASM JIT 路径，在 Wasmtime 52.0.1 宿主补齐 wasmhost_* 接口的一部分，将动态生成的 WASM 编译为宿主机器码（Cranelift SPEED），并使用客体已有线性内存和函数表。DOM、JS 对象模型和 GC 仍归 Gecko/SpiderMonkey 所有。这不是把普通原生 SpiderMonkey JIT 机器码直接插入 Gecko WASM，也不是把 Gecko 的 JS 引擎替换为 NightMonkey/Hermes/QuickJS。未知导入拒绝执行；当前动态模块 ABI 仅覆盖实验路径，不能据此认定对任意脚本安全、完整或稳定。

| E24 测量路径 | 整数计算 (ms) | 浮点计算 (ms) | JSON (ms) | DOM (ms) | 采样峰值 PSS (MiB) |
|---|---:|---:|---:|---:|---:|
| Gecko WASM 无 JIT，5 次重复 | 814 | 408 | 63 | 95 | 436.5 |
| Gecko WASM JIT，5 次重复 | 35 | 208 | 68 | 126 | 447.5 |
| Gecko WASM JIT，10 次重复 | 10.5 | 170 | 42 | 95 | 460.5 |
| 原生 Firefox，10 次重复 | 11 | 3.5 | 24.5 | 47.5 | 473.2 |

以上为原档案三轮试验的中位数口径；客体 Gecko 153.0a1、原生 Firefox 153.0，不同构建版本，软件 GPU 环境；PSS 是采样峰值，不是产品稳定内存。整数热路径已接近原生，但浮点仍约慢 49 倍，JSON 约 1.7 倍、DOM 约 2 倍；首次整数测试仍需 813–931 ms，逐轮动态编译总耗时约 133–335 ms。不能把这一结果外推为浏览器整体性能接近 Firefox。语义探针 39/39 一致，真实 Rune 红绿纹理像素得到验证；E23 的 90 次 rAF 约 53 Hz、纹理发布约 51 Hz 仍属于旧的软件渲染基线，并非 E24 新 JIT 帧率。

- **Gecko 自带 SpiderMonkey 路径：** 保留为浏览器主候选，优先完善内部 JIT 的热路径、浮点代码生成、编译成本、缓存与资源回收。仅在宿主允许运行动态生成代码时启用；无 JIT profile 单独验收。
- **原生 SpiderMonkey 宿主服务：** E24 的独立 SpiderMonkey 128.14.0 服务纯计算/JSON 为 8.6/4.2/23.7 ms；120 DOM 节点直接操作约 1.0 ms，逐个跨边界约 376.8 ms，批量约 9.1 ms。可研究显式、粗粒度纯计算 provider，不共享任意 GC 指针，也不作为网页脚本默认转发方案。
- **NightMonkey MIR / componentize-js：** E24 的独立组件已知计算负载 71.1/9.0/25.0 ms。仍适合作为 Cavetto 自有、可预编译的受控模块候选；没有证明其能完整支持网页动态 JS、DOM/WebIDL、跨 Realm 对象及浏览器 GC/事件循环。Hermes、QuickJS-ng 同样保留原应用运行时角色，不拿它们的独立计算跑分推断可作为 Gecko 的即插即用替代。

### 9.4.2 网页标准兼容性（E25）

| 测试 | 原生 Firefox | Gecko WASM 无 JIT | Gecko WASM JIT |
|---|---:|---:|---:|
| Test262：155 个正向脚本、308 种严格/非严格执行变体 | 308/308 | 308/308 | 308/308 |
| WPT：26 个自包含测试文件、2,495 个唯一子测试 | 2,461 通过 / 32 失败 / 2 可选前置条件 | 2,466 / 27 / 2 | 2,465 / 28 / 2 |
| Can I Use：196 个明确二元 API 探针，非安全上下文对照 | 142 通过 / 54 未通过 | 140 / 56 | 140 / 56 |

Test262 首轮三个环境各 302/308，修复实验驱动问题后才获得以上结果；JIT 路径实际生成动态模块，但不意味着每个断言均走 JIT。WPT 使用原测试与官方 testharness 内联、分组执行；并非完整 WPT 或官方 wptrunner 结果，.any.js 项仅覆盖 window 子集。JIT 与无 JIT 结果一致 2,494/2,495（99.96%）；差异项为隐藏 iframe CSSOM getComputedStyle，重复试验在三个环境均出现失败（各 30 次断言中失败 5/6/7 次），仍需定向排查，不能判为已确认的 JIT 独有回归。不同构建的 CSS 序列化行为也存在差异，不能以子集通过更多推导整体优于原生。

Can I Use 是选定的 API 存在性探针，不是完整行为验证；原生 localhost 安全上下文初测 152 通过，不应和 guest 数据网址直接比较，改用非安全 HTTP 对照后差异缩为 RTCIceTransport、RTCPeerConnection。最初的时间函数导入陷阱由隔离 UTC 适配器部分解决，日期专项三个环境均为 26/30；完整时区、夏令时及真实宿主服务没有通过验证。

后续复用的标准测试来源：[WPT](https://web-platform-tests.org/)、[wpt.fyi](https://wpt.fyi/)（用于同版本/同配置参考）、[Test262](https://github.com/tc39/test262)、[Can I Use test suite](https://tests.caniuse.com/)。真实站点网络导航、HTTPS/安全上下文、CSS/字体/合成的截图 reftest、真实 Worker、存储、WebRTC、媒体解码、WebGL/WebGPU、权限、跨来源隔离及复杂交互仍需逐项验证。当前证据仅表明选定子集具备较好的语义一致性，不能声称完整 HTML/CSS/JS/Web API 兼容。

### 9.4.3 WebView 后端与 Cavetto 的接口归属（后续讨论）

WebView 是应用嵌入网页内容的能力；完整浏览器在其上还涉及地址栏、导航历史、标签页、会话/profile、下载、证书提示、权限与浏览器 UI 等。两者可共享同一后端契约，但不强制共享产品 UI，也不把上层应用 GUI 迁移为网页。

| 候选后端 | 适用情境 | 边界与未验证项 |
|---|---|---|
| Gecko WASM + Wasmtime + Rune | 自有浏览器 / 可控网页 provider；支持动态编译的高性能宿主优先 | 无 Chromium 依赖的实验路径；仍需完整宿主服务、隔离与 GPU 对接 |
| 平台原生系统 WebView（Windows WebView2、macOS/iOS WKWebView、Android System WebView、Linux WebKitGTK/WPE 候选） | 产品需要原生网页能力、平台合规或低维护成本时按平台评估 | 非统一浏览器内核；Windows/Android 默认系统实现可能使用 Chromium；不视为 Gecko 候选的依赖，不保证操作系统视图能够直接导出 GPU 纹理 |
| Web 端宿主浏览器 HTML / iframe | 原生 Web 平台能力优先 | 遵守 same-origin、CSP、X-Frame-Options 和权限；不能任意读取/截图跨来源 iframe；嵌套 Gecko WASM 有额外运行时成本，不默认部署 |
| 受限/嵌入式 profile | 资源、动态代码或发行受限时 | 依据产品需求提供受限网页内容或省略 WebView，避免强制装入完整浏览器 |

建议保持现有 Scene / Rune 与平台 Capability Gateway 的归属。显示通路优先研究现有 NativeSurface / SurfaceImporter / UiMediaStream 能力消费外部纹理，并明确句柄所有权、generation、尺寸、颜色空间、GPU 同步 fence、回收与取消；能共享纹理时走 GPU→GPU，无共享支持时显式选择原生视图覆盖或复制上传降级，不能把 CPU 读回或软件 GPU 实验写成物理 GPU 零复制。原生系统视图不依赖私有接口截获合成内容。

后续讨论/API 设计需要覆盖导航与生命周期、页面输入/焦点/IME/无障碍、resize/遮挡/设备丢失、页面到宿主的受控消息、权限审批、存储和 session/profile、网络/证书、剪贴板、下载/文件选择及调试。统一逻辑接口而非统一每个平台的私有图形句柄；Web 内容作为不可信输入，按 origin、能力、资源和生命周期隔离，不向网页无条件暴露底层 API、任意求值或裸句柄。资源计量、动态编译模块限制与回收、取消、失败回退及安全审计完成前不使用实验宿主加载敏感/不可信网页。

验收优先级：① E24 浮点 JIT、首轮编译及长会话资源增长；② 真实 HTTPS、脚本生命周期、网络/Worker/存储与隔离；③ 真实 GPU 外部纹理共享（含 fence/resize/设备丢失）、端到端帧延迟 P95/P99、内存与拷贝次数；④ 选定产品 WebView 工作流及 WPT/Test262 扩面；⑤ Windows/Linux/macOS/Android/iOS/Web 六端分别检查 build/run/render、功能和发行条件。iOS 等受限环境的 JIT 可用性与发行资格单独评估，不以绕过系统限制作为方案。以上为拟验收项而非已实现 API 或任务承诺。

## 9.5 OpenSwiftUI：SwiftUI 风格声明式 GUI 与动画（上游资料研究）

**状态：上游源码/文档调查，尚无 Cavetto 实验、六端构建、WASM 编译或动画测量。** 保留为未来 GUI 设计讨论的候选，不取代已有 SolidJS 2 应用层选型、Rust 响应式核心研究、Scene / Rune / Motion 的职责。

### 9.5.1 是否可以引入 Apple SwiftUI 动画

需要区分三件事：

- Apple 官方 SwiftUI 是 Apple SDK 的公开框架接口；在受支持 Apple 平台上可作为原生能力候选，不意味着其封闭实现可复制、移植或编译为跨端 WASM。若产品确实需要原生 SwiftUI，限定为 Apple 平台、公开 API、独立可选 provider。
- OpenSwiftUI 是独立的开源 SwiftUI 兼容实现。上游项目明确涵盖状态/属性图、布局、动画、手势、几何以及 Color/Image/Path 等能力；因此可以研究其动画机制，但**引入 OpenSwiftUI 不等于引入 Apple 原版动画代码或保证 Apple UI 的动画、系统转场、弹簧曲线、手势和视觉效果一致**。
- 上游 [README 平台与功能表](https://github.com/OpenSwiftUIProject/OpenSwiftUI/blob/main/README.md) 显示 Darwin 路径相对完整，Ubuntu 的实现明显受限（Compute 后端主要输出 view graph），Android/Windows 尚非受支持目标，Web 未列为支持平台；非 Darwin 的文本等能力仍不足。[INTEGRATION.md](https://github.com/OpenSwiftUIProject/OpenSwiftUI/blob/main/INTEGRATION.md) 明确说明依赖 Apple 私有 API/框架的完整构建不得用于 App Store 发行。不能因此把整个库当成现成六端发行组件；需独立审计实际依赖、许可及公开 API 可用性，不引入 Apple 私有实现。

| 能力 | Apple SwiftUI（公开 API 参考） | OpenSwiftUI 候选的已知边界 |
|---|---|---|
| 状态驱动动画 / Transaction / withAnimation / animation(value:) | 公开语义、可通过官方样例复测 | 有动画体系，具体语义、覆盖率需以样例核对 |
| Animatable、插值、spring、动画中断及重设目标 | 可参考官方插值和 spring 参数/速度连续性说明 | 不能推断时间曲线、物理参数或中断行为与 Apple 完全相同 |
| 渐变、阴影、遮罩、裁剪、文本等合成和动画 | 由平台绘制与合成系统共同实现 | 上游兼容缺口文档列出 QuartzCore 路径的部分渐变动画、mesh/shader 与 style-layer 插值、阴影合成及异步裁剪等限制；非 QuartzCore 路径更需验证 |
| 手势、布局/几何、系统转场 | 结合 Apple 原生布局和系统交互 | 不能把存在手势/布局模块视为原生系统转场或跨端等价 |

参考：[OpenSwiftUI compatibility gaps](https://github.com/OpenSwiftUIProject/OpenSwiftUI/blob/main/Docs/SwiftUICompatibilityGaps.md)、[OpenAttributeGraph](https://github.com/OpenSwiftUIProject/OpenAttributeGraph)、Apple [Animations](https://developer.apple.com/documentation/swiftui/animations)、[Animatable](https://developer.apple.com/documentation/swiftui/animatable)、[Spring](https://developer.apple.com/documentation/swiftui/animation/spring)。上游状态为本次查阅的公开资料，不是固定提交的构建结果。

### 9.5.2 建议讨论的接入层次（不形成新的默认 GUI）

优先探索可复用的声明式状态图/事务、动画参数与插值算法，研究公开 API 子集的 Swift 或 Swift WASM provider；若源码依赖过重，仅参考公开语义而复用现有 Rust/Motion 实现。Swift WASM 的 SDK/标准库、依赖图、跨语言 ABI/WIT、内存生命周期和可发行性必须实际编译验证，不能从普通 Swift WASM 示例推出完整 OpenSwiftUI 可运行。不存在已验证的全库 WASM 接入。

- 上层 SolidJS 2 / 其他已讨论的 GUI 前端仍走现有应用 SDK。若 SwiftUI 风格前端获选，使用同样的 Scene 更新接口，将状态/事务变更转换为批量节点更新，而不是增加平行渲染器。
- Motion 保持时间轴、动画身份、插值、中断和合成时序的统一归属（或先明确 provider 对应语义再映射）；Rune 保持跨平台绘制。不要同时运行两套动画时钟、布局/渲染或重复计算状态。保留用户自定义视觉风格，不要求复刻 Apple 的产品界面。
- 原生 SwiftUI provider 仅在确有原生需求且依赖公开 API 时评估；系统视图和 Cavetto 自绘层的合成、输入、无障碍需要同 WebView 一样显式交代，不能承诺任意原生视图直接共享纹理。

### 9.5.3 后续验证建议

先以小型动画/状态探针判断是否值得接入，再用已有三个真实 App（阅读器、暂存板、文件管理器）验证，不先移植整套 UI。用 macOS/iOS 官方公开 SwiftUI 样例作为行为参考，在同一采样时间比较 easing、spring 的位移/速度/超调、改变目标/中断/取消、延迟/重复、Reduce Motion，以及手势驱动、布局变更和几何联动；阈值由参考轨迹、刷新率及产品要求确定。对 Scene revision、命中测试、颜色/合成、交互延迟、掉帧、体积和内存同时取证。再按六端检查从源码到可运行产物的依赖、私有 API 排除与发行资格；没有实际测量前不承诺与 Apple 等效或具有性能优势。若成熟 Motion 已满足需求而新增库只带来重复运行时，则不引入。


## 10. 证据与复现索引

下列文件为已有独立实验档案（原始文件名、SHA-256 及档案内证据）。实验 ZIP 与二进制未上传到公开仓库；复现者需要从原实验档案或相应 CI 制品取得文件。SHA-256 用于核对该实验保存版本，不代表当前六端构建。

| 编号 | 实验档案 | ZIP SHA-256 | 主要证据/用途 |
|---|---|---|---|
| E1 | Cavetto-JS-WASM-Matrix-20261227.zip | `c9fa47924cfcfd0e6aae700cea7d0c171249fd149f0ada089138361ab4a3f6bc` | 历史 JS runtime matrix |
| E2 | Cavetto-ScriptC-npm-QuickJS-Hermes-WASM-20261227.zip | `381316ec2be3e58740dafe27ce301f3c55bcc48bc1b46872a259c2e37f9346d7` | eco/README.md、npm/matrix.csv、hermes/quick 结果 |
| E3 | Cavetto-MIR-LTO-WAMR-AOT-O3-20261228-checkpoint.zip | `d5d735e064a9f4c7f0a047d054b8ed121b49e2281d136cb22fe57b6cf9b6e6a4` | study/o3/results/status.json、v4-interleaved-available-summary.txt/.jsonl、recovery-partial-summary.txt |
| E4 | Cavetto-Hermes-QuickJS-ng-WAMR-O3-20261228.zip | `8967d2d24c271686c70f8cc023b2a6934ffb3b3b4569a8e620797f56aa840404` | 原输入、轨迹、WAMR O3、npm fixture |
| E5 | Cavetto-Runtime-Selection-WASM-C-Rust-Web-20261228.zip | `cc5634783153aef0eedc7440d69647babb886ffb65799ddc87086c9332850882` | ceiling/DECISION.md、REPRODUCE.md、results/*summary.csv、summary.py |
| E6 | Cavetto-Runtime-Adapter-Lab-20261228.zip | `454e86d7e13d9f83674691eacd874606603fc905937fd0cbac168353963b7562` | runtime-layer-lab/REPRODUCE.md、results/summary.json、verification.log、browser OOB 日志 |
| E7 | Cavetto-Foxglove-Tracy-Debug-Lab-20261228.zip | `b51d07bf59f153d46fa6205d4af953f618c44a298bb053cd73c251f3cdb307e9` | R1 REPORT.md、results/test.json、ui-test.json、真实 Tracy trace、裁剪结果 |
| E8 | Cavetto-Control-Adapter-Round2-20261228.zip | `79ad1b38d340e33f71bae2ed4143be6eba16488c85b1198f57e5ed5f731ed20d` | R2 REPORT.md、results/tests-*.json、full-trace.json、source-manifest.json |
| E9 | Cavetto-Real-Host-Debug-Round3-20261228.zip | `53c7ec6c4dc6c814fc0a5819438090ec6467dae49fbb870623ecaf3340d7d6fe` | R3 REPORT.md、actual-cases.json、native-cases.json、actual-network-result.json、release-marker-scan.json、production-linux-result.json |
| E10 | Cavetto-CLI-Unified-Debug-Round4-20261229.zip | `c50605ea5f5472aaf448cd27a9db141cce7e98c2cd0f794e92f3ad90149764ef` | R4 REPORT.md、REPRODUCE.md、cavetto-dev-integrations.patch、host_test.py、results/final-real-test.log、code-stat.json、scene/批次 receipts、.tracy/CSV |
| E11 | Cavetto-Wasmi-Unified-Module-Lab-20261226.zip | `9aa8ef100640a4b2be8b0ff605513714ccad76ee8fbdab983a09a990cbd35f1b` | wasmi-lab/README.md；模块 graph、native/Web trace、交叉编译、独立 Store 和 debug |
| E12 | Cavetto-WASM-Dev-Release-Comparison-20261227.zip | `ba7302ca28e697173c0290048b155a74a59b91bbec254213168793c5545b9f71` | README.md；dynamic.log、modules.log、combined.log、paired.csv |
| E13 | Cavetto-WASM-Dynamic-Module-DevTools-Probe-20261226.zip | `b796dbc13475c53294ef7857bd2e96065de73423bbbb5c88b844dd68297948a5` | README.md、chrome.log、chrome-edit.log、lldb-linked 日志 |
| E14 | Cavetto-WASM-Dependency-Memory-Probe-20261226.zip | `651439cc629f1ce167de1f947ff73c60a8768a6e143f0a81078dad059c699917` | README.md、results.json、wasmtime-result.json |
| E15 | Cavetto-WAMR-Resource-Control-XIP-Lab-20261227.zip | `e5db25aa7ed148ad981fccfe1cf90581c8b542659fdbd46efb1ebc944bd76fa8` | wamr-resource-lab/README.md、memory_usage.md、xip.md、各实际日志 |
| E16 | Cavetto-Wasmi-Wasmtime-Resource-Comparison-20261227.zip | `03418002a0f144b6fb65cfa3a23ee56239015b90acfd1e20aa4b6c5f53cbd54b` | runtime-control-compare/README.md、pool、fuel、epoch、xip 对照 |
| E17 | Cavetto-Unified-WASM-Bytecode-Control-20261227.zip | `5254c6a0358e5995bd205381d8f9b866d91998475b123cf85264e6e9c4091e1d` | README.md；6 后端计量/恢复/栈/跨模块实验及负结果 |
| E18 | Cavetto-Web-WASM-Runtime-Isolation-20261227.zip | `86075f832e638eaf76e937bb8bd797fd45eca75093e568111e5eef3a8ed8d221` | web-runtime-compare/README.md、isolate/fuel 与四模式测量 N=40 |
| E19 | Cavetto-Rune-PocketJS-Render-Lab-20261227.zip | `b3baffad974729447c6d2ac2cd2d6801bf85954f213dc0a241b04c9d618cac65` | REPORT.md、data/results.csv、audit/verified.txt、frames.html |
| E20 | Cavetto-Hyperdrive-Unstorage-Lab-20261226.zip | `c36f05b09a0481a49d47ef520bb01cacd1052a3020a6498ec14c899343a84263` | README.md、evidence/、native-results.json、source-verification.log |
| E21 | Cavetto-Gecko-WASM-Provider-Lab-20261229.zip | `5338fa3c95fe2614cd62c0ae953314af540ead0b15f79c7f5f38a9a2757dba4f` | Cavetto-Gecko-WASM-Provider-Lab/REPORT.md、results/wasm-imports.json；浏览器宿主与兼容探针 |
| E22 | Cavetto-Gecko-Native-Wasmtime-Rune-Lab-20261229.zip | `fd6c8dccc60f70656cf69850d430d19642be41b55dca72912fea6b4002067faf` | REPORT.md、reproduce.sh、results/gecko-animation2-native.log、animation-event-summary.json；本地实际 Wasmtime/Rune 外部纹理与像素证明 |
| E23 | Cavetto-Gecko-Browser-Performance-Comparison-20261229.zip | `3d6e6a962e76e2d26d5187783c53d2822b6eac69ab43f17140a8497c23601c7c` | browser-compare/REPORT.md、reproduce.sh、results/summary.json、all-wasm-wasm-opt-firefox-nojit-verified.json、逐轮原始日志及修复前失败；本次浏览器性能比较 |
| E24 | Cavetto-Gecko-JIT-Engine-Comparison-20261229.zip | `5be04843121cf52a5c058bf974c78f52a76525a4882979689d8326fc0296ae84` | REPORT.md、reproduce.sh、results/summary.json、src/upstream_jit.inc、src/bridge.inc、原始逐轮结果；JIT / 独立 JS provider 比较 |
| E25 | Cavetto-Gecko-Web-Compatibility-Lab-20261229.zip | `19a6dd2e7e1e844474375fe6d74c631d1bc867d72fad09bac0c82c4071d34d5f` | REPORT.md、REPRODUCE.md、results/summary.json、results/wpt-merged-results.json、UPSTREAM-SHA256SUMS、results/rune-test262-native.log、src/native_host.c；网页标准子集兼容性与负结果 |
| E26 | Cavetto-Native-Provider-API-Lab-20261229.zip | `f8b10a7d58dc74ea956d746b00cc1fca6a793d96b7d4f41f27e3310873c230d8` | README.md、wit/provider.wit、generator/、results/performance-summary.csv、results/linux-surface-probe.json、results/wasmtime-component-linux.json、results/ci/status.json 与原始日志、host/guest.wasm；真实六平台 API 及接口生成独立实验 |

关联可视化文件：Rune-PocketJS-Frames.html。E11–E20 的归档报告已重新阅读；E21–E25 为后续 Gecko 研究与复现证据，其中 E24–E25 的原始实验归档、SHA-256 和报告已核对；E26 的原始 ZIP 已复核完整性、SHA-256、30 项平台测量、生成与 CI 状态；本次登记未重执行实验。OpenSwiftUI 为上游公开资料研究，未形成独立实测档案。其他编译器/GC/Porffor 相关独立历史研究仍建议在需要专项复核时从原实验档案中检索，不将未阅读实验数据冒充已确认。

真实宿主 CI 可核查来源（此前实验已记录；CI 制品可能过期）：
- Core target checks: https://github.com/tims-SP/Cavetto/actions/runs/50926256661
- Standard runtime gate: https://github.com/tims-SP/Cavetto/actions/runs/50926256537
- Release perf suite: https://github.com/tims-SP/Cavetto/actions/runs/50926256570
- CI 制品 ID：17491113383 Linux dev、17492576398 Web dev、17492843788 Linux bundled product、17492731498 Linux/Web benchmark、17493097163 Windows benchmark。
- R3/R4 的 ci-provenance.json、artifact SHA256 文件保存制品来源。R4 patch 校验固定上游版本；完整 workspace 审计仍未完成。
- 上游技术背景（原实验记录）：https://github.com/bytecodealliance/wasm-micro-runtime 、https://docs.wasmtime.dev/stability-platform-support.html 、https://developer.mozilla.org/en-US/docs/WebAssembly/Guides/Using_the_JavaScript_API 、https://github.com/foxglove/foxglove-sdk 、https://github.com/wolfpld/tracy/releases/tag/v0.15.1 。

### 总结

统一的是可安装应用分发、模块依赖/授权语义（内置原生 API 不参与独立安装/更新/卸载）、每个接口自身明确的 ABI、真实行为、开发控制协议和 Agent 的 CLI；多样化的是平台专用模块接口与有充分理由的 VM/平台后端。跨平台抽象按需建立（§2.7–2.8）；模块实施批次见 §8.1。主控制面不新增平行架构。高性能和低资源都以真实业务约束来选，而不是仅看计算跑分。先复用成熟 CLI、控制和宿主能力，缺失部分按实际验收闭环补齐；调试发行策略按开发者选择确定。当前 Linux/Web 证据足以推进最小接入，但不足以宣布六端全部完成。
