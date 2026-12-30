# Capability、Gateway 与平台集成规范

> **Status:** 现行架构与契约（合并原 `PLATFORM_NATIVE_API_DESIGN`、`PLATFORM_INTEGRATION_ARCHITECTURE`、`NETWORK_GATEWAY_DESIGN`、`PLATFORM_CAPABILITY_INVENTORY`；对应 `CTR-PLATFORM-NATIVE-API`、`CTR-PLATFORM-INTEGRATION-ARCH`、`CTR-NETWORK-GATEWAY`）。

## 系统位置与跨域耦合

- **分层归属**：`cavetto-platform-core`（L1 平台无关状态模型/环境快照）、`cavetto-capability-gateway`（L2 注册表、动态权限引擎、网络网关）、[`cavetto-rune-host-renderer`](rune-backend.md)（L4 绘制、输入与观测适配）。
- **必须联检的邻居**：
  - 改授权作用域、[`AppLifecyclePhase`](../../crates/cavetto-capability-gateway/src/permission.rs::AppLifecyclePhase) 或撤销逻辑 → 必须联检 [Runtime & Core](runtime-and-core.md)（[`SourceGeneration`](../../crates/cavetto-core/src/execution.rs::SourceGeneration) 与安装 epoch）。
  - 改权限/网络审计事件 → 必须联检 [Evidence、回放与测试](evidence-replay-and-testing.md)（[`EvidenceRecordEnvelope`](../../crates/cavetto-evidence-store/src/envelope.rs::EvidenceRecordEnvelope) 脱敏记录）。
  - 改测试覆盖（`D4` Stub/Fake/Fault）→ 必须联检 [DevTools 控制面](dev-runtime-control-plane.md)（明确干预来源，不得伪装为真实 OS 许可）。
- **核心代码符号**：[`AppGateway`](../../crates/cavetto-capability-gateway/src/app_gateway.rs::AppGateway)、[`NetworkGateway`](../../crates/cavetto-capability-gateway/src/network.rs::NetworkGateway)、[`PermissionState`](../../crates/cavetto-capability-gateway/src/permission.rs::PermissionState)、[`CapabilitySupport`](../../crates/cavetto-capability-gateway/src/permission.rs::CapabilitySupport)、[`DomainCapabilityProvider`](../../crates/cavetto-capability-gateway/src/providers.rs::DomainCapabilityProvider)、[`EnvironmentService`](../../crates/cavetto-platform-core/src/environment.rs::EnvironmentService)、[`HostLifecyclePhase`](../../crates/cavetto-platform-core/src/environment.rs::HostLifecyclePhase)。

---

## 1. 统一能力准入 + Host-First 原生语义

- **默认拒绝与状态机**：所有应用面对的平台与硬件能力统一注册于 Rust `Capability Registry` 并受 [`PermissionState`](../../crates/cavetto-capability-gateway/src/permission.rs::PermissionState) 约束（`not_requested` / `prompt_required` / `granted` / `denied` / `revoked` / `unsupported`）。JS/TS 应用代码绝不可伪造、写入或自批准授权表。
- **不扁平化平台差异**：保留各目标平台真实签名、单位、线程模型与错误语义。缺乏硬件或宿主服务时（如无头 CI 虚拟机无相机/蓝牙/NFC），诚实返回 [`CapabilitySupport`](../../crates/cavetto-capability-gateway/src/permission.rs::CapabilitySupport)`::Unsupported`，禁止在后端伪造占位数据。
- **OS 许可与 Cavetto 授权分离**：应用级 `granted` 仅代表 Cavetto 允许调用后端；macOS TCC、Android 运行时权限、iOS Entitlements、浏览器 CORS/CSP/Permissions Policy 仍由宿主 OS/浏览器独立裁决。不可把 OS 有限授权/单次授权压平成布尔值。
- **凭据边界**。Linux 桌面宿主启用 `linux-secret-service`，只有 Core 已安装的应用在清单声明 `credentials.secure` 后才能选择 Secret Service。网关在授权前仅尝试加密握手，授权后每次操作都重新检查服务及默认密钥环，锁定时返回 `CREDENTIALS_LOCKED`。缺少本机会话服务、未声明、只具临时会话或未编入后端时返回 `Unsupported`，其他五端目前也明确拒绝。禁止用 `storage.app` 代存凭据。
- **安装隔离与操作**。宿主通过 [AppGateway](../../crates/cavetto-capability-gateway/src/app_gateway.rs::AppGateway) 授权和调用，旧明文后端的授权不会自动生效。`set` 接收非空键和字符串值，`get` 返回 `present` 与 `value`，`delete` 返回 `removed`。键和值的 UTF-8 上限分别为 256 字节和 64 KiB。撤销授权保留已有条目，重新安装产生不同的访问范围。第三方签名应用支持声明普通应用存储、单次选择订阅文件和桌面通知，尚未开放凭据接口。
- **保留、删除与恢复**。保留数据卸载后，同一发布者可在兼容重装时继续使用业务数据。密钥环条目保留，但新安装无法读取旧安装的凭据，用户需要重新登录。明确删除应用数据或清理已保留的沙箱时，Core 会把 [CredentialVault](../../crates/cavetto-capability-gateway/src/credential_vault.rs::CredentialVault) 的标识写入卸载记录，等待原密钥环确认同一沙箱历次安装的条目已清除，再删除沙箱。若密钥环暂时不可用，操作返回 `cleanup pending`，存储统计显示 `uninstalled_cleanup_pending`。请解锁原密钥环并重新打开支持该后端的 Linux 宿主完成清理。记录与沙箱不匹配时拒绝清理和复用。未曾向密钥环写入的沙箱无需连接服务。卸载不删除 Cavetto Home。
- **独立复验**。安装 `dbus-daemon`、`libglib2.0-bin` 和 `gnome-keyring` 后，从仓库根执行 `bash tools/e2e/run-linux-credentials.sh`。[验收脚本](../../tools/e2e/run-linux-credentials.sh) 使用临时主目录、专属会话总线与新建的 GNOME Keyring，校验服务端进程身份后再执行授权、重启、隔离、更新、删除、锁定及解锁后重试测试。另经真实 Core 安装、激活、更新和兼容重装，验证密钥环断开时仅目标应用清理挂起，重新连接后可完成删除，其他应用的私有数据保持可用。
- **旧版凭据处理**。旧版桌面应用可能在各自的 `storage` 目录留下明文文件。Linux 使用 `.secure_credentials.json`，macOS 使用 `.keychain_scoped.json`，Windows 使用 `.dpapi_scoped.json`。升级时网关不会读取、迁移、覆写或删除它们。曾使用此能力的用户应限制文件和备份的访问，在原服务撤销或轮换相关密钥，确认后按需清理旧副本。不要将内容粘贴到日志或诊断报告。
- **四维共享状态模型**：每个领域能力提供方独立报告 `Support`、`Availability`、`Authorization` 与 `Observation`，并携带来源与新鲜度。
- **生命周期绑定**：进程、[代次](runtime-and-core.md)与 `AppLifecyclePhase` 联动；退到后台或代次销毁时立即停掉硬件采集与订阅、释放独占文件锁与句柄；OS 撤销权限时即时同步吊销缓存授权并记录审计事件。

---

## 桌面纯文本剪贴板

[剪贴板 Provider](../../crates/cavetto-capability-gateway/src/clipboard.rs) 沿用 `clipboard` 授权。宿主授权的 [AppGateway](../../crates/cavetto-capability-gateway/src/app_gateway.rs) 和取得控制租约、单独获授运行时能力的 `capability.invoke` 都可调用。用 `write` 传入字符串 `args.text`，成功返回 `ok` 和 UTF-8 字节数 `bytes`。用 `read` 取回 `text`。录制仅保留能力和动作，条目标为不可回放。用户在 Rune 控件中复制粘贴不会授予此能力。

已确认的 Linux 签名应用显式声明 `clipboard` 后，用户可关闭应用，在 **Manage → Clipboard** 审核并授权或撤销纯文本读写。授权持续到撤销，应用运行期间可读取其他应用复制的文本。每次 [SDK 调用](../../packages/cavetto-sdk/README.md#粘贴与复制纯文本) 通过当前安装代的 Execution 检查声明和 AppGateway 授权。撤权后不读取或改写系统剪贴板。开发控制权限独立。

- Linux 桌面使用 X11 或 Wayland，macOS 使用 NSPasteboard，Windows 使用系统 Unicode 文本接口。查询 `platform.providers` 不打开剪贴板，`available` 仅表示配置了桌面接入路径。系统访问失败时返回错误，后续授权调用可重试。空剪贴板或缺少纯文本格式不会返回旧值。
- Linux 没有图形会话配置时，系统剪贴板报告 `temporarily_unavailable`。此时保留单个 Provider 内的文本，响应额外注明 `backend: "cavetto-host-clipboard"`。Android、iOS、Web 和 Web Preview 不使用此桌面适配。
- Linux 装好 `xvfb-run`、`xauth` 和 `xclip` 后执行 `cargo test --locked -p cavetto-runtime --lib clipboard_tests -- --include-ignored`。测试使用独立 X11 会话和无桌面子进程，覆盖跨进程双向传输、实例隔离及录制脱敏。Wayland、macOS 和 Windows 需在对应桌面另验。

## 私有键值的条件保存

原生应用使用[私有键值存储](../../crates/cavetto-capability-gateway/src/persistence.rs::kv_app_storage) 时，可由调用方提供预期的旧值。宿主将该值作为 `storage.app` 的 `set` 参数 `expected` 传给存储实现。存储实现在同一个安装目录的写锁内读取、比较和发布。若当前值与预期不同，保留原文件并返回失败。首次写入可用 `expected: null`，与读取缺失键时的返回值一致。省略 `expected` 时仍按原有方式写入。调用仍须由当前代次的网关授权。

## 第三方应用单次选择订阅文件

[应用清单](../../crates/cavetto-core/src/app/artifact.rs) 只接受由 `storage.app`、`file.picker`、`notifications` 与 `clipboard` 组成的无重复列表，可为空。清单顺序随构建和签名保存。声明 `file.picker` 允许请求系统对话框，不授予路径读取权。应用通过 [SDK](../../packages/cavetto-sdk/README.md) 的 `picker.pickText({ kind: "feed" })` 发起单次选择。

桌面宿主仅向当前已绘制且可操作的按钮开放此次请求。宿主验证真实窗口输入的来源、坐标或键盘与辅助功能焦点、[代次](runtime-and-core.md)、[Scene](scene-and-host.md) 修订及直接监听。单个事件必须为目标阶段的点击，委托冒泡、调试求值、控制命令和回放无法激活。仅允许在同步回调中提交一次请求，执行 Promise 任务前即撤销此次激活。恶意应用给出路径、标识或额外参数时不启动系统对话框。操作系统对话框标识接收应用。用户每次都需重新选择。

[原生宿主](../../crates/cavetto-dev-host/src/sm_host/picker.rs) 只轮询未完成的请求。[文件工作线程](../../crates/cavetto-core/src/file_import.rs) 检查文件身份、目录边界、大小及格式。宿主对安装配置目录和开发应用私有数据实施隔离。当前只接受不超过 2 MiB 的 UTF-8 XML、RSS 或 Atom 本地普通文件。选择器按照[本地订阅源校验](../../crates/cavetto-host-feeds/src/local.rs) 解析内容，拒绝不受支持的格式。交付前重新检查应用身份、代次、授权和取消。应用只收到去除开头 UTF-8 BOM 的文本或分类错误。平台路径与内容不得流入宿主诊断。

正常取消返回 `CANCELLED`。Linux 端部分系统门户把 Esc 或关闭按钮报告为未完成，此时返回 `IO_ERROR`。平台能力缺失、拒绝、超时、超限、编码错误和解析失败分别返回 `UNSUPPORTED_CAPABILITY`、`DENIED`、`TIMEOUT`、`TOO_LARGE`、`INVALID_ENCODING`、`INVALID_CONTENT`。关闭或替换运行实例后不得向新实例交付旧结果。Web Preview 的授权边界见[开发控制面](dev-runtime-control-plane.md)。

### 文件选择的能力报告与控制边界

`platform.providers` 和 `capability.list` 通过同一[网关报告](../../crates/cavetto-capability-gateway/src/file_dialog.rs)返回 `file_dialog`。读取报告不会创建对话框或申请权限。外部选择、主动选择和应用授权需要分别核对。

- `file.picker` Provider 的 `*-host-confirmed-selection` 表示受信宿主可以确认已取得的选择。应用仍需声明能力，动态授权、有效代次、操作来源和用户实际选择分别校验。
- `file_dialog.support` 标识该目标是否接入交互适配器。`select_file` 和 `open_folder` 分别报告当前能否发起请求。Linux 的 `available` 只说明已配置图形会话与候选处理器，系统门户可能在调用时拒绝或无响应。缺少会话或处理器时返回 `temporarily_unavailable`。非交互查询不能证明部署就绪，`deployment` 为 `unknown`。
- [运行时](../../crates/cavetto-runtime/src/lib.rs)的 `capability.invoke` 要求有效控制租约。它拒绝直调 `file.picker`，也拒绝由调用者在参数顶层或 `args` 直接提供 `picked_path`。只有宿主能把用户的实际选择交给 Provider。拒绝发生在权限裁决和录制参数之前，错误消息不包含路径。普通业务对象的嵌套字段仍原样传递。`capability.grant` 拒绝调用者提供的 `user_picked_path` 授权范围，无法解析的范围也会被拒绝。

Linux 进程如果只继承了预连接的 Wayland 套接字，宿主和安装管理器须在 libwayland 使用 `WAYLAND_SOCKET` 前记录此配置。只保留布尔值，窗口仍独占连接。每次判断可用性都要检查当前会话总线。此模式仅允许通过系统门户选择文件，不启动外部选择器，也不提供打开目录。详见[安装版实测](../evidence/rune-linux-2026-12-28/display/README.md)。

| 目标 | 交互式文件选择与目录打开 | 验收边界 |
|---|---|---|
| Linux | 桌面启用 `linux-file-portal`，系统选择器和打开文件夹分别探测 | X11 与 GTK 门户的实窗证据只适用于相应构建与会话 |
| Windows | Windows PowerShell 通过系统 OpenFileDialog 选择单个本地文件，使用系统文件管理器打开已核验的 Home 目录 | 需 Windows 实窗、取消、系统策略与路径隔离验证 |
| macOS | 系统 choose file 选择单个文件，open 打开已核验的 Home 目录 | 需 macOS 实窗、取消和沙箱验证 |
| Android | 内置 Reader v2 通过系统文档选择器单选本地订阅文件。通用第三方选源、目录打开和多选仍未开放 | 已有 JVM 回调与编译 Reader 证据，Android 安装包的选取、取消及重开待真机验证 |
| iOS | 正式包仅为默认来源的内置 Reader 接线单文件选择。逐次经系统授权，在安全作用域内协调读取。通用文件选择与目录打开保持关闭 | 待 Apple 构建与真机验证授权、取消重选、场景退出和撤权 |
| Web | 预览桥的原生对话框为 `unsupported`。浏览器页面按安全上下文、协议、主体与用户手势独立协商文件选择，不提供系统目录打开 | 预览验收仅覆盖已测页面和浏览器。正式部署待验 |

## Linux 桌面通知

[通知 Provider](../../crates/cavetto-capability-gateway/src/linux_host/notifications.rs) 复用 `notifications` 动态授权。宿主通过 AppGateway 调用，运行时控制方需先取得控制租约和独立的运行时授权。Linux 签名应用可声明 `notifications`，通过 [SDK](../../packages/cavetto-sdk/README.md#发送-linux-桌面通知) 的 `notifications.send` 发送。首次试运行结束并关闭应用后，用户在应用管理器核对身份并明确允许或撤销该安装的持久权限。仅已确认的签名应用在激活后可发送。临时工程和其他目标不提供该调用。

- 用 `send` 传入非空白字符串 `args.title` 和可选字符串 `args.body`。UTF-8 上限分别为 256 和 4096 字节，禁止 NUL 和额外字段。宿主以 Cavetto 名义发送纯文本。每个网关实例每秒最多尝试一次，超限返回 `RATE_LIMITED`，不排队，不自动重试。录制只保留能力和动作，条目标为不可回放。
- Linux 桌面构建启用 `linux-notifications`。网关初始化时检查本地会话总线上是否已有 `org.freedesktop.Notifications` 服务。缺少后端、总线或活动服务时报告 `unsupported`，可在启动服务后重开网关。服务随后中断时报告 `temporarily_unavailable`，下一次授权调用重新查找服务。探测不激活服务，也不发送通知。
- 系统服务接受后返回 `ok: true` 和正整数 `id`。系统可按免打扰等策略决定是否展示。两秒内未收到确认时返回错误，通知可能已经送达。撤权阻止后续发送，已提交给系统的通知由系统管理。

## 2. Environment Service 与跨端 Provider 组合

- **组合根模式**：平台适配器是组装入口，按实际运行时条件解析各领域 [`DomainCapabilityProvider`](../../crates/cavetto-capability-gateway/src/providers.rs::DomainCapabilityProvider) 与 [`EnvironmentService`](../../crates/cavetto-platform-core/src/environment.rs::EnvironmentService)（Window/Display、Power/Lifecycle、Locale、Connectivity 等），不另建第二套权限系统。
- **宿主健康信息**。移动端和 Web Preview 的 `os.health` 描述宿主进程。返回的 `platform` 是所选配置，`host_platform`、`host_arch` 是提供服务的进程目标。配置与进程平台不同时，`arch` 为 `null`。例如，运行在 Linux 上的 Web 桥不能报告浏览器所在设备的架构。系统版本与会话字段只在目标平台按需采集。未知配置在创建存储目录前失败。要检查渲染器，查看目标的 `session.status` 和 `render.stats`。设备能力须在相应设备上验证。
- **交付契约**：使用带 `host_revision` 的原子快照 + 有界事件流（[`BoundedEventStream`](../../crates/cavetto-platform-core/src/environment.rs::BoundedEventStream)）与有界采样环，显式区分坐标空间（逻辑像素 / 物理像素 / 安全区）。

---

## 3. Network Gateway（`CTR-NETWORK-GATEWAY`）

- **唯一 HTTP/HTTPS 出站边界**：应用网络请求（含第一方 RTK Query）必须经 [`NetworkGateway`](../../crates/cavetto-capability-gateway/src/network.rs::NetworkGateway)；原生端复用 `reqwest::Client` 连接池，Web 端经浏览器 `Fetch API`（不经原生代理绕过 CORS/CSP）。
- 已安装角色可单独声明 `network.http.create-review`，默认关闭。宿主在核验角色和代次后先确认站点，再分别就精确地址的条件 PUT 和独立 GET 取得用户同意。站点授权可以持久化，单次确认只对当前安装、代次和操作有效。该声明与常驻 `network.http` 互斥，不改变 `resourceReview` v1 的只读权限。
- 受信宿主通过 [Core](../../crates/cavetto-core/src/execution/transfer.rs) 申请[单次传输](../../crates/cavetto-capability-gateway/src/app_gateway/confirmed_read/transfer.rs)。只接受无凭据、无查询和片段的规范 HTTPS 地址。PUT 固定 `If-None-Match: *`，仅返回状态码。GET 只交付完整 UTF-8。请求正文和读回分别限 1 MiB，单次限 10 秒，禁止重定向和自动重试。宿主在交付前复核原授权，撤权、取消和重启后需要重新确认。取消不能撤回已经发送的写入。
- **逐跳校验与防绕过**：
  - 按 `scheme`、严格标签边界 `hostname`、端口、路径前缀、HTTP 方法校验 URL Scope。
  - **每次 Redirect 必须重新鉴权**，禁止将初始 URL 授权延续至重定向目标，显式阻断未经授权的 HTTPS→HTTP 降级、跨源凭据转发，并隔离本地回环/私网与 DevTools 控制端口（防 SSRF）。
- **流控、取消与脱敏**：请求/响应体用代次绑定的有界句柄流式消费（禁用无限缓冲）；JS `AbortSignal` 映射到 Rust 任务/浏览器 `AbortController` 取消并释放资源（取消不代表撤销远端副作用）；审计日志必须脱敏 Authorization、Cookie、Token 与敏感查询参数。

---

## 4. Android 宿主边界

[`cavetto-dev-host-android`](../../crates/cavetto-dev-host-android) 在 L6 组装 Activity 生命周期和 [Rune 后端](rune-backend.md)。应用不得直接访问平台窗口或从设备能力推断权限。Vulkan、无 Vulkan、触摸、IME、旋转、前后台切换和异常恢复分别验收。模拟器记录不代表 ARM64 真机已通过，无可用图形路径时须明确报告。当前设备覆盖见 [交付队列](../product/catalog.json)。
