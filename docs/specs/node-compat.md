# Node.js API 兼容建设规范（原生优先）

> **Status:** 现行兼容研究与分阶段实施规范（整合原 `NODE_API_COMPAT_LINUX_FIRST_PLAN` 与 `NODE_R82_CRYPTO_PROVIDER_DECISION`；台账见 [Node API 台账](node-api-ledger.md)）。

## 系统位置与跨域耦合

- **分层归属**：`crates/cavetto-spidermonkey`（L4 Node 兼容原生 Provider：`node_crypto.rs`、`node_asymmetric.rs`、`node_io.rs`、`node_host.rs` 等）、`tools/node-compat/`（CJS 兼容垫片、台账生成器与 Stage-A 测试）。
- **必须联检的邻居**：
  - 改加密/网络/文件系统权限边界 → 必须联检 [Capability & Platform](capability-and-platform.md)（[`AppGateway`](../../crates/cavetto-capability-gateway/src/app_gateway.rs::AppGateway) 与三空间 [`StorageSpaces`](../../crates/cavetto-core/src/storage.rs::StorageSpaces)，`node-files` 固定挂载于 `<app_sandbox>/storage/node-files`）。
  - 改 [SpiderMonkey](runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) 宿主机宿主回调/WASI 构建 → 必须联检 [Runtime & Core](runtime-and-core.md)。
- **核心代码符号**：[`NodeConfig`](../../crates/cavetto-spidermonkey/src/node_host.rs::NodeConfig)、[`BinaryMetrics`](../../crates/cavetto-spidermonkey/src/node_binary.rs::BinaryMetrics)、[`Wake`](../../crates/cavetto-spidermonkey/src/node_io.rs::Wake)、[`api-ledger-policy.json`](../../tools/node-compat/api-ledger-policy.json)、[`run-stage-a.py`](../../tools/node-compat/run-stage-a.py::main)。

---

## 1. 定位、CSP 与安全边界

- **目标**：支撑 npm 生态所需 Node.js API（对照 Node.js `v24.24.0`），按应用可观察的行为对齐。Node-API/N-API 原生插件 ABI 属于独立的二进制扩展边界。
- **严格 CSP 不变量**：全局 `APPLICATION_POLICY` 持续禁止 `eval`、`new Function` 与运行期 `WebAssembly.compile`（Fastify 5.6 因 `find-my-way` 无条件调用 `new Function` 记为 CSP 受限；Express/Koa/ws/pg/mysql2/redis/jose/jsonwebtoken 可在严格 CSP 下运行）。
- **权限不降级**：所有文件/网络/DNS 访问均走 `AppGateway` 与动态作用域；DNS 解析不自动扩张 TCP 权限；TLS 证书必须校验。
- **托管应用的 HTTP 客户端**。原生 `node_compat: true` 应用需声明 `network.http`，宿主通过 `Runtime::configure_node_apps_with_http` 配置每代的 `HttpScope`。普通 `configure_node_apps` 不提供 HTTP 范围。每条范围匹配方法、协议、主机、有效端口和按路径段划分的前缀。DNS、TCP 和 TLS 仍分别校验，HTTP 权限不授予原始套接字，原始 TCP 授权也不会生成 HTTP 范围。不要给只需受限 HTTP 的不可信应用授权任意原始 TCP。
- [HTTP 客户端](../../tools/node-compat/http.cjs) 在解析地址前、获得连接并发出请求头前分别调用 [AppGateway](../../crates/cavetto-capability-gateway/src/app_gateway.rs) 复查。HTTP 与 HTTPS 共享这一路径，返回 3xx 时不自动跟随。托管路径拒绝无法核对目标的代理、自定义 lookup、createConnection 和 Unix socketPath。显式独立兼容测试宿主使用原有端点策略。HTTP/1 在写出请求头前绑定套接字，撤销 `network.http` 会关闭这些连接，不影响独立的 TCP 授权。已传输的数据和远端已执行的操作无法撤回。见 [原生权限测试](../../crates/cavetto-spidermonkey/tests/node_application.rs) 和 [Node 对照](../../tools/node-compat/http-scopes-interop.mts)。
- [HTTP/2](../../tools/node-compat/http2.ts) 在 DNS 查询前检查来源，原生端在建连时复核协议、主机、端口与 TLS 名称。每条流在提交时独立校验方法、URL、`Host` 和伪首部。托管客户端拒绝自定义传输和 CONNECT。撤权会关闭绑定的 HTTP/2 会话，包括等待关闭的会话和仍在途的流。见 [明文与 TLS 权限测试](../../crates/cavetto-spidermonkey/tests/node_server.rs) 和 [并行请求对照](../../tools/node-compat/http2-concurrent-interop.mts)。以上授权检查不覆盖原始套接字协议内容或 Web Fetch。
- **托管客户端的授权审计**。[开发宿主](../../crates/cavetto-dev-host/src/sm_host.rs) 把当前会话的 Evidence Store 传给 [`Runtime::set_node_http_evidence`](../../crates/cavetto-spidermonkey/src/native.rs)。每个新应用代次在激活时绑定一次审计目标，已有代次沿用原目标。审计配置不授予网络访问权。开发宿主默认仍调用 `configure_node_apps`，未配置 HTTP 范围。
- 绑定后，[网络网关](../../crates/cavetto-capability-gateway/src/network.rs) 在 HTTP、HTTPS 请求授权及 HTTP/2 来源和逐流授权时，尝试提交 `network.gateway.request`。记录包含规范化方法、来源（协议、主机、端口）、允许或拒绝及原因，不含 URL 路径、查询参数、请求头或正文。同一请求可能触发多次授权，网关前的参数错误可能不产生事件。记录反映授权决策，不能据此判断传输结果或请求数量。
- 审计记录按宿主进程和会话索引，保留应用代次。网关的 `current_span_id` 为空，[写入记录时](../../crates/cavetto-evidence-store/src/envelope.rs) 不包含 `trace_id` 或 `span_id`，无法关联宿主调用链。提交失败不改变授权结果，持久化可能缺失。此项仅按源码登记，未计入实测。

---

### 引擎专属接口的范围

按 Node.js v24.24.0 的 72 个内置模块核对，以下四个入口整体排除。带或不带 `node:` 前缀遵循同一规则。接口的子类、原型方法、常量和实验性开关也随所属入口排除。

| 入口 | 排除的能力 |
|---|---|
| `node:v8` | V8 堆和代码统计、快照、启动镜像、序列化格式、标志、GC、CPU 剖析、覆盖率、对象查询和 Promise 钩子 |
| `node:vm` | Context、Script、动态编译和执行、内存测量，以及实验性 Module、SourceTextModule、SyntheticModule |
| `node:inspector` | V8 Inspector 调试服务、Session、协议域、断点和远程调试 |
| `node:inspector/promises` | 同一调试服务的 Promise 接口 |

混合模块只排除下表中的引擎语义。每项通用功能的实现状态以[台账](node-api-ledger.md)为准。

| 接口 | 排除部分 | 保留目标 |
|---|---|---|
| `process` 与启动选项 | `versions.v8`、`debugPort`、V8 构建项和启动标志、Inspector、`report` 的 V8 堆细节、`--expose-gc` 与全局 `gc()` | 实例退出、事件、调度、通用资源统计和文件句柄回收 |
| `worker_threads` | `moveMessagePortToContext`、V8 代际堆/代码区限制、Worker 的 `getHeapSnapshot`、`getHeapStatistics`、`startCpuProfile`、`startHeapProfile` 的引擎数据 | Worker、消息、对象传递、CPU 使用量及生命周期 |
| `perf_hooks`、`trace_events` | V8 GC 分类、`NODE_PERFORMANCE_GC_*`、`v8` 与 `v8.*` 追踪事件 | 计时、观察器、应用追踪、事件循环指标 |
| `console` | Inspector 专用的 `profile`、`profileEnd`、`timeStamp` | 日志、断言、分组和计时 |
| `module`、`repl` | V8 编译缓存二进制格式、VM 上下文和 Inspector 求值 | 模块解析、加载语义、通用缓存行为和行编辑 |
| `util`、`util/types`、错误栈 | `isExternal` 的 V8 External 表示、V8 私有 CallSite、栈帧布局和引擎内部对象展示 | 类型判断、调用位置、错误码和应用可观察的异常行为 |
| `node:test`、调试及覆盖率工具 | V8 精确覆盖率、Inspector 采集、V8 启动快照和引擎命令行选项 | 测试执行、断言、报告和 Cavetto 自有 DevTools |
| 原生扩展与内部接口 | V8 C++、NAN、内部引擎绑定、私有调试协议和字节码 | 独立判断公开 JS API 的行为。Node-API 是跨引擎 ABI，当前项目另行排除 |

`SharedArrayBuffer`、`Atomics`、`WeakRef`、`FinalizationRegistry`、`structuredClone`、`async_hooks` 和 `AsyncLocalStorage` 仍在兼容范围内。Node 私有模块（如 `_http_common`）和官方测试辅助模块是另外的测试依赖。固定样本不移除任何文件，依赖引擎专属接口的测试单独标明，未执行的断言不计为通过。

### 原生实例退出

`process.exitCode` 只记录状态。显式 `process.exit([code])` 在当前 JS 实例同步触发一次 `exit`，终止脚本和后续任务，释放本实例资源并注销该代权限。`process.reallyExit([code])` 立即终止当前 JS 实例并释放本实例资源，不触发 `beforeExit` 或 `exit`，不等待后续任务，也不终止宿主进程或其他应用实例。宿主通过 `Runtime::node_exit_code(target)` 读取退出码，最终场景保留到关闭或重载。原生重载候选在启动时退出，不能顶替原实例，即使原实例已退出。Foundation 只挂载存活的提供方，恢复失败时回滚安装或启用状态，可选皮肤退出时回退到标准外壳。退出后不再投递消息，其他应用实例和宿主进程继续运行。嵌入式实例由宿主驱动，暂未模拟 Node 命令行在事件循环空闲时自动退出。

[异常终止对照](../../tools/node-compat/process-abort-interop.mts) 验证 Linux 下的 `process.abort()`。原生主线程只标记并终止当前应用实例，跳过退出监听器、异常捕获和后续任务。宿主通过 `NodeObserver::aborted()` 区分中止与普通退出码 134。只有以 `NodeEntry::Child` 启动的独立测试进程向自身发送 SIGABRT。父进程依次收到 exit 和 close，两个事件的退出码均为 null，信号均为 SIGABRT。

## 2. 阶段策略与密码学选型（R8–R13）

- **先做原生平台**。Linux 先跑快速回归，再在 Windows、macOS、Android 和 iOS 分别验证。Web 保留已有实现和回归，后续按浏览器能力评估。代理方案尚未选型。
- **RSA 实现**。各目标使用 RustCrypto 生成密钥，PKCS#1 签名使用其带随机源的标准接口。DER 导入、参数和私钥校验仍在原生密钥层执行。Linux 允许通过 PKCS#1 读取旧公钥元数据，只有通过校验的密钥可参加运算或转换为 CryptoKey。
- **诚实台账与固定分母**：对照样本固定在 `tools/node-compat/official-cohorts.json`，严禁靠删失败断言或把 `SKIP`/`导出同名` 算作兼容率。每次阶段推进同步更新 `api-ledger-policy.json`、[Node API 台账](node-api-ledger.md) 与 `docs/evidence/node-*.json`。

## 3. 在现有应用中启用

先在仓库根运行 `npm ci` 和 `npm ci --prefix tools/node-compat`。原生开发环境还需要 [Host 构建依赖](devtools-and-ci-runbook.md)。

```sh
npm run dev -- --node-compat=feed-reader
npm run preview:web -- --node-compat=feed-reader
npm run test:node:engine
```

- **开发入口**。Linux 和 Web Preview 在同一次构建中仅为所选目标写入 `node_compat`，保留现有源码映射和模块摘要。重复选项、空目标、SDK 项目模式与签名安装模式下的 Node 参数会报错。原生开发入口把所选应用传给宿主。独立包即使只传 `--node-compat`，也会在构建宿主前锁定所读应用名。原生宿主按实际加载的完整产物身份和构建配置核对选择，未选择时默认拒绝。重载以首次通过验证的产物身份为上限，不能从新清单扩大权限。
- **双端开发验收**。用 `--profile=debug --node-compat=feed-reader` 构建 Foundation 后，将相同参数传给 [Foundation 验收脚本](../../tools/e2e/run-foundation-cli.py)。桌面用 `--host`，Web Preview 用 `--web-bridge`。脚本只转交显式列出的应用，重启沿用原选择。安装场景单独使用未请求 Node 的发布包。
- **分发限制**。Foundation v1 签名格式无法保存 Node 运行要求。打包器拒绝带此要求的应用和皮肤。开发宿主的选项不会赋予已安装的包额外权限。
- **构建与加载**。可用逗号列出多个应用，单独传 `--node-compat` 会为全部选中目标启用。构建器将静态 npm 依赖打包进应用，`import` 与 `require` 共用每个实例的内建模块表。`createRequire` 可加载内建模块和应用私有文件系统中的 JSON。JavaScript 代码仍由构建器提前打包。`node:sqlite`、`node:test` 和 `node:test/reporters` 须带前缀。
- **宿主与权限**。manifest 的 `node_compat` 只表示申请。原生宿主须编译 `node-compat` 并调用 `Runtime::configure_node_apps`，由受信任的宿主按应用选择 `NodeConfig`。开发宿主使用 `NodeConfig::sandboxed`，只授予应用私有文件，[Foundation](../../apps/foundation/app.tsx) 使用 Core 安装分配的沙箱。网络目标、监听、DNS、UDP、服务端证书及外部命令须由宿主另外配置。就绪通知按应用和代次投递，宿主调用 `pump_node_ready` 处理完成事件，关闭或替换后的通知失效。
- **Worker**。使用 `npm run dev -- --node-compat=feed-reader --node-worker=./workers/index.ts` 为一个目标预打包入口，应用通过 `new Worker("./workers/index.ts")` 使用相同路径。入口受应用摘要保护，独立 SpiderMonkey 上下文提供子线程消息接口、原生密码接口和可打包的纯 JS 依赖。启动时 workerData 可嵌套普通数据、二进制缓冲区、共享内存和非对称密钥句柄。入口不接受运行时脚本。可运行的例子见 [应用](../../tests/node/application.ts) 和 [Worker](../../tests/node/calculator.ts)。
- Linux 上的 **Worker 双向消息**通过 `Worker.postMessage()`、`parentPort.postMessage()` 和已移交的 `MessagePort` 传递。普通消息先做[值与容量检查](../../tools/node-compat/thread-message.ts::packOrdinaryMessage)，再由 [SpiderMonkey](../../crates/cavetto-spidermonkey/src/spidermonkey/worker_data.rs::ClonePacket) 执行结构化克隆。支持 `undefined`、特殊数值、BigInt、普通对象、稀疏数组、Date、Map、Set、ArrayBuffer 和二进制视图，保留循环引用、重复引用和视图共享的底层缓冲区。预检深度上限为 64，同一底层缓冲区按完整容量计一次。每条编码后的消息连同内部封装、端口标记和错误记录最多 64 KiB。默认复制缓冲区，显式列入 `transferList` 的 ArrayBuffer 仅在成功入队后才与发送方分离。普通消息拒绝共享内存和密钥。文件和 BoundSocket 仍须显式移交。内部加载器和服务帧沿用各自协议。
- **内建错误对象**在普通消息中按[错误记录](../../tools/node-compat/worker-data.ts::restoreOrdinaryMessage)还原类型、消息、栈文本、`cause` 和 `AggregateError.errors`。原因与错误列表共用消息的引用关系和容量限制，可指回错误本身或引用同一移交端口。不支持自定义错误原型、改写的类型名称或上述字段的访问器。传递的是栈文本，接收方无法访问原引擎的栈对象。
- **端口移交**限于直接父子线程。启动时所有移交端口合计可带 16 条未读消息，队列中的消息不能再附带端口。仅这些排队消息可在启动时携带上述错误记录。`workerData` 和 `setEnvironmentData()` 的启动快照仍拒绝此类错误。队列与这两项数据共用启动限制，预检深度上限为 50，元数据最多 64 KiB，原生启动包最多 256 KiB。运行中移交要求待移交端口的队列为空。
- 普通 Worker 的输入队列容纳 16 条消息，单轮输出与服务帧合计最多 128 条、256 KiB。子线程的 [parentPort](../../tools/node-compat/child-port.ts::parentPort) 接受事件监听器和 `onmessage`、`onmessageerror` 属性。暂无消息监听时另存至多 16 条待交付消息，恢复监听后依次派发。超过上限时报告 `messageerror`，并归还丢弃消息中的移交票据。开始退出后，用户消息停止派发，服务回复和标准输出仍能收尾。
- **Linux 工作线程定时器**。普通预打包 Worker 支持全局计时函数、`timers`、`timers/promises` 和进程单调时钟。[工作线程](../../crates/cavetto-spidermonkey/src/node_threads.rs)在原收件队列中等待消息或最近的截止时间，两者都就绪时交替处理。每次唤醒只运行一个[到期回调](../../tools/node-compat/thread-timers.ts)。未引用的计时器不能独自延长线程寿命。内部模块加载器不接入该时钟。
- **HTTP 连接复用**。HTTP/1.1 Agent 按目标维护请求队列和空闲连接，支持 FIFO、LIFO、每个目标的连接数和总连接数限制。HTTPS 连接名称还区分 TLS 选项。代理路径不使用该池。使用 [HTTP 对照脚本](../../tools/node-compat/http-interop.mts) 在同一连接上执行两次 POST，验证异步上下文隔离、102 临时响应、请求和响应尾字段以及连接复用。
- **HTTP 已知差异**。HTTP/1.1 分块响应可发送未预先声明的尾字段，最多 100 个、16 KiB。原生连接连续请求的首部和尾字段在采集结果与 Hyper 解析结果一致时保留原始拼写和顺序。HTTP/1 响应保留应用指定的字段名拼写，响应字段顺序仍由 Hyper 决定。默认严格校验，显式 relaxed 模式只放宽普通字段值，尚未覆盖 llhttp 的全部宽松选项。应用通过 connection 事件交给服务器的 Duplex 支持单个普通请求，正文上限 1 MiB，不支持升级和请求流水线。HTTPS 监听身份由宿主提供，测试使用上游固定的 agent1 密钥和证书及 ca1 根证书。
- **HTTP/1 连接顺序**。明文监听器在接收连接后、调度请求处理前按顺序登记连接。TLS 仍在握手后登记，HTTP/2 保留独立会话流程。HTTP/1 连接接收后即可关闭。连续请求共享连接对象，响应结束时释放该次请求的绑定。手动关闭空闲连接会避开部分请求头和尚未刷完的响应。响应已刷完且未收到下一次请求的字节时，到达头部硬期限会静默断开。[双连接时序对照](../../tools/node-compat/http-accept-interop.mts) 保持首个请求未完成，在第二个请求进入处理器时核对连接事件数。
- **HTTP 连接关闭**。server.close 停止接受连接，等已有连接关闭后发出 close。保留服务器标识以便在此期间调用 closeAllConnections。原生 HTTP/1.1 在请求进行中读到对端写半关闭时为已排队的响应保留最多 100 毫秒，随后通知客户端断开。此时限有别于长期保留半关闭连接。响应完成时由 Writable 统一通知关闭，写入失败时回调收到原始错误。
- **回环连接**。宿主将 `listen` 和 `endpoint` 同时设为同一回环地址的端口 0 时，应用可连接自己当前代次仍在监听的端口。其他应用、其他代次和任意本机端口仍需单独授权。普通 HTTP 关闭允许正在发送的响应完成，撤权会中止连接。请求支持 AbortSignal。写满声明的 Content-Length 后可在调用 end() 前收到响应，连接仍限单个请求。服务端按检查间隔处理已解析请求的套接字空闲超时，异步关闭后释放定时器。底层读写仍受宿主期限约束。HTTPS 只协商 HTTP/1.1，证书和密钥必须匹配宿主配置，客户端验证证书链和主机名。TLS 由 rustls 提供。Linux 自有监听器的服务端身份和宿主信任配置为同一张自签名证书时，客户端精确匹配证书，校验自签名、用途、有效期和服务名称，握手验证私钥持有证明。其他连接使用 CA 链验证。即使传入 `rejectUnauthorized: false` 也会校验证书。此时 Linux 当前代自有回环服务可以使用宿主在 `NodeConfig.local_tls_aliases` 配置的精确名称映射。原始 SNI 保持不变，同时验证宿主指定的叶证书、证书链与映射后的名称。应用仍看到 `authorized === false` 和原始名称不匹配错误。
- **流式请求与本地套接字**。分块上传可在写入结束前接收响应，服务端按读取需求接收数据，总量上限 8 MiB。普通请求体缓冲上限 1 MiB。回环连接可绑定同族回环源地址。Linux 宿主可同时授予应用文件访问和 `NodeConfig.unix_listen` 指定的套接字路径。监听器固定父目录与套接字，应用只能连接当前代次拥有的监听器。关闭时检查文件身份，保留被替换的同名文件。
- **Worker 环境变量**。默认在创建时复制应用的 process.env。显式传入 env 对象会替换继承内容，并将值转成字符串。传入 worker_threads.SHARE_ENV 后，主线程和选择共享的工作线程同步读写同一份应用环境。Rust 仅在单次操作中持锁，不修改宿主进程环境。工作线程启动应用子进程时可传递调用时的虚拟环境快照或显式替换环境。

- **跨线程移交**。通过 Worker 启动参数的 transferList、Worker.postMessage 或 parentPort.postMessage 显式移交尚未使用的 BoundSocket。每次移交成功后发送端失效。普通 Worker 只能用移交来的句柄监听，也可返还或关闭句柄。仅提供 `fd` 或 `_handle` 监听时，普通 Worker 抛出 `EACCES`。关闭后保留的路径以宿主最近一次确认成功的监听为准。宿主确认 TCP 监听后，清除旧的 Unix 路径。连接销毁后，`socket.address()` 返回空对象，本地地址、端口和地址族均为 `undefined`。宿主按线程管理预留句柄、监听器和连接，使用原有的 Rust 网络实现。收发按需分块，每块最多 24 KiB，半关闭由子线程的双工流处理。线程退出时宿主释放剩余资源。子线程尚不能自行绑定端口或拨号。

- **预绑定套接字**。Linux 上 `process.platform` 和 `os.platform()` 返回 `linux`。构造 `net.BoundSocket` 时绑定端口或 Unix 地址。`server.listen(bound)`、`server.listen({handle: bound})` 和 `new net.Socket({handle: bound})` 都会接管原套接字。省略 `handle` 或将其设为 `null` 或 `undefined` 时，使用 `fd` 或 `_handle` 监听会使 Linux 主线程抛出 `ENOTSUP`。移交或关闭后再次取地址、取描述符或关闭会抛出 `ERR_SOCKET_HANDLE_ADOPTED`。宿主以 `NodeConfig.unix_bindings` 指定额外的应用内路径或以 NUL 开头的 Linux 抽象名称。抽象名称使用 Linux 网络命名空间。TCP 通配地址映射到已授权的回环地址。端口 0 授权只允许重用本代预留或近期释放的端口。撤销权限后，未移交的描述符可在应用不再执行 JS 时释放。`server.address()` 每次返回 TCP 地址副本，开始关闭即返回 `null`。Unix 监听关闭后只保留最近一次成功监听的路径。改用 TCP 后清除该路径，Node 则可能在 TCP 关闭后再次返回旧路径。
- [Buffer.copy 对照](../../tools/node-compat/buffer-copy-interop.mts) 覆盖复制范围、重叠视图、整段元素转换和部分字节复制。
- [readFile 标志对照](../../tools/node-compat/readfile-flags-interop.mts) 检查追加模式创建文件、排他打开、截断、权限和非法标志。非默认访问模式走既有的受限文件描述符服务。
- [readv 对照](../../tools/node-compat/readv-interop.mts) 检查向量与描述符错误的同步抛出、分段读取和失败回调中的原数组。
- [readFile 路径对照](../../tools/node-compat/readfile-path-interop.mts) 核对同步、回调、Promise 三种入口的字节路径、空路径、非法参数及预取消时序。路径仍受应用目录权限约束。[字节数组显示](../../tools/node-compat/inspect-typed-interop.mts) 单验默认列宽与截断。
- **缓冲区填充**。[Buffer.fill 对照](../../tools/node-compat/buffer-fill-interop.mts) 比较编码、范围、返回对象和重叠视图。字符串沿用现有编码器，视图使用底层字节。写入前按真实视图边界检查范围，即使实例覆盖了 length、byteLength 或 buffer，越界写入仍抛出 ERR_BUFFER_OUT_OF_BOUNDS。原生和 Web 共用实现。
- **目录和文件末尾**。[目录读取和 EOF 对照](../../tools/node-compat/readfile-directory-interop.mts) 覆盖 Linux 路径、描述符和 FileHandle。只读打开目录后，读取以 EISDIR 失败，缓冲区工厂收到的大小为零。以 r+ 打开目录时错误发生在 open。普通文件到达末尾后，重复读取返回空缓冲区或空字符串。沿用原有目录能力和描述符权限检查。
- **读取目标缓冲区**。[readFile 对照](../../tools/node-compat/readfile-buffer-interop.mts) 覆盖同步、回调、Promise 和文件句柄。传入视图或工厂时，在同一虚拟描述符上获取文件大小和读取内容，返回视图共享目标内存并保留未写入的字节。官方测试通过同一描述符的 fstat 完成回调注入零长度元数据，校验未知大小文件的实际读取和容量错误。读取仍受应用权限和原生文件服务字节预算约束。Web 未注册文件系统。
- **文件描述符**。[对照用例](../../tools/node-compat/descriptor-interop.mts) 检验关闭后各操作的错误、重复释放、编码检查、回调时序及向量读写的返回字段。Unix 上用定位读取保持文件游标。传给原生文件服务的位置仍限于 JavaScript 安全整数范围。官方测试需要第二个可读文件时，测试驱动在应用沙盒的虚拟执行路径写入当前 JS 引导程序，宿主可执行文件不对应用开放。
- **文件路径**。原生 `process.chdir` 只改变应用内的虚拟工作目录。Unix 的 `chmod` 可设置私有子目录和单链接普通文件的所有者权限。`access` 在应用根内按实际文件权限检查。Linux 使用对应的 `O_DSYNC` 和 `O_SYNC`。`fs.promises.mkdtempDisposable` 清理时使用创建时的绝对路径。
- **密码接口**。摘要支持 SHA-3、Whirlpool 和可变长度 SHAKE。HKDF、PBKDF2 接受固定输出摘要。AES-XTS 限单次更新。GCM 支持 12–16 字节标签，短标签要求 12 或 16 字节 IV。WebCrypto 支持 ChaCha20-Poly1305、32/64/128 位 AES-CTR 计数器和部分对称密钥 JWK，拒绝重复的 `key_ops`。ECDSA 支持 P-256、P-384、P-521 和 secp256k1 的 SHA-2 及 SHA-3 256/384/512 位摘要，支持 DER 和 IEEE P1363 签名。Linux 支持生成带有 SHA-2、同摘要 MGF1 和盐长度约束的 RSA-PSS 密钥，SPKI 与 PKCS#8 回读时保留参数。导入的 RSA-PSS 密钥可通过纯 Rust 的 superboring 指定独立的 SHA-2 MGF1 摘要。负数或过大的盐长度仅允许查看公钥元数据。受限密钥的隐式盐长度验签支持参数声明的最小值及默认签名长度。Linux 通过 ed448-goldilocks-plus 支持 Ed448 签验和 X448 密钥协商，Ed448 不支持非空 context。普通 RSA 密钥的 PKCS#1 v1.5、PSS 和 OAEP 支持 SHA3-256、SHA3-384、SHA3-512，使用这些摘要时导出 JWK 省略 alg。WebCrypto 的 PSS 操作要求提供 saltLength，超出密钥和摘要允许的长度时签名报 OperationError，验签返回 false。RSA-OAEP 可单独指定 MGF1 摘要，RSA 生成和运算限制在 2048–4096 位。WebCrypto 可导入导出 1024 位 RSA 密钥。RustCrypto bp256 支持 brainpoolP256r1 密钥生成和 SPKI、PKCS#8、SEC1 格式转换，签验和协商尚未接入。密钥导出及 `KeyObject.from` 要求可提取。共享缓冲区作为输入时读取快照。
- **签名和验签**。流式参数校验失败保留已写入的数据。Ed25519 和 Ed448 要求一次性签验，流式调用报错后仍可换用合适的密钥。X25519 和 X448 用于密钥协商，尝试用它们完成签验会报错并释放流状态。一次性 `sign` 和 `verify` 使用这两类密钥时，同步调用抛错，异步调用只向回调传递一个错误对象。
- **Linux 密钥和密文格式**。支持从 PEM 证书读取公钥，支持对普通 RSA 密钥使用 `privateEncrypt` 和 `publicDecrypt` 执行 PKCS#1 签名恢复。`raw-public` 和 `raw-private` 支持 P-256、P-384、P-521、secp256k1、Ed25519、X25519、Ed448 和 X448。Linux 通过 RustCrypto 的 dsa 库读取传统 PEM、PKCS#8、SPKI，签验限标准 2048 或 3072 位参数和 SHA-256。可读取旧 DSA 公钥的元数据。RustCrypto 提供 AES Key Wrap、AES-ECB、DES-EDE3-CBC 及更多 GCM IV 长度。AES-OCB 支持 96 和 128 位标签。Linux 还支持显式指定 AES-128-ECB 的 PKCS#8 加密私钥 PEM 和 DER 读写，使用 PBES2 和 PBKDF2-HMAC-SHA256。
- **原生共享内存和密钥**。Node 实例启用 SharedArrayBuffer 和 Atomics。Node 密码接口将支持的共享输入复制到有界快照，随机填充显式写回目标视图。WebCrypto 的 `sign` 和 `verify` 拒绝共享缓冲区和共享视图。HMAC 验签提交时同时复制消息和标签，Rust 任务仅返回匹配结果。直接传给 structuredClone 的 CryptoKey 在当前实例内共享原生句柄，算法和用途的可见属性独立，保留不可导出约束。workerData 在同一进程中使用 SpiderMonkey 结构化克隆传递缓冲区，非对称密钥在各自的句柄表中保留用途和导出限制。
- **独立脚本和嵌入应用**。定时器的 ref、unref 和 refresh 影响原生引用计数。官方样例驱动在连续两轮无待处理工作后调用实例内的 process.exit，检查退出码、回调计数、警告和退出断言。退出时实例回收未显式关闭的文件描述符。驱动仍检查退出后及关闭后的资源计数。嵌入应用不会因为定时器取消引用而自动退出。
- **TLS 公开接口**。checkServerIdentity 独立检查已解析证书的 DNS、IP 和备用名称，支持国际化域名、通配符与 CN 回退。TLS 握手仍由 Rustls 验证证书链和主机名。Linux 上，`tls.Server` 只向正在监听的 TCP 端点同步 SNI 上下文、默认身份和票据配置。关闭后所做的更新留到下次监听。升级已有 TCP 连接时，作为 `handle` 另传的有效 `BoundSocket` 仍归调用方。已持有预留的 `TLSSocket` 调用 `connect({socket})` 升级另一条连接会同步抛出 `ERR_INVALID_ARG_VALUE`，仍可用原预留重试。`tls.connect()` 在返回前同步失败时，只尝试释放本次已接管的预留。回收失败不覆盖原异常。SecureContext 支持工厂和构造器，客户端通过上下文传递 CA，仍须匹配宿主授权。协议版本、曲线、会话票据和密码套件等参数可校验类型，尚未完整接入单连接协商。getCiphers、默认密码套件和 getCertificateCompressionAlgorithms 反映实际 Rustls 构建。默认 ring 构建返回九个套件，证书压缩列表为空。

- **地址规则**。BlockList 支持单个和批量地址、范围、子网、CIDR、删除、清空和 JSON 导入导出。IPv4 与对应的映射 IPv6 使用相同的地址位。同一实例内单独或嵌套克隆时，包装对象独立、规则共享。未覆盖跨线程共享。规则顺序可能与参考端不同。SocketAddress 的 IPv6 flowlabel 超过 20 位时抛出 RangeError，参考端在边界输入处触发了进程断言。完整上游 SocketAddress 文件依赖私有绑定，公开行为在 [双端对照](../../tools/node-compat/events-interop.mts) 中单独核验。
- **套接字生命周期**。Tokio 将本地端点随连接事件传给应用。TCP 关闭后保留对端和已读写字节数，重连时重置。大块写入按 1 MiB 分批发送，最后一次确认后调用写回调。bufferSize 仅统计尚未交给宿主的 JavaScript 缓冲数据。原生端 [套接字对照](../../tools/node-compat/socket-interop.mts) 校验 TCP 状态、地址、计数、UDP 事件、缓冲区大小以及 TTY 原型方法。应用未连接真实终端。
- **UDP 同步接口**。bindSync 立即返回本地地址，connectSync 立即设置远端，listening 与 connect 事件在 nextTick 分发。通配地址只覆盖本实例的回环端点。宿主为本实例配置相同的 127.0.0.1:0 收发端点并显式开启 dual_stack_loopback 时，增加独立的 [::1]:0 范围。固定对端不扩展。发送时同时匹配同代实例、地址和端口。每个本地 UDP 接收端最多保留 32 条已发送但尚未交付的记录，内容计入队列字节配额。发送端关闭后仍按来源和内容匹配，每次接收只消费一条记录。socket2 提供收发缓冲区、TTL、广播与组播选项，成员管理限回环接口，加入组播组不扩大允许收发的地址范围。IPv4 已对照指定来源及普通成员的加入与退出。IPv6 指定来源成员操作返回 ENOTSUP。
- **网络拦截**。TCP 客户端和服务端、UDP 连接、发送与接收分别应用地址规则。宿主授权检查仍然独立。对端没有发送数据便关闭连接时，在空读缓冲区推进 EOF，保留尚未读取的数据。
- **事件对象**。[Event 和 CustomEvent 对照](../../tools/node-compat/custom-event-interop.mts) 检查构造参数、伪造接收对象、派发顺序、取消和不同展开深度的检查输出。官方用例使用宿主已有的事件构造器，未暴露私有模块给应用。
- **事件取消和异步迭代**。[清理时序对照](../../tools/node-compat/event-cleanup-interop.mts) 检查重复注册、分发期间移除、一次性监听器与取消信号。EventTarget 在每次带信号注册时安装独立的弱引用回调，移除监听器不提前清除信号上的回调。events.on 的迭代器在 return、throw 和取消时清理资源，throw 同步校验错误，下一次或已等待的 next 接收错误。测试适配层只对指定的上游文件提供私有监听器视图。
- **事件监听器**。[listenerCount 对照](../../tools/node-compat/listener-count-interop.mts) 覆盖同一函数重复注册、一次性包装函数、符号事件及移除后的计数。[监听上限对照](../../tools/node-compat/event-limits-interop.mts) 检查原生 EventTarget 在创建时保存默认值、AbortSignal 的初值 0、多目标更新、导出符号和参数错误。[超限警告对照](../../tools/node-compat/event-warning-interop.mts) 核对 Linux 上进程异步收到的 11 条警告。EventEmitter 按事件的监听器数组去重，原生 EventTarget 按对象去重，重设上限可再次触发。AbortSignal 的 abort 事件默认不限，显式设置后检查注册数量。
- [取消监听对照](../../tools/node-compat/events-abort-interop.mts) 验证 `addAbortListener` 的注册、释放和微任务时序。普通监听器或 `onabort` 阻止传播时，受保护的监听器仍收到同一事件。
- **事件等待**。[events.once 对照](../../tools/node-compat/events-once-interop.mts) 覆盖事件参数、错误与取消后的监听器释放、无效目标和选项的 Promise 拒绝、已取消信号及原生 EventTarget。先注册的普通取消监听器调用 stopImmediatePropagation 后仍须取消等待。test-events-once.js 原先出现未处理的 Promise 拒绝，修复后单独双端通过。
- **事件构造与注册**。[CustomEvent 对照](../../tools/node-compat/custom-event-interop.mts) 验证原生 Node 模式下的 detail、继承、构造错误及取消行为。[注册对照](../../tools/node-compat/event-registration-interop.mts) 核对函数和对象监听器、捕获标志、重复与单次注册、分发期间移除、AbortSignal 和接收者错误。Web 保留浏览器事件实现。
- **监听器快照**。[getEventListeners 对照](../../tools/node-compat/get-listeners-interop.mts) 核对原生 EventTarget 去重、捕获标志、对象身份、一次性监听器、数组副本、AbortSignal 和非法目标。官方 test-events-static-geteventlisteners.js、test-events-on-async-iterator.js、test-events-customevent.js 依赖未提供的 internal/event_target 私有符号，无法打包，未计为通过。
- **诊断通道**。[同步追踪对照](../../tools/node-compat/tracing-channel-interop.mts) 核对通道参数、绑定替换、嵌套存储顺序、无订阅时的直接调用、订阅后的结果和异常。转换函数抛错时保留原上下文并把异常交给下一次 nextTick。单独运行 9 个官方文件，不改变固定组和扩展组分母。
- **输入分行**。[readline 对照](../../tools/node-compat/readline-lines-interop.mts) 验证非终端和 xterm 按 U+2028 和 U+2029 分行，TERM=dumb 的终端保留字符。用例包含跨块 UTF-8、相邻分隔符、U+0085 和尾行。[终端流](../../tools/node-compat/readline-terminal-interop.mts) 在接口重开后保留未解码的 UTF-8 字节。原始模式只调用应用输入流提供的方法。[显示与补全](../../tools/node-compat/readline-display-interop.mts) 对照宽字符、组合字符、未指定列数的列表和异步结果。[光标对照](../../tools/node-compat/readline-cursor-interop.mts) 验证错误优先级、背压和空流回调。
- **Web Preview 的内建模块**。[模块查找](../../tools/node-compat/module-builtins.ts)只识别当前宿主已注册的名称。Web 的 `process.getBuiltinModule()` 与 `require()` 共用可用模块和 `node:` 前缀规则，查不到时前者返回 `undefined`。[应用进程](../../tools/node-compat/pure-process.cjs)提供事件、异步警告和虚拟参数。Web 与 Linux 普通 Worker 在运行 Promise 作业前先排空 `nextTick()`，作业队列清空后再处理新登记的回调。内部加载器保留自己的协议。
- **Web 的常量与错误码**。`node:constants` 的数值、`os.constants` 与 `util` 的系统错误查询共用 [Node 24 的固定数值表](../../tools/node-compat/linux-constants.json)。文件标志、信号和错误码可用于比较，不赋予宿主操作权限。默认 TLS 套件仍仅在 Linux 根据实际提供方公布。
- **Web 时间线**。[Web 的 perf_hooks](../../tools/node-compat/web-performance.ts) 与全局共享 `performance`、标记、测量、资源条目和观察者，支持 `timerify()`。时间线、`process.hrtime()`、`hrtime.bigint()` 和 `uptime()` 复用 [Worker 单调时钟](../../tools/node-compat/process-clock.ts)。实际精度由浏览器提供。观察者通过 Immediate 在微任务清空后收取记录。Web 与 Linux 普通 Worker 可在本域创建直方图和滑动窗口，通过 `timerify(fn, {histogram})` 记录耗时。导入、导出、原生事件循环统计、延迟监测及依赖宿主的高级统计留在 Linux 主域。
- **Web 定时器**。启用 Node 的 Web Preview 提供全局计时函数、`node:timers` 和 `node:timers/promises`。每个 Worker 维护一份[截止时间队列](../../tools/node-compat/local-timers.ts)，最多保留 16,384 项。[浏览器](../../platforms/web/cavetto-spidermonkey.js)按下次截止时间唤醒已激活的实例。页面节流可能推迟执行。隐藏的应用保留截止时间，卸载或重载时取消原实例的唤醒。引用状态不改变页面寿命。
- [Worker 回调](../../crates/cavetto-spidermonkey/src/spidermonkey/web_timers.rs)与输入经同一队列串行执行。每次最多处理 64 个已到期的回调，每个回调之后处理微任务。回调内新建的计时任务从下一轮开始执行。
- **Web 压缩流**。Linux 与启用 Node 的 Web Preview 均在全局和 `node:stream/web` 提供同一组 `CompressionStream`、`DecompressionStream` 构造器，支持 `gzip`、`deflate`、`deflate-raw` 和 `brotli`。每条流的输入和输出各自累计不超过 8 MiB。写入按顺序执行，读取端背压会暂停后续写入，关闭时完成校验，取消时释放状态。解压要求一个完整成员，拒绝截断和尾随字节。两端均可从模块导入 `ReadableStreamTee`。
- Linux 通过[异步 Rust 任务](../../tools/node-compat/web-codec.ts)复用编解码状态。Web Preview 的前三种格式沿用 [pako](../../tools/node-compat/web-portable-codec.ts)。[流式压缩适配器](../../tools/node-compat/web-codec-stream.ts)在启动时接管并移除 WASI 私有绑定，缺少绑定时构造器会拒绝 `brotli`。每个 Worker 最多同时处理两条 Brotli 或 Zstd 流，标准流与 `node:zlib` 共用这两个槽位，首次非空写入或空流关闭时才分配状态。超限返回 `ENOBUFS`。Web 标准压缩流的编码质量固定为 4，`lgwin` 固定为 20。完成、取消或出错时释放状态，丢弃流后的垃圾回收可触发清理。
- **Web 流转接**。`Readable.fromWeb()`、`Writable.fromWeb()` 和 `Duplex.fromWeb()` 共用[流适配器](../../tools/node-compat/stream-from-web.ts)。读取按需拉取，写入遵循写入器的背压。销毁时取消未结束的读取并中止未结束的写入。双向流默认不保留半开连接。
- 对 Web 流调用回调版或 Promise 版 [`finished()`](../../tools/node-compat/stream-promises.cjs::installWebMethods) 时，适配器复用 `fromWeb()` 或调用方的读取器（含 BYOB）、写入器持有的 `closed`，不会加锁或读取数据。释放仍活动的锁后可继续跟踪接替它的端点。没有可观察的锁时，适配器在下一次微任务复查，允许同轮调用 `getReader()` 或 `getWriter()`。
- 若复查时仍无锁，`finished()` 使用[已确认的结束或错误记录](../../tools/node-compat/web-stream-control.ts::WebControl)。例如写入端完成关闭后可报告成功。中止请求到达底层写入端后，适配器等待清理结束并保留最初的中止原因。读端请求关闭时，队列里仍可能有待读数据。无法确认终态时报告 `ENOTSUP`。传入 `signal` 可取消等待。管道启动前拒绝已锁定或重复的 Web 写入端。
- [字节流对照](../../tools/node-compat/stream-web-bytes-interop.mts) 核对 Readable.toWeb 与 Duplex.toWeb 的 BYOB 读取、剩余字节、结束、取消和源错误。Duplex 的 readableType 与旧别名 type 共用适配器。
- [双工流对](../../tools/node-compat/stream-adapters.ts)的非空写入等待对端读取，写入结束等待对端的可读侧结束。提前销毁时释放挂起的写入、结束回调和监听器。
- **异步管道**。Linux、Web 与普通应用 Worker 的 [`stream/promises.pipeline()`](../../tools/node-compat/stream-promises.cjs) 在最后一段为函数时消费其异步输出，保留 Promise 返回值。带选项的管道仍由原有流库处理取消和 `end`。回调版管道返回的可读输出由调用方消费。
- [双工流生命周期对照](../../tools/node-compat/stream-duplex-pair-interop.mts) 核对读写端错误传播、提前结束、销毁时待处理的写回调，以及异步释放期间的异常和事件顺序。
- [流消费](../../tools/node-compat/stream-consumers-interop.mts) 对照六个消费入口的锁定流拒绝、读取器释放与迭代器覆盖。Blob.stream() 和 Readable.toWeb() 使用与 stream/web 相同的可读流构造器。
- [流状态](../../tools/node-compat/stream-state-interop.mts) 对照可读、可写及双工流的事件顺序与默认编码。暂停状态使用普通空函数验证。调用动态函数构造器的上游用例仍受宿主策略限制。构建时只调整固定依赖中唯一匹配的代码，匹配失败即终止构建。
- [剪切与撤销](../../tools/node-compat/readline-kill-interop.mts) 对照两个入口的按行删除、Ctrl+Y 粘贴、Meta+Y 轮换、撤销、重做与光标位置。另以官方终端测试对照分组补全和提问中断。测试打包器只向相应用例提供控制序列和宽度工具，应用加载器不暴露内部模块。
- **行编辑与历史**。两个入口共享编辑器和历史记录。[按键与导航](../../tools/node-compat/readline-navigation-interop.mts) 区分原始字符串和解码按键，[按词操作](../../tools/node-compat/readline-words-interop.mts) 核对 Ctrl 和 Meta、空格、标点与代理对。[历史对照](../../tools/node-compat/readline-history-interop.mts) 验证限长、去重、数组引用与事件顺序。[写入队列](../../tools/node-compat/readline-actions-interop.mts) 覆盖自动提交、回滚、写回调与同步异常。[提问](../../tools/node-compat/readline-question-interop.mts) 覆盖回答、重叠调用、取消及输入结束时的回调与 Promise 状态。[提示符](../../tools/node-compat/readline-prompt-interop.mts) 核对应用输出流写入和光标位置。[清行对照](../../tools/node-compat/readline-clear-interop.mts) 核对清空半行、空历史导航与换行两侧的空写入。多行重绘、撤销重做与复杂表情仍待验证。
- **异步资源**。AsyncLocalStorage 的名称、EventEmitterAsyncResource 的资源引用和 Domain 的成员属性与 Node 的原型描述符对照。执行监听器时切换到创建资源的上下文，调用结束后恢复原上下文。Linux 和 Web Preview 使用[同一队列](../../tools/node-compat/async-context.cjs)派发微任务。启用钩子或存在异步存储时，公开的 `queueMicrotask` 产生 `Microtask` 事件，Web 的 `nextTick` 只登记一次 `TickObject`。Linux 的文件和 DNS 回调、文件监听也接入资源生命周期。尚未覆盖所有原生资源和 Promise。
- **取消信号转移**。在同一上下文通过 structuredClone 或本地消息端口转移已标记的 AbortSignal。已取消的信号立即复制原因，后续取消异步通知接收方。[双端对照](../../tools/node-compat/events-interop.mts) 检查循环引用、重复引用、Map、Set 和原因副本。未支持跨线程转移。
- **异常捕获**。nextTick 和宿主事件批次中逸出的同步异常先通知 uncaughtExceptionMonitor，再交给捕获回调或 uncaughtException。首次加载 domain 与设置回调互斥。反向加载冲突 `ERR_DOMAIN_CANNOT_SET_UNCAUGHT_EXCEPTION_CAPTURE` 在 `test-domain-set-uncaught-exception-capture-after-load.js` 中定位到首次加载模块的命名函数。启用源码映射后显示原始文件位置。[重复加载对照](../../tools/node-compat/domain-stack-interop.mts) 验证后续加载保留首次调用位置。其他栈帧仍可能与 Node 不同。Linux 主域另行投递 `unhandledRejection` 与 `rejectionHandled`。把未处理的 Promise 拒绝自动转换为未捕获异常的策略、入口脚本顶层异常和命令行崩溃选项未接入。
- **字节与文本**。Buffer 支持 ASCII、Latin‑1、UTF‑8、UCS‑2、十六进制、Base64 和 Base64URL 的分段读写。StringDecoder 跨块保存未完成的字节。两端运行同一份 [编码对照脚本](../../tools/node-compat/encoding-interop.mts)，比较短写、越界、非法输入、代理对、BOM、File 属性与本地消息端口的 ArrayBuffer 转移。跨线程转移与嵌套 File 尚未验证。
- **解码结束与取消**。[UTF-8 解码器](../../tools/node-compat/text-encoding.ts) 在流式调用中保留未完成的字符和 BOM。空块和已转移视图不会强制结束流。正常关闭时刷新残留字节，默认输出替换字符，启用 `fatal` 时报告解码错误。取消读取或中止写入时不补发字符。用 [Node 双端对照](../../tools/node-compat/encoding-interop.mts) 核对结束、取消和中止时的待读请求。
- **二进制分片**。[Blob 和 File](../../tools/node-compat/binary.ts) 按 Node.js v24.24.0 的顺序读取视图的 `buffer`、`byteOffset` 和 `byteLength`，在请求切片前固定范围。所有分片准备完成后才接管切片结果。共享存储需要复制。[字节校验](../../tools/node-compat/byte-view.ts) 使用类型化数组的内部范围，拒绝 DataView。可运行 [视图对照](../../tools/node-compat/buffer-arraybuffer-interop.mts) 核对校验器。
- **内存条件**。SpiderMonkey 上下文的堆上限为 64 或 128 MiB。上游 `test-string-decoder.js` 的常规分支单独验证，未执行需要超过 1.75 GiB 可用内存的超长字符串分支。该文件不计入扩展通过数。
- **SQLite**。只打开内存数据库。应用主线程和每个预打包 Worker 各自按需启动一个独立线程管理最多 64 个内存数据库，主库页合计至多 64 MiB，每库最多 8 MiB 和 64 个会话。会话从创建时起跟踪主键变更。应用变更集时，SQLite 在[同一次写入](../../crates/cavetto-spidermonkey/src/node_tasks/sqlite.rs)中依次向 JavaScript 请求过滤和冲突决策。回调中禁止重入。写入前按原授权读取主库日志模式。无法读取或禁用了回滚日志时拒绝写入。日志检查、两类回调和最终提交共用 200 毫秒时限。过滤、冲突回调抛错或超时会回滚本次写入，JavaScript 抛出的原值会传回调用方。Worker 内支持同名表隔离、序列化、反序列化和 SQL 函数回调，不共享主线程的连接、文件权限或备份目录。主线程备份先生成主库快照，进度按页数分批通知，最终由文件适配器写入授权的应用目录。活跃写事务中的备份、附加库、原生扩展和文件数据库尚不支持。反序列化要求先关闭会话并结束事务。官方文件锁测试 `test-sqlite-timeout.js` 需要跨连接打开同一个文件，尚未通过，不计入扩展回归。
- **SQLite 回调**。自定义标量、聚合、窗口函数与授权回调通过同步消息回到创建它们的应用线程，累加器和异常对象都保留在原 JavaScript 环境。允许从函数中查询同一库的其他语句，嵌套最多 8 层。禁止重入正在执行的语句，授权回调内禁止操作该库。用户授权不能绕过宿主的文件或扩展限制。新建内存库支持在生成列中调用确定性函数，反序列化导入的库保持非可信模式。普通迭代器在第一次 `next()` 时打开有界游标，逐行解码。读尽、提前返回或行解码失败时释放游标。回调内的嵌套迭代仍使用有界结果。订阅查询诊断后，`exec()` 按已完成的语句报告，遇到错误停止。活动游标的耗时在结束时结算，单位为纳秒。
- **Linux 端的 `node:zlib`**。[Brotli 和 Zstd](../../tools/node-compat/zlib-native.cjs) 提供同步、回调和增量 Transform 接口。每次写入都复用同一份[原生编解码状态](../../crates/cavetto-spidermonkey/src/node_tasks/codec_stream.rs)，按顺序处理 `flush()`、`finishFlush` 和读取端背压。两种格式均支持字典、`reset()` 和 `rejectGarbageAfterEnd`。同步和回调接口在 `info: true` 时返回结果及处理该输入的引擎，`bytesWritten` 统计实际消费的输入字节。重置保留原配置、字典和累计资源限制。Zstd 支持连续帧，压缩时按 `pledgedSrcSize` 核对输入总长度。每条流的输入含字典与输出分别累计上限 8 MiB。同一任务宿主同时保留至多 8 条流，结束、销毁或应用代次退出时释放。部分调优参数尚未接入。
- **原生限制**。文件监听以快照轮询，同一应用的 unlink 操作会暂存最多 256 个不同相对路径，下一次授权快照后才通知。其他短时变化仍可能合并。UDP 限明确授权的回环端点对。配置同一回环地址且两端端口均为零时，发送目标限本实例已绑定的 UDP 套接字。Resolver 通过显式配置和授权的 UDP 端点进行记录查询，不读取系统域名服务器，不支持 TCP 回退。DNS 正向和反向查询分别检查主机名和 IP 授权。
- **外部命令**。Linux 支持预授权的 `spawn`、`execFile`、`exec` 及同步版本。命令行只解析字面量和引号，`exec` 不启动 shell。宿主为每个别名固定可信 ELF 文件及参数，不允许 shell、自定义环境或标准输入。`maxBuffer` 超限时保留已收取的两路输出前缀。已启动进程的 `execFile` 回调在退出后的关闭阶段收到具体流名和截断内容。每路输出上限 256 KiB，完成后交付。宿主须审查程序的全部副作用及输出，子进程仍以宿主系统身份运行。
- **目录和文件流**。只读目录沿用应用私有文件描述符表和权限生命周期。Dir 的异步操作按顺序执行，异步读取期间同步读取或关闭会报错。文件流支持显式描述符、FileHandle、可替换的文件系统回调、部分写入、向量写入和关闭前刷盘。默认读流直接使用 Rust 返回的字节。状态时间属性按需创建，尚未验证 bigint 文件状态。
- **HTTP/2**。Rust h2 处理 h2c、TLS ALPN、流量控制和重置。客户端可先发送 Expect 请求头，按顺序接收 1xx、最终响应、数据帧与尾字段。每流客户端请求及响应正文各限 256 KiB。服务端支持同源 GET 和 HEAD 推送，应用最多同时推送 16 路，客户端每父流最多接收 16 路推送。CONNECT 触发应用事件，未监听时返回 405，不自动转发。自连接模式允许同时监听 16 个回环端点，固定监听授权仍限一个。套接字测试通过共享的 kTimeout 键读取会话计时器，不向应用公开 internal/timers。应用可通过 `performServerHandshake`、`createConnection` 和服务端 `connection` 事件提供 Duplex。最多绑定 32 个会话，每个方向每次交付至多 16 KiB，写入回调确认后再推进。内存流不申请网络权限。原生 TCP 和 TLS 连接仍检查原有授权。服务端可通过 `respondWithFile` 和 `respondWithFD` 读取应用目录内文件，按范围分块返回。路径模式关闭自行打开的描述符，传入的描述符由调用方管理。完整会话控制和管道文件响应仍待补齐。
- **HTTP/2 设置**。Linux 的客户端、监听服务和应用传入的 Duplex 在握手时把 `settings` 交给 Rust h2。头表上限 4096 字节，接收帧和字段列表各限 32 KiB，服务端并发流上限 32。客户端可设置 `enablePush`，服务端可开启 `enableConnectProtocol`。[控制帧观察器](../../crates/cavetto-spidermonkey/src/node_hpack/settings.rs)按方向匹配 SETTINGS 与 ACK。对端确认后更新 `localSettings` 并调用回调，本端确认对端参数后更新 `remoteSettings`。流的 `pushAllowed` 同时检查会话状态和对端设置。
- **HTTP/2 会话控制**。[会话](../../tools/node-compat/http2-settings.ts)支持 `setLocalWindowSize()` 调整连接窗口。动态 `settings()` 可单独调整流初始窗口，服务端也可单独开启扩展 CONNECT。h2 每次只发送一份待确认设置。最多排队 10 份更新，销毁时取消未完成的回调。其他动态字段、组合更新和握手自定义编号返回 `ENOTSUP`。
- **扩展 CONNECT**。直连会话在对端启用扩展 CONNECT 后才发送协议元数据。[发送端](../../crates/cavetto-spidermonkey/src/node_io/http2.rs)将 `:protocol` 交给 h2，保留方案、路径和目标名称。[接收端](../../tools/node-compat/http2-compat.ts)将这些伪头交给应用。目标名称只作消息元数据。请求复用原有连接，宿主不代为转发，托管 HTTP 网关继续拒绝 CONNECT。响应先结束时，应用仍可用 `end(data)` 完成有界上传。
- 显式调用 HTTP/2 请求流的 `close(code, callback)` 时，[客户端](../../tools/node-compat/http2.ts::ClientStream)与[服务端原始流](../../tools/node-compat/http2-compat.ts::dispatch)先置 `closed` 和 `rstCode`，清除空闲超时，再对仍开放的写端发出 `aborted`。每条流的[关闭诊断](../../tools/node-compat/http2-diagnostics.ts::trackStream)只发布一次。回调仍监听双工流的 `close` 事件。客户端撤销排队请求，对已打开的请求流提交指定的重置码。提前关闭收到的推送流只停止该路推送，接收端不能指定推送重置码。
- 服务端写端仍开放时，`close(0)` 请求 `NO_ERROR` 重置。已排队的 DATA 先等写入回调，正在读取请求的调用方仍可消费缓冲数据。若调用前已开始 `end()`，零码关闭保留正常结束路径和尾字段。宿主在原有 15 秒上传时限内排空剩余请求，不能保证另发重置帧。若在 `end()` 已排队、底层响应尚未结束时调用 `close(8)` 或 `destroy()`，仍按流的重置码释放未完成的响应。
- 客户端、服务端与应用提供的双工流共用[空闲超时通知](../../tools/node-compat/http2-timeout.ts::setIdleTimeout)，读写进展会刷新计时。客户端原生请求仍限 15 秒。
- **HTTP/2 PING**。[会话探测](../../tools/node-compat/http2-ping.ts)通过 [h2 的 PingPong](../../crates/cavetto-spidermonkey/src/node_hpack/ping.rs) 发送 `ping(callback)`，对端确认后返回往返毫秒数和实际发送的 8 字节。收到对端 PING 并送出确认时发布 `ping` 事件。载荷由 h2 选择，指定自定义载荷返回 `ENOTSUP`。
- **HTTP/2 首部**。支持对象和扁平数组形式的请求与响应首部，跟踪 sentHeaders、sentInfoHeaders、sentTrailers 和 endAfterHeaders。显式指定的 :authority 只影响已授权连接上的请求元数据，不改变拨号目标。Rust h2 负责协议和字段校验，simoom-hpack 并行读取原始顺序与 never-indexed 标记。每连接最多保留 128 组待取元数据，压缩块上限 64 KiB，字段列表上限 32 KiB。超限或无法同步解码时，元数据可能不完整。发送端只在单个 16 KiB 帧内调整可移动的字段，保留动态表更新及引用顺序。
- [错误字段对照](../../tools/node-compat/assert-error-fields-interop.mts) 检查 assert 与 assert/strict 共用的顶层错误字段比较、符号键、非枚举字段、负向断言和嵌套 throws。官方 assert-deep 在代理异常的引擎文案处仍失败。嵌套 Error 和自定义消息中的原生堆栈也未对齐。
- [同步加载追踪对照](../../tools/node-compat/module-diagnostics-interop.mts) 检查 Linux 显式 Node 模式的 createRequire 和 Module.require。每次调用分别发布 start 和 end，失败时先发布 error。同一调用共用一个上下文，并保留结果或错误的对象身份。[打包入口对照](../../tools/node-compat/main-trace-interop.mts) 另验显式注册的 .cjs 主入口。构建器将该入口对已注册内置模块的直接 require 调用交给实例加载器，保留原始标识符与父文件。其他依赖的静态打包引用仍未覆盖。默认模式和 Web 的解析规则不变。
- [动态加载追踪对照](../../tools/node-compat/module-import-trace-interop.mts) 覆盖原生加载器和显式打包的 CommonJS 主入口。两者共用加载器转换，主入口从运行时文件名确定父 URL。HTTP 的裸名与 `node:` 名称共享命名空间，每次请求保留原标识符，失败按 start、end、error、asyncStart、asyncEnd 发布。Linux 另验四个官方模块诊断用例。
- Linux 的 TLS 服务端在握手完成后对没有待写数据的连接正常调用 destroy 时，经已有关闭流程发送 close_notify 并等待宿主确认。错误和未完成写入保持原有处理，客户端仍报告异常截断。官方 `diagnostics-channel-net-client-socket-tls` 验证套接字实例和关闭流程。
- [TCP 诊断对照](../../tools/node-compat/net-diagnostics-interop.mts) 和 [HTTP/1 诊断对照](../../tools/node-compat/http-diagnostics-interop.mts) 在 Linux 上分别检查客户端、服务端的事件顺序、实例和退订。HTTP 请求套接字继承 net.Socket，连接与传输仍由 Hyper 管理。另跑官方 diagnostics-channel-net、diagnostics-channel-http-server-start 和 diagnostics-channel-http，最后一项在参考端需要解析无效域名，可能超时。
- [HTTP/2 诊断对照](../../tools/node-compat/http2-diagnostics-interop.mts) 验证 Linux 回环请求的事件顺序、原始流对象、正文编码和关闭状态，也核对已取消请求在创建时的状态与错误原因。另跑 18 个官方诊断文件，覆盖推送流、错误和批量写入。测试仅为这些指定的文件开启现有的回环监听权限，应用权限不变。
- **HTTP/2 双工流验证**。关闭监听和外部连接权限，在 Node.js 24 和 SpiderMonkey 上比较协议前言、两个 POST 请求的流编号、20,000 和 40,000 字节正文、响应和双方关闭。另测 `test-http2-sensitive-headers.js` 未通过，原始首部数组及 sentHeaders、敏感字段标记仍有差异，未计入扩展组。
- **HTTP/2 双工流验证**。关闭监听和外部连接权限，在 Node.js 24 和 SpiderMonkey 上比较协议前言、四个 POST 请求的流编号、20,000、40,000 和 60,000 字节完整正文、192 KiB 上传的提前拒绝、响应和双方关闭。第三个请求在服务端接收完整正文前结束响应。第四个请求未读取正文即返回 400，客户端保留拒绝响应。已开始读取的请求继续按需接收，直至正文结束、取消、撤权或上传总时限到期。另测 `test-http2-sensitive-headers.js` 未通过，原始首部数组及 sentHeaders、敏感字段标记仍有差异，未计入扩展组。
- **诊断报告**。Linux 的 process.report 支持配置、快照和应用私有目录写入。报告通过既有 Rust 资源接口读取 CPU 和内存，列出应用侧的套接字、监听器与定时器。excludeEnv 隐藏应用环境，excludeNetwork 移除网络接口列表。宿主进程环境、V8 堆、原生堆栈和共享库清单不在报告内。信号触发仅限应用事件，未捕获异常仅覆盖宿主事件回调与 nextTick。reportOnFatalError 仅保存配置。上游配置用例的启动参数由测试入口映射到相应公开属性，未验证 Node CLI。
- **客户端上传**。无显式 Content-Length 的非空请求体使用分块传输。套接字保留写入视图并按最多 1 MiB 一片的方式交给 Rust。首个响应提前结束时，仍有积压写入的连接不会被复用。固定长度的客户端请求仍有限额，服务端的接收限额不变。
- **进程身份**。Linux 仅允许独占一个进程的宿主显式选择 `NodeEntry::IsolatedCredentials`。此时 `setuid`、`seteuid`、`setgid`、`setegid`、`setgroups` 和 `initgroups` 经 Rust nix 改变整个进程的身份，包括 I/O 线程。不能与其他应用共享进程，也不继承子进程启动授权。普通宿主对有效的修改请求返回 `EACCES`，Worker 不提供这些修改入口。测试程序只在外层设置 `BENCH_CREDENTIALS=1` 时选择独占模式，使用独立进程对照本机身份、名称查询、非法参数和权限错误。Node 24.24.0 在 Linux 对 `initgroups(-0, 0)` 触发内部断言，宿主把负零按零处理，不复现进程崩溃。
- **进程替换**。Linux 独占应用宿主显式选择 `NodeEntry::IsolatedExec`，由宿主提供替换回调。仅允许通过 `process.exec.fixed` 授权的 `/cavetto` 和完整参数。示例宿主通过 `BENCH_EXEC_ARGV` 指定入口与参数，使用 Rust 的 `CommandExt::exec` 替换原进程，保持 PID 和应用目录。应用环境和参数通过匿名文件传递，宿主环境不会从应用导入。替换后的实例没有再次替换进程的权限。原先仅有一个有效的本地监听时，宿主可重新授权这个端口，端口来源为原生监听记录。未授权的路径在查找文件前返回 `ERR_ACCESS_DENIED`，任意原生程序及目标不存在时的 ENOENT 终止行为仍未覆盖。见[进程替换对照](../../tools/node-compat/process-execve-interop.mts)。
- **Linux 集群**。仅专用宿主可显式设置 `NodeEntry::ClusterParent`，示例入口同时指定 `BENCH_CLUSTER=1` 与 `BENCH_NODE_ENTRY_ARGV`。每次 `cluster.fork` 沿用固定入口、参数校验、进程配额与撤权机制。工作进程使用独立目录和环境，不能继续派生进程。每条 Unix 顺序包通道传送至多 64 KiB 的 JSON 帧，接收队列每路至多 16 个待处理数据帧。额外管道复用该通道，不向应用开放宿主文件描述符。
- **独立集群主进程**。Linux 宿主可另选 `NodeEntry::ClusterSupervisor`，示例入口以 `BENCH_CLUSTER_PRIMARY=1` 和 `BENCH_NODE_ENTRY_ARGV` 指定完整参数。仅允许用 `spawn` 启动固定入口，前三路 stdio 忽略、第四路用于 IPC。该模式同时最多一个主进程和一个工作进程，两者共用独立进程组，超时和撤权均终止整组。主进程只能使用相同入口和参数派生工作进程，工作进程没有派生权限。没有消息或断开监听时，上行 IPC 不单独延长主进程寿命。
- **集群监听**。示例宿主另以 `BENCH_CLUSTER_LISTEN=1` 授权工作进程监听回环临时端口。允许回环自连接的两端可以通过通道传递真实监听器引用。连接端按内核地址核对，权限检查和进程有效期仍适用。普通 TCP 监听成功后，工作进程在 `listen` 回调结束后通知主进程，随后才执行通过 `on` 追加的 `listening` 监听器。若回调中关闭监听或断开通信，则不发通知。Unix、预绑定、独占和 `reusePort` 监听不发通知。当前仅覆盖单个监听器的父子互连，不支持通用句柄传递或多个工作进程共享端口调度。见[集群进程对照](../../tools/node-compat/cluster-fork-interop.mts)。
- **固定子程序**。Linux 宿主可显式选择 `NodeEntry::Programs`，用完整参数数组匹配预打包程序，沿用已有子进程协议、权限、撤销和输出限制。它不给子进程或 Worker 授予再启动权限。[打包工具](../../tools/node-compat/precompiled-programs.cjs) 接受宿主预先指定的 `-e` 或 `--eval` 字面量，可指定 CommonJS 或 ESM。[打印命令对照](../../tools/node-compat/child-print-interop.mts) 覆盖固定 CommonJS 的 `-pe` 表达式。打包器也识别 `-p` 和 `--print`，需要最后一条语句是表达式。只解析已注册内置依赖，运行时不编译传入文本。未覆盖通用 Node CLI、异步顶层 await 和任意脚本。
- **应用子进程**。原生 `process.execPath` 为虚拟路径 `/cavetto`。Linux 专用宿主可用 `NodeEntry::Parent` 指定打包源和完整参数，允许 `spawnSync`、`spawn` 和 `child_process.fork` 启动独立的 SpiderMonkey 进程。默认关闭。宿主必须实现 `--node-compat-child` 启动协议。子进程使用独立临时目录，不继承启动权限和网络授权。标准输出先写入临时文件，经大小和权限检查后再交付到应用文件描述符。输出在进程结束后交付。普通应用重入不支持共享文件偏移、任意脚本路径或 IPC。
- **工作线程启动应用子进程**。Linux 上的预打包 Worker 允许通过 spawnSync 和 execFileSync 启动宿主指定的应用入口，参数必须与授权一致。主线程和工作线程共用四个进程名额。每轮仅单独计算已启动子进程的原生等待时间，累计最多五秒，JavaScript 执行预算不变。工作线程仍不能启动外部程序或异步子进程。专用宿主需在启动应用前读取并移除临时目录下可选的 environment.json，将字符串键值对填入 NodeConfig.env。操作系统环境保持清空。

- **Linux 应用子进程引导**。仅为宿主授权的应用重入复用 Node 引导脚本的 Stencil。父代在私有临时目录生成缓存，启动时将缓存链接到本次子进程的独立目录，始终传递宿主提供的源码。专用宿主必须使用该私有目录作为子进程状态根，不能从应用可写目录加载引导缓存。引导与应用分别校验，遵守[运行时的缓存与执行边界](runtime-and-core.md)。临时目录创建或链接失败时仍可从源码启动。宿主从 NodeObserver 的 entry_bootstrap 读取引导命中、编译和失效次数，以及本次引导的解码尝试次数 `last_decodes` 和脱敏缓存失败记录 `last_cache_failures`，从 entry_cache_error 读取首次创建或传递失败的操作和错误类别。撤权后不交付在途子进程的输出。

- **进程和线程**。子进程与预打包 Worker 的 ref 和 unref 会更新宿主活动任务计数。同步执行只阻塞调用线程，Tokio 继续处理超时、管道与撤权。工作线程的逻辑名称通过启动数据传入。
- **原生 Web 接口**。全局 fetch、Headers、Request、Response 复用 node-fetch 2 和应用的网络授权，response.body 仍为 Node 流。
- **同一实例内的结构化克隆**。Linux 和启用 Node 的 Web Preview 通过[已有结构化克隆入口](../../tools/node-compat/blob-storage.ts)复制内存 Blob、File 和 DOMException。Linux 与 Web 的同域克隆可复制 SocketAddress 和 BlockList，普通直方图的副本共享同一份测量数据。滑动窗口不可克隆，跨线程消息不携带直方图。拒绝包含文件读取能力的 Blob。普通数据属性、数组、Map 的键和值、Set、错误的 `cause` 以及已中止信号的原因可以与消息中的其他位置共享对象，保留重复引用和循环。
- [转移信号](../../tools/node-compat/signal-transfer.ts)须由 `util.transferableAbortController()` 创建或经 `util.transferableAbortSignal()` 标记，并在转移列表中显式列出。克隆后源信号的真实中止会通知接收端。手动派发名为 `abort` 的事件不会中止副本。转移列表还支持可转移的 ArrayBuffer，未实现通用端口转移。
- [克隆前检查](../../tools/node-compat/clone-policy.ts)沿数据属性收集宿主对象，避免重复调用源对象的 getter。仅由访问器临时产生且没有其他可见引用的嵌套宿主对象可能失去原类型。这里的支持不扩大 Worker 消息允许传递的类型。
- 在普通对象、数组、Map 和 Set 中，如果已识别的宿主值带有可枚举的扩展属性，[克隆适配器](../../tools/node-compat/clone-projection.ts)以私有状态恢复宿主值，不复制其附加方法。若原生 Error 的 `cause` 是对象，或图中含有 AggregateError，则沿用引擎的克隆路径，以保留原有错误语义和引用。此时附加的不可克隆值仍可能令序列化失败。
- **Web**。WASI 启用 `node-compat-web` 并按 manifest 加载 Web 引导代码。[注册表](../../tools/node-compat/builtin-registry.json)列出 54 个模块名（含别名）。[构建器](../../tools/node-compat/build.cjs)排除 10 个需要原生服务的入口，Web 可导入 44 个。静态导入不可用模块会在构建阶段被拒绝。
- **受限导出**。Web 的 CommonJS 与 ESM 共享构建器的 `webExports`。其中 `net` 提供地址解析与规则，`http` 提供常量和字段校验，`http2` 提供常量与 SETTINGS 转换，`tls` 提供身份检查与 ALPN 编码。这些接口均不创建网络连接。`worker_threads` 提供本地端口、广播、锁、环境数据和线程信息，不启动原生线程。
- **仅限原生的入口**。Web 不提供 `fs`、`fs/promises`、`https`、`dns`、`dns/promises`、`dgram`、`node:sqlite`、`child_process`、`cluster` 和 `wasi`。各端已实现的操作与限制见[兼容性台账](node-api-ledger.md)。

### 文件、网络与事件的实现边界

- **文件所有权**。Linux 的文件队列保留 8 个执行位。普通等待项最多 256 个，数据总量最多 8 MiB。另有 128 个关闭等待位，供宿主持有的文件和内建文件流使用。流销毁先等已提交的读写返回，再刷新并关闭文件。应用提供的文件描述符或自定义接口继续走原来的关闭路径。[排队规则](../../tools/node-compat/file-queue.ts)和[流所有权](../../tools/node-compat/fs-handles.cjs)共同限制这条路径。
- **文件替换**。Linux 的 `cp` 替换普通文件时，先在目标目录的[私有暂存文件](../../crates/cavetto-spidermonkey/src/node_tasks/copy_file.rs)中准备数据与属性，复核身份后重命名。外部进程仍可能在最后一次核对与重命名之间修改目标。目录监听按原始字节区分名称，`encoding: "buffer"` 可保留非 UTF-8 文件名。
- **HTTP**。Linux 的[共享服务端](../../tools/node-compat/http-server.cjs)按监听代次绑定取消信号和关闭回调。HTTP 和 HTTPS 可接管预绑定的 TCP 或 Unix 套接字，保留 HTTP 校验选项。明文和加密 HTTP/2 只接管 TCP 套接字，保留 `SETTINGS`，不支持 Unix 监听。`ref()`、`unref()` 使用已有宿主引用，`getConnections()` 统计本服务持有的传输连接，包含关闭后的排空阶段。HTTP/2 同一连接的多个流只记一次。应用自有 Duplex 的 HTTP/1.1 客户端可处理满足升级条件的 101 响应。代理及托管连接不走此交接路径。
- **普通 Worker**。Linux 的普通 Worker 可对移交的文件句柄调用 `readLines()` 与 `readableWebStream()`，复用应用的 readline、事件等待、监听上限与参数解析接口。不能借此访问新的文件路径或终端。加载器使用单独的导入清单。服务帧和释放票据有各自上限，计时器名额耗尽时可借后续普通调度轮重试。链路完全静默时可能延迟。
- **Web 流**。Linux 和 Web 的[适配器](../../tools/node-compat/web-streams.ts)通过已捕获的控制器转发取消。独立克隆分支中的一端出错不会直接取消另一端。未捕获的外部控制器和任意 TransformStream 的单端中止仍有限制。

### 回归入口

`npm run test:node:engine` 包含引导代码构建、专用 TypeScript 检查、应用加载、异步与权限测试。普通模式可运行 `cargo test --locked --manifest-path crates/cavetto-spidermonkey/Cargo.toml --test runtime`。完成 `npm run build:node` 后，还可分别运行以下宿主和浏览器测试。

```sh
cargo test --locked -p cavetto-foundation-host --features node-compat
cargo test --locked -p cavetto-dev-host --features node-compat --lib sm_host
CAVETTO_NODE_WEB=1 bash tools/build-core-web.sh
python3 tools/node-compat/web-browser.py
```

Web 测试需要 WASI SDK、Playwright 和 Chromium。固定的 142 个上游样例独立统计 Node 参考结果与 SpiderMonkey 结果，执行方法见 [兼容测试说明](../../tools/node-compat/README.md)。

### Linux 公开接口盘点

以 Node.js v24.24.0 的公开接口为准，排除以下划线开头的私有模块和上文四个引擎入口。提交 `fa05715d` 记录了当时的扫描结果。使用 [runtime-gaps.mts](../../tools/node-compat/runtime-gaps.mts) 在应用实例中检查 54 个模块的 1371 个顶层名称，别名及常量各自计数。当时注册模块从 49 个增加至 54 个，未找到的顶层名称从 658 个减少至 20 个。

该次扫描的差异表保留混合模块的引擎相关名称。当时已找到的导出中有 13 个原型成员待核对，部分成员定义在实例上。另将尚无构造函数的原型成员记入 `blockedPrototypeMembers`，在顶层导出出现后再直接扫描。生成参考快照时先加载公共 tls 入口，避免 Node 的私有模块循环依赖导致 SecureContext 和 createSecureContext 未初始化。可读的同名导出类型均一致。名称和类型不能证明行为完全一致。

[逐项计划](../../tools/node-compat/api-worklist.csv) 以提交 `991c145` 的 87 个名称差异为基线。提交 `fa05715d` 时，54 项已补齐名称，12 项按范围排除，21 项尚缺名称（12 个顶层名称、9 个原型成员）。提交 `6a31cba7` 更新了同一份清单，75 项已补齐名称（50 个顶层名称、25 个原型成员），12 项按范围排除，表中没有标为“尚缺名称”的条目。这些数字只统计清单中的名称状态，不代表当前版本的运行时扫描结果或行为验收结论。P1 覆盖密码接口，P2 覆盖文件系统与模块，P3 覆盖进程与 Worker，P4 覆盖 TLS，P5 覆盖诊断、工具和剩余行为复测。阶段可并行验证。原固定样本中暂缓的 13 项按测试文件统计，不计入名称分类。

使用 `check-worklist.py runtime-gaps.json --remaining remaining.csv` 导出含依赖项的清单。两个 DH 构造函数现在可以直接扫描。`DiffieHellman` 的 8 个原型成员和 `DiffieHellmanGroup` 的 6 个原型成员均已找到。当前没有等待顶层导出的原型路径。P1 名称已齐，密钥封装仍有算法及 WebCrypto 行为待补。

- [内置模块 ESM 同步对照](../../tools/node-compat/esm-interop.mts) 在 Linux 比较预打包的命名绑定、默认导出、命名空间和两种模块名。`module.syncBuiltinESMExports()` 刷新已绑定名称，删除的值变为 undefined，新增属性不扩展命名空间。Web 在浏览器中另测刷新与还原。
- [JSON 包解析对照](../../tools/node-compat/module-resolution-interop.mts) 验证应用目录下的包入口、嵌套路径、目录索引、失效入口回退、清单错误和缓存身份。`createRequire` 的 `resolve(id, {paths})` 支持按给定目录解析相对请求，裸包名优先匹配最近包作用域中的同名导出，再向上搜索 `node_modules`。`module.runMain` 的 JSON 文件与包入口对照核对主模块身份、与 `createRequire`/`registerHooks` 共享缓存及缺失或无效入口重试。
- [JSON 包导出](../../tools/node-compat/module-exports.ts) 支持包入口、精确子路径、单星号模式、嵌套条件、数组回退与 `null` 屏蔽。条件按清单声明顺序匹配，`registerHooks` 可向后续解析传递条件数组。首个有效目标确定后，文件缺失不会改选数组中的其他条目。目标和真实路径都必须是包内明确命名的 `.json` 文件，禁止转入嵌套 `node_modules`。脚本仍限构建时预打包的入口。
- [包内导入](../../tools/node-compat/module-json.ts)从调用模块所在的最近包读取 `imports`。`#` 请求与包自引用共享有效父模块检查，支持精确键、单星模式、条件、数组回退和屏蔽。目标限包内相对 JSON 文件，未命中不会继续查找父包或运行脚本。显式写入 `require.cache` 的已注册裸内置名不影响带 `node:` 前缀的请求和 `process.getBuiltinModule()`。
- [主脚本入口对照](../../tools/node-compat/main-script-interop.mts) 在同一原生 Node 目标上测试两个显式预打包的入口。先用包目录，再用文件路径调用 `module.runMain`，每个入口只执行一次。CJS 同步执行并共享主模块缓存。ESM 在测试中的 Promise 回调之后、setImmediate 之前执行。[构建边界测试](../../tools/node-compat/main-build-interop.mts) 覆盖路径、重复注册和符号链接。构建时使用 `--node-compat` 和可重复的 `--node-main=./file.cjs` 或 `--node-main=./file.mjs`。尚不支持运行时脚本文本、顶层 await、通用 ESM 模块图和 WASI 脚本入口。
- [编译缓存互通对照](../../tools/node-compat/compile-cache-interop.mts) 在 Linux 对照首次启用、重复启用、禁用、路径冲突和刷新。在授予应用文件权限后，宿主按产物和虚拟目录隔离入口缓存。冷启动、两次热启动、换目录、改源码和再次启动依次命中 0、1、1、0、0、1 次。应用不能读取或提供字节码。在拒绝应用文件权限时确认写入报 EACCES、显式启用返回 0 但不产生缓存目录且刷新无返回值，`BENCH_CACHE_DIR` 只映射到应用可见的 `NODE_COMPILE_CACHE`；两端脚本先在被指定为缓存根目录内创建标记文件，启用后读回确认保留。默认启动与权限保持不变。
- [TypeScript 文本转换对照](../../tools/node-compat/strip-types-interop.mts) 在 Linux 使用原生 SWC 53 和 Amaro 1.1.11 的默认选项。对照 Node 24.24.0 的 36 组源文本和 17 组转换输入，检查空白、注释、枚举、无效语法、选项错误、sourceURL 和内联源码映射。`module.stripTypeScriptTypes` 只返回文本，不加载或执行结果。
- [原生扩展边界对照](../../tools/node-compat/addon-interop.mts) 在 Linux 分别用 Node 24 的 `--no-addons` 和未授权原生扩展的 `--permission` 对照。应用内 `createRequire` 可解析实际存在的 `.node` 文件，包括直接路径、隐式扩展、包 main 和目录 index，优先查找 JSON。加载时调用 `process.dlopen`，默认在读取参数前抛出 `ERR_DLOPEN_DISABLED`。加载失败清除模块缓存。应用重写该 JS 函数可返回导出对象，不能为宿主增加原生代码权限。未提供 Node-API 二进制加载，未验证允许插件时的系统链接器错误。
- [异步加载钩子对照](../../tools/node-compat/module-register-interop.mts) 在 Linux 对照 `module.register` 的两种签名、初始化数据、异常传播、内部线程、钩子顺序和缓存。对单个原生 Node 目标重复指定 `--node-loader=./hooks.mjs` 预打包钩子。登记时同步等待独立 Worker 的初始化结果，最长 750 毫秒。先到的其他消息按原序交还事件循环。加载器占用一个 Worker 名额，沿用 JSON 消息预算。动态导入可加载内置模块、预打包的模块和钩子返回的 JSON，不能编译运行时传入的 JavaScript。静态导入仍在构建时解析。Web、MessagePort 转移和任意 npm 包解析暂未覆盖。
- [同步加载钩子对照](../../tools/node-compat/module-hooks-interop.mts) 核对 `module.registerHooks` 的后注册先执行、上下文传递、短路、重复注销与错误传播。`createRequire` 可处理内建重定向和虚拟 JSON，支持共享缓存、显式删除、解析失败清理及重试。直接调用 `Module.prototype.load` 加载 JSON 时不自动写入缓存。已有静态导入、任意 CommonJS 与 ESM 源码及异步加载钩子尚未接入。WASI 仅验证内建模块透传和虚拟 JSON。
- **SIGINT 追踪**。`util.setTraceSigInt` 和 `sys.setTraceSigInt` 共用一个开关。Linux 独占进程选择 `NodeEntry::IsolatedSignals`，由宿主在创建任何线程之前阻塞 SIGINT 并保持默认处置。Rust 使用 signalfd 接收信号，已有监听器时唤醒事件循环。没有监听器时按信号退出，开启追踪后先通过 SpiderMonkey 中断在 JS 所属线程读取至多 10 帧，最多等待 250 毫秒，空闲时只输出中断提示。普通宿主拒绝接管信号，Worker 禁止调用。测试程序仅在外层设置 `BENCH_TRACE_SIGINT=1` 时选择该模式。[对照脚本](../../tools/node-compat/trace-sigint-interop.mts) 向单独启动的进程发送真实 SIGINT。
- `util.getCallSites` 与 `sys.getCallSites` 共用一个函数。[原生调用栈](../../crates/cavetto-spidermonkey/src/spidermonkey/call_sites.rs) 读取当前线程的 SpiderMonkey SavedFrame，不解析错误堆栈字符串。[双端对照](../../tools/node-compat/call-sites-interop.mts) 核对 1 至 200 帧的边界、16 组参数错误、空原型、脚本标识及入口源码映射。Worker 和 WASI 另验帧字段。入口以外的动态脚本和 Node 命令行 TypeScript 转换未覆盖。
- `util.markPromiseAsHandled` 与 `sys.markPromiseAsHandled` 共用一个函数。SpiderMonkey 在所属线程核验原生 Promise，再用 `SetAnyPromiseIsHandled` 通知已有拒绝跟踪器。该路径不读取用户的 `then` 或构造函数，也不创建派生 Promise。[主线程和 Worker 对照](../../tools/node-compat/worker-services-fixture.cjs) 验证别名、已拒绝、待决、重复标记及非 Promise 参数。WASI 另验已拒绝的 Promise。
- [KEM 对照](../../tools/node-compat/kem-interop.mts) 在 Node 与 SpiderMonkey 之间双向验证 `crypto.encapsulate` 和 `crypto.decapsulate` 的同步及回调形式。Rust 的 hpke 处理 P-256、P-384、P-521 和 X25519，ml-kem 处理 ML-KEM-512、768 和 1024。上游密钥生成和 KeyObject 测试另行覆盖导入、导出及格式错误。X448、RSA-KEM、WebCrypto 封装与混合算法仍待实现。
- [有限域 DH 对照](../../tools/node-compat/dh-interop.mts) 让 Node 和 SpiderMonkey 分别生成密钥，在 MODP14 至 MODP18 五个组上交换公钥并比较共享密钥的摘要。RustCrypto 负责素数检测、生成与模幂，私钥保存在应用的 Rust 密钥表。支持 8 个命名组、显式参数和按位数生成。12 个上游用例覆盖重复生成、前导零、编码、视图、组名和错误。用例中查询参考提供方版本的分支按实际 DH 能力选择，不向应用写入版本号。未验证所有自定义参数，生成大素数仍受原有 30 秒预算限制。
- [目录对照](../../tools/node-compat/directory-interop.mts) 核对三种缓冲区大小、递归读取、符号链接、原始字节和关闭行为。Unix 下用 Buffer 访问非 UTF-8 文件名时，解码后仍执行相同的虚拟路径组件检查。打开时仍取受限快照，链接、监听和非 UTF-8 父目录尚需扩展核验。
- `async_hooks.asyncWrapProviders` 提供固定版本的 68 个标识。枚举表不代表每种资源都已接入生命周期钩子。
- 单独运行 `test-net-boundsocket.js`。当前云主机允许普通用户绑定端口 1，原版 Node 不能触发该文件预期的 EACCES。在使用默认低端口权限的独立 Linux 网络命名空间中，原版 Node 和应用都以普通用户身份通过原文件。见[复跑命令](../../tools/node-compat/README.md)。
- 新增的 [510 个上游用例](../../tools/node-compat/official-extra.mts) 与 142 项固定样例分开执行，涵盖 Worker 线程 CPU 统计、TLS 发送分片、48 个 HTTP/2 兼容层文件和 20 个握手、背压与文件响应用例、13 个 HTTP/2 首部及尾字段用例、9 个字段与状态校验、会话销毁和优先级弃用用例、诊断报告配置、HTTP 与 HTTPS Agent、HTTP 请求和响应、断言、转码、Buffer、File、增量解码、Web 文本编码、取消信号转移、异常捕获、目录句柄、文件状态、文件读写流、模块搜索路径、Source Map 配置、地址规则、异步资源、TCP 重连与计数、流量类别、连接重置及监听器与套接字引用、UDP 同步接口、引用计数、套接字选项和组播成员、域、Web 压缩流、文件 Blob、文件系统、网络、URL、MIME、环境变量、进程资源、系统信息、控制台、差异比较、主进程配置、TLS 主机名检查、ALPN、会话超时与选项校验、Worker 线程名、共享环境、子进程环境继承、跨线程移交预绑定套接字、消息端口、DOMException、Base64、终端输入、REPL 命令和编辑补全、WASI 参数校验、资源计时、直方图、函数计时、进程内测试运行器、广播、定向消息、锁诊断、WebSocket 导出、HTTP 转发、文件链接、所有权、Utf8Stream、SQLite 事务、列元数据、参数绑定、自定义函数、聚合、授权与配置等。测试适配器提供公共断言辅助函数和虚拟路径，上游用例源码保持原样。仅测试适配器把 _http_agent、_http_common 和 internal/http 映射到运行时使用的 Agent、校验标志及 kOutHeaders，不注册为公开内置模块。
- [子进程信号对照](../../tools/node-compat/process-kill-interop.mts) 使用隔离的入口子进程核对 `process.kill` 的默认信号、数字信号、存活查询、错误以及退出与关闭顺序。原生端只按当前应用发起的活动启动编号转发 SIGTERM、SIGKILL、SIGINT 和 SIGHUP。信号 0 查询该编号是否仍登记，完成事件先清理登记再通知应用。未开放宿主 PID 或进程组。
- [reallyExit 对照](../../tools/node-compat/really-exit-interop.mts) 在 Node 24 与原生应用上比较静态启动脚本的 `process.reallyExit` 退出码与 `process.exit` 基线，覆盖省略参数、整数、字符串转换、小数、负数、零、回绕和监听器改写退出码；核对 `exit`、`beforeExit`、Promise 任务及调用后的代码未执行，并确认零退出场景的 PASS 结果在终止前已写入。
- [进程对照](../../tools/node-compat/process-interop.mts) 核对 `process.allowedNodeEnvironmentFlags` 的 287 个不同名称、包含重复别名的 291 次枚举和 1732 个输入。集合的 keys、values 和默认迭代器指向同一函数。与 Node 不同，keys 和默认迭代器是实例自有属性，集合类的原型未冻结。该集合描述 Node 24 的参数，实际宿主仍只识别已接入的选项。`config` 以冻结对象提供宿主信息，`mainModule` 描述预打包入口，`moduleLoadList` 记录预加载的公开模块。原版与应用的 `test-process-config.js` 均因缺少 config.gypi 跳过，单独检查了只读属性和目标架构。
- `process.finalization` 使用按实例隔离的弱引用，支持单次注销、按对象注销和退出回调。独立脚本在宿主确认空闲后触发 beforeExit，监听器可以继续安排工作。Worker 在 beforeExit 触发后运行微任务，再检查端口监听和待办服务，确认空闲后才触发 exit。常驻应用空闲时保持运行。新增 5 个官方用例，另在两端运行 4 个未修改的退出脚本及 Worker 隔离检查。依赖强制垃圾回收的脚本尚未验证。
- [提供方对照](../../tools/node-compat/crypto-provider-interop.mts) 核验非 FIPS 模式、参数类型、属性描述符和 DEP0093。Rust 构建不提供 FIPS 模式或 OpenSSL 自定义引擎。启用请求返回 ERR_CRYPTO_FIPS_UNAVAILABLE，Worker 设置模式返回 ERR_WORKER_UNSUPPORTED_OPERATION，加载外部引擎返回 ERR_CRYPTO_CUSTOM_ENGINE_NOT_SUPPORTED。与启用了相应提供方的 Node 构建存在能力差异。
- [PKCS#12 对照](../../tools/node-compat/pkcs12-interop.mts) 检查 Node 官方 11 份 PFX 文件，包括私钥及证书的 DER 摘要、证书链顺序、错误口令、内容篡改与无私钥容器。普通容器使用 p12-keystore，PBMAC1 的 PBKDF2-HMAC-SHA256 和 32 字节认证密钥组合由 ring 验证，再用 RustCrypto 读取 PBES2 数据。返回第一把私钥的 Rust 句柄并用公钥匹配证书。该能力不代表 FIPS 认证。未覆盖其他 PBMAC1 组合或非 UTF-8 口令。
- [素数对照](../../tools/node-compat/prime-interop.mts) 覆盖同步及回调、bigint 和二进制输入、安全素数、默认和显式余数。RustCrypto 负责素性检查。长任务在候选或检查批次之间核对 30 秒预算，二进制输入沿用宿主 8 MiB 总量限制。
- [Worker 栈大小对照](../../tools/node-compat/worker-limits-interop.mts) 在 Linux 验证父子线程的 `resourceLimits.stackSizeMb`、默认 4 MiB、显式 6 MiB、忽略非数字、快照隔离与退出后清空。线程按配置分配原生栈，保留 SpiderMonkey 所需的 2 MiB 系统栈下限，属性报告请求值。V8 堆和代码区参数不适用。
- [Worker 线程 CPU 对照](../../tools/node-compat/worker-cpu-interop.mts) 在 Linux 的工作线程内调用 `getrusage(RUSAGE_THREAD)`，按微秒返回用户态和内核态累计时间或相对差值。通过内部服务通道采样，单个 Worker 最多挂起 64 次查询。退出时拒绝未完成的查询。已核对同步参数错误、负载下的读数增长、并发查询与退出错误。
- [Worker 标准流对照](../../tools/node-compat/worker-stdio-interop.mts) 使用同一预打包入口比较二进制往返、默认输出、80,000 字节写入、连续 18 次 64 KiB 写入、短消息突发、输入结束和退出监听器的输出。`Worker.stdin` 仅按选项启用，两个输出流默认转发到应用内的标准流。三个流共用线程内部服务帧，每帧原始数据至多 24 KiB，每路同时只发送一帧。接收流能继续读取时确认，写入完成后由 Writable 推进下一次写入。自然退出时，宿主在 beforeExit 和 exit 后各给微任务一次执行机会，等待最后的输出确认，再由父端结束输出流。旧版预打包 Worker 的布尔检查点只接受一次。断开时以 EPIPE 结束未完成的输入。调用方仍须遵守写入背压。
- [Worker 对照](../../tools/node-compat/worker-services-interop.mts) 验证预打包的固定源码入口、退出码和待执行密码任务的取消。显式退出在同步通知 exit 监听器后终止当前 Worker，即使从 Promise 中退出，后续任务也不能继续投递消息或修改共享环境。自然退出仍排空监听器加入的微任务。监听器中显式退出可更改退出码，不能重复通知。对照工具在构建时用 Babel 解析字面量，使用原有 Worker 表与独立上下文。运行时只能查表。动态源码和插值模板未支持。
- [ECDH 对照](../../tools/node-compat/ecdh-interop.mts) 验证五条已注册曲线的三种点编码、密钥对导入、转换与协商。错误的混合点奇偶位会被拒绝，之前的密钥仍可继续使用。
- [MAC 对照](../../tools/node-compat/mac-interop.mts) 逐一验证 11 个名称，比较一次输入和分段输入、原始密钥和 KeyObject。WebCrypto KMAC 复用 Rust 任务和密钥权限，校验只返回布尔值。CMAC 使用 AES-CBC，GMAC 使用 AES-GCM 及现有的附加数据缓冲预算。6 个上游文件的测试适配器按 MAC 能力判断可用性，保留原始断言。
- [SPKAC 对照](../../tools/node-compat/certificate-interop.mts) 对比新生成的 RSA、P-256、P-384、Ed25519 请求、公钥导出及篡改后的验证结果。旧算法的验证仅用于 SPKAC，TLS 信任和签名策略保持原样。宿主未配置专用安全堆，secureHeapUsed 返回 Node 默认统计，未实现安全堆命令行选项。
- UUID v4 和 v7 使用 Rust 随机源。Argon2d、Argon2i、Argon2id 通过 Rust 库处理二进制输入。[跨端对照](../../tools/node-compat/argon2-interop.mts) 验证同步、回调、WebCrypto 派生、调用后修改输入和错误行为。两个上游 Argon2 文件的提供方版本判断在测试适配器中改为查询实际 API，应用不声明 OpenSSL 版本。Argon2 与 scrypt 使用同一工作量预算，按 KiB 计算的内存乘轮数上限为 2,000,000，输入和输出分别沿用 8 MiB 桥接限制。
- [ALPN 对照](../../tools/node-compat/tls-alpn-interop.mts) 在原生 TCP 上检查协议列表快照、长度、握手结果与回调顺序。[未连接套接字对照](../../tools/node-compat/tls-constructor-interop.mts) 检查空底层套接字、第二参数、错误与销毁时序。[服务端升级对照](../../tools/node-compat/tls-wrap-interop.mts) 在首次读取前将已接受的原生 TCP 连接交给 rustls。保留原有授权和撤销句柄，使用与宿主默认身份匹配的原始选项或 SecureContext，检查身份拒绝后原连接仍然可用、ALPN、异步 secure 事件和双端关闭。此路径暂不支持 ALPNCallback、客户端证书请求和已开始读取的套接字。
- [Punycode 对照](../../tools/node-compat/punycode-interop.mts) 以 2.3.1 软件包适配 Node 的 2.1.0 内置接口。编码、解码、邮件域名及错误消息使用同一组输入。两个导入名称共享对象和每个应用上下文的首次警告状态。内部域名转换不触发该警告。只验证入口路径的包识别。
- [访问器对照](../../tools/node-compat/inspect-getters-interop.mts) 验证 util 与 sys 共享的 inspect 在指定 getters 选项时如何访问实例、隐藏原型属性、遮蔽属性、异常与循环引用。未选择的 getter 不执行。清空实例原型后恢复旧类名的上游格式化断言仍未通过。
- [域名转换对照](../../tools/node-compat/url-domain-interop.mts) 核对 domainToASCII 和 domainToUnicode 的参数转换、端口、IPv4 与 IPv6、国际化域名和无效编码。TLS 的主机名检查仍走严格解析。
- [HTTP 选项对照](../../tools/node-compat/url-http-options-interop.mts) 核对 urlToHttpOptions 复制可枚举属性的顺序、访问器异常、凭证解码和空原型结果。
- [URL 转换对照](../../tools/node-compat/url-convert-interop.mts) 验证文件 URL 的字符串和原始字节路径、UNC、非法转义、空选项和 HTTP 参数。相对路径对照使用与虚拟根相同的工作目录。纯转换不授予文件访问权限。
- [诊断频道时序对照](../../tools/node-compat/diagnostics-early-interop.mts) 验证无订阅时 tracePromise 原样返回、traceCallback 直接传递回调，以及随后订阅不会收到旧调用的事件。官方 `test-diagnostics-channel-tracing-channel-promise-unhandled.js` 还验证原始拒绝原因。
- [资源创建对照](../../tools/node-compat/diagnostics-resource-interop.mts) 验证 UDP 的构造顺序、实例身份、非法类型及退订。Linux 官方用例 `diagnostics-channel-udp`、`diagnostics-channel-worker-threads` 和 `worker-event` 验证创建通知。Worker 使用独立的线程编号，父子线程和消息路由共享同一编号。
- [拒绝事件对照](../../tools/node-compat/rejection-interop.mts) 覆盖 Linux 上显式启用 Node 的应用。Rust 将未报告的 Promise 保留为受 GC 跟踪的引用。nextTick 和微任务排空前添加处理器会取消本轮通知，之后添加处理器会触发 rejectionHandled。监听器收到原始拒绝原因和 Promise。未监听的拒绝仍导致本次执行失败。默认 Rune 路径和 Web 继续使用原有拒绝计数。
- [匹配校验](../../tools/node-compat/assert-match-interop.mts) 覆盖正则参数、严格模式共享方法和 diff 选项。[长字符串对照](../../tools/node-compat/assert-string-interop.mts) 验证 simple 和 full 的换行、截断和原始操作数。官方 `test-assert-class.js` 覆盖跳过原型时的嵌套对象与数组比较。
- [正向断言](../../tools/node-compat/assert-custom-interop.mts) 和[反向断言](../../tools/node-compat/assert-negative-interop.mts) 覆盖默认与自定义消息、空字符串、错误身份及严格模式别名。[展开检查](../../tools/node-compat/inspect-expanded-interop.mts) 对照嵌套对象、数组空位、符号和附加属性。完整的长字符串、错误对象和多行差异仍需核对。
- [深比较对照](../../tools/node-compat/assert-cycle-interop.mts) 验证双向循环引用、稀疏数组、包装类型、无效日期、正则位置和符号键。构建时核对锁定的 npm assert 比较器，依赖发生不匹配时终止构建。官方 `test-assert-first-line.js` 使用原始 CommonJS 夹具，验证 Unicode 标识符和长行的 `assert.ok` 消息。读取源文件沿用应用权限，文件不可用或超过 512 KiB 时保留通用消息。
- [断言错误对照](../../tools/node-compat/assert-failure-interop.mts) 验证 `fail` 和 `ifError` 的错误消息、原错误身份和栈标题。[类型化数组对照](../../tools/node-compat/inspect-typed-interop.mts) 验证逐行显示、符号键、截断、浮点正负零，以及普通和共享缓冲区的有序部分匹配。完整的循环引用、差异输出与子类比较仍待验证。
- [异步断言对照](../../tools/node-compat/assert-async-interop.mts) 覆盖 `assert` 和 `assert/strict` 共用的 `rejects`、`doesNotReject`，验证带有 then 和 catch 的对象、无效返回值、校验函数、错误身份和微任务顺序。官方测试适配器保留 `mustNotCall` 函数名称，回调被调用时仍抛出错误。
- [数值写入](../../tools/node-compat/buffer-write-interop.mts) 与 [读取](../../tools/node-compat/buffer-read-interop.mts) 共用偏移及长度校验。整数、浮点数、BigInt 的两种字节序按视图边界操作，Uint 与 UInt 别名指向同一函数。另验 [字节搜索](../../tools/node-compat/buffer-search-interop.mts)、[拼接](../../tools/node-compat/buffer-concat-interop.mts) 和 [显示及容量](../../tools/node-compat/buffer-inspect-interop.mts)。SlowBuffer 的报错包含各自运行时的实际容量上限。
- [终端输出](../../tools/node-compat/tty-output-interop.mts) 只在 Linux 显式选择 `NodeEntry::TerminalOutput` 且标准错误连接真实终端时开放 fd 2。[WriteStream](../../tools/node-compat/tty.ts::WriteStream) 构造时通过[宿主](../../crates/cavetto-spidermonkey/src/node_host.rs)读取该终端的列数和行数，初次读取失败则不填这两个属性。`getWindowSize()` 返回缓存值。显式调用 `_refreshSize()` 会重新查询，只有尺寸变化才触发 `resize`。刷新失败时保留原值并报告错误。不安装窗口信号处理器。默认启动、存储和输入权限不变。回调和 Promise 接口共用 [暂停与关闭流程](../../tools/node-compat/readline-pause-interop.mts)，关闭后排空队列不会恢复输入。
- [路径参数](../../tools/node-compat/path-arguments-interop.mts) 对照 POSIX 和 win32 的参数错误，保留虚拟工作目录。[旧式 URL 错误](../../tools/node-compat/url-invalid-interop.mts) 将同一批 Unicode 域名送入两个引擎，完整上游枚举仍有超时。
- [模块注册对照](../../tools/node-compat/module-register-interop.mts) 验证 isModuleNamespaceObject 只识别加载器创建的命名空间。缓存命中保留身份，默认导出、伪造标签和包裹命名空间的代理返回 false。isProxy 查询 SpiderMonkey 的脚本代理类，不调用代理陷阱。
- [生成器和异步函数](../../tools/node-compat/util-types-interop.mts) 对照普通、异步、生成器方法和函数，以及暂停和完成后的生成器对象。对象判定读取原生类且不推进迭代器。函数判定读取内建函数源码，区分 async 关键字、同名方法与参数。括号形式的异步箭头函数还依赖其原型。
- [属性枚举](../../tools/node-compat/util-keys-interop.mts) 验证应用替换 Object.keys 后的对象显示、数组、嵌套多行输出与自定义检查函数，保留应用设置。
- [差异输入](../../tools/node-compat/diff-input-interop.mts) 补充字符串、数组、空输入、重复项和错误字段。util.diff 与内部断言适配层共享 Myers 算法，在创建编辑路径前检查总长度。内部入口仅供显式开启内部测试接口的官方用例使用。
- [类型判定](../../tools/node-compat/util-types-interop.mts) 对照真实对象、伪造原型和标签、抛出异常的标签访问器及已撤销的代理。显式启用 Node 后，类型判定通过 SpiderMonkey 的内置类查询、弱集合及视图的内建方法完成。判定保留迭代器位置，不把 Promise 标记为已处理，后者由[拒绝事件时序](../../tools/node-compat/rejection-interop.mts)验证。
- [工具函数](../../tools/node-compat/util-functions-interop.mts) 核对继承及回调时序，另验 [弃用告警](../../tools/node-compat/util-deprecate-interop.mts) 和 [终端样式](../../tools/node-compat/style-text-interop.mts)。
- [Buffer 与 ArrayBuffer 对照](../../tools/node-compat/buffer-arraybuffer-interop.mts) 覆盖 `Buffer.from`、旧式调用和构造器的共享视图、偏移与长度转换、无效输入和伪造原型。旧式调用的弃用警告另行跟踪。Linux 官方文件 `assert-checktag` 和 `assert-deep-with-error` 对照内建对象标记以及错误原因缺失、显式 undefined 和嵌套错误的比较与差异输出。
- [事件水位与逐行读取对照](../../tools/node-compat/event-watermarks-interop.mts) 验证 `events.on` 的高低水位、选项别名、等待中的读取和关闭后排空。`readline` 在同一个接口上复用异步迭代器，排队超过 1024 行时暂停输入，排空时恢复。Linux 官方文件另测嵌套迭代、空行、跨块回车和提前退出。这里只验证 `escapeCodeTimeout` 属性与参数校验，完整终端编辑仍待验证。
- [延迟与警告](../../tools/node-compat/timer-delay-interop.mts) 区分保留的小数延迟与整毫秒调度。同一进程中负数与 NaN 分别只警告一次，溢出逐次警告。首次截止时间相同时按登记顺序执行。独立脚本和普通子进程在仅剩无引用 Immediate 时退出，常驻应用生命周期由宿主控制。
- [Promise 转换](../../tools/node-compat/timer-promisify-interop.mts) 验证 `setTimeout` 和 `setImmediate` 的转换结果与 Promise 模块入口相同，检查取消原因和跨类型清除。
- [定时器微任务](../../tools/node-compat/timer-phase-interop.mts) 在同一轮 Timeout 和 Immediate 回调之间运行 nextTick 与 Promise，允许撤销已到期的后续回调。宿主在前一回调返回后处理微任务，继续使用本轮的截止时间。
- [退出前的文件回调](../../tools/node-compat/idle-interop.mts) 对照读取成功、ENOENT 和最后一次 nextTick。独立入口仍需交付已完成的 I/O，未引用的计时器不延长进程生存期。
- [双工流文件响应](../../tools/node-compat/http2-duplex-interop.mts) 在同一 HTTP/2 会话内依次请求四次文件和一次缺失路径。自定义双工流没有 TCP 引用，独立入口在退出前等待当前轮的 I/O 通知，不要求对端关闭未结束的响应。
- [回调顺序](../../tools/node-compat/timer-nexttick-interop.mts) 检查同一批定时器中的 nextTick、嵌套取消和递归 Immediate。独立测试适配器使用宿主单调时钟测量间隔，按上游要求同步等待。Promise 用例从宿主 EventTarget 读取实际监听器数量。没有向应用发布内部绑定。
- [定时器刷新](../../tools/node-compat/timer-refresh-interop.mts) 验证首次触发顺序。相同延迟的定时器在刷新后排到队尾，数字标识和引用状态不变。上游诊断通过共享适配文件调用 `setUnrefTimeout`，应用没有新增内部模块入口。
- [定时器取消](../../tools/node-compat/timer-abort-interop.mts) 覆盖阻止事件传播后的拒绝、原因对象身份及释放。包含三种 Promise 定时器和 `scheduler.wait`。
- [解码器状态](../../tools/node-compat/decoder-state-interop.mts) 对照跨块字节序列、视图、错误接收者以及结束后复用。验证 `lastChar` 及底层缓冲区的读取，未验证外部修改计数后的行为。
- [Promise 计时器对照](../../tools/node-compat/timer-promises-interop.mts) 区分 Scheduler 方法接收者错误与计时器参数拒绝，验证微任务和 yield 顺序、预先取消和间隔迭代中止。计时与引用状态仍由原生定时器管理。
- [Buffer 字节操作](../../tools/node-compat/buffer-compare.ts) 统一静态和实例比较。比较接受 Buffer 或 Uint8Array，复制按底层字节范围处理类型数组和重叠视图。通过官方 compare、compare-offset、equals 和 copy 文件对照。
- [子进程诊断对照](../../tools/node-compat/child-diagnostics-interop.mts) 检查 Linux 固定入口的进程对象、参数身份、启动及拒绝事件、退订和关闭时序。集群诊断仅授予固定工作进程入口。官方 `diagnostics-channel-child-process` 使用预打包子程序、已授权但不存在的命令和未授权路径，分别核对启动成功、ENOENT 和 EACCES。路径拒绝经错误事件返回，不将该路径交给宿主执行。
- [固定子程序对照](../../tools/node-compat/child-programs-interop.mts) 验证 Linux 的同步及异步执行、CommonJS 与 ESM 的非空错误输出、退出次序和参数变更拒绝。示例宿主的 `BENCH_NODE_PROGRAMS` 指向受信任的 JSON 表，`BENCH_FIXED_COMMANDS` 提供固定程序别名与参数。默认不设置。
- [子进程输出对照](../../tools/node-compat/child-stdio-interop.mts) 验证 Linux 专用 `NodeEntry::PipedChild` 的标准输出和错误输出、非 UTF-8 字节、控制台与 exit 和 close 的顺序。独立子进程在已有的固定打包入口和参数授权下取得两路输出。标准输出使用已授权的常规文件，错误输出使用由父进程并发读取并限制长度的管道。默认嵌入模式仍使用宿主日志，未开放宿主描述符表或额外执行权限。
- [URL 警告对照](../../tools/node-compat/url-warning-interop.mts) 验证应用入口的 DEP0169、DEP0170 内容、次数与 nextTick 次序，另验无效参数和主机名。官方 test-url-parse-deprecation.js 通过 spawnPromisified 启动真实子进程运行原始依赖包文件。仅按入口路径识别 node_modules，未覆盖同一进程内的嵌套依赖包。
- [表单编解码对照](../../tools/node-compat/querystring-interop.mts) 覆盖 `parse` 与 `decode`、`stringify` 与 `encode` 两组共享实现。对照自定义回调顺序、异常回退、空值、重复键及键数边界。[分隔符矩阵](../../tools/node-compat/querystring-matrix-interop.mts) 对照 17,920 组重叠前缀和特殊字符组合，[边界用例](../../tools/node-compat/querystring-boundaries-interop.mts) 检查替换编解码函数和部分匹配。官方 test-querystring.js 引用 VM，整文件未通过打包。
- [路径实现](../../tools/node-compat/path-compat.ts) 复用虚拟工作目录，校验路径及对象参数，处理相对盘符和设备名。官方测试入口保留虚拟文件下的 test/parallel 目录层级。Linux 对照 14 个路径文件，另一个仅 Windows 运行的文件双端跳过。
- [握手结果对照](../../tools/node-compat/tls-finished-interop.mts) 和[独立客户端对照](../../tools/node-compat/tls-finished-peer-interop.mts) 验证 `getFinished()` 与对端 `getPeerFinished()` 双向一致。rustls 提供方保留原始套件顺序、加密和认证实现。每次成功握手只向当前套接字发布两个 Finished 值，读取时返回独立副本。Linux 原生 TCP 已验证 TLS 1.2 和 1.3，未验证其他平台。
- [客户端票据对照](../../tools/node-compat/tls-ticket-value-interop.mts) 验证 `getTLSTicket()` 和会话句柄的区别。首次 TLS 1.2 握手在 secureConnect 时有票据，首次 TLS 1.3 连接在 session 事件时提供。只将 rustls 接受的会话与对应的不透明票据关联，复用前按本代句柄查找已收到的票据。票据和 Finished 值均不写入跟踪或测试输出。
- [会话状态对照](../../tools/node-compat/tls-session-state-interop.mts) 覆盖客户端 `getSession()` 和 `setSession()` 的输入、异常和销毁状态。[会话复用对照](../../tools/node-compat/tls-session-interop.mts) 在 Linux 原生 TCP 上分别验证 TLS 1.2 和 1.3 的首次连接、有效会话复用、无效会话回退、返回副本和事件顺序。使用 TLS 1.3 时，握手完成后最初的句柄不可复用，收到票据后由 `session` 事件提供可复用句柄。每个应用代最多保留 128 个会话，按最近使用顺序淘汰。每次连接独立检查授权，宿主按目标、主机名、ALPN、协议和信任配置选择 rustls 缓存。句柄不含可移植的会话密钥，不兼容 Node 序列化格式，也不覆盖服务端导出、Unix、代理和升级连接。
- [票据参数对照](../../tools/node-compat/tls-ticket-keys-interop.mts) 验证 `tls.Server` 的 `ticketKeys`、`getTicketKeys()`、`setTicketKeys()` 的视图范围、48 字节长度、独立副本和异常。[握手对照](../../tools/node-compat/tls-ticket-rotation-interop.mts) 使用 Node 24 客户端依次向同一应用代的两个原生 TCP 监听器发起 TLS 1.3 握手，验证共享、轮换与恢复。宿主按输入指纹选择 rustls 票据提供方，底层密钥由 rustls 生成并自动轮换。每代最多保留 32 个提供方，优先淘汰最久未用且没有活动引用的条目。恢复已淘汰的输入不会恢复旧票据。切换动态身份时禁用复用。未提供跨进程或跨代的票据密钥导入导出，未覆盖 Unix 套接字或 Web。
- [原生连接对照](../../tools/node-compat/tls-connection-interop.mts) 在原生 TCP 接受连接后、rustls 开始读取前触发 connection。该套接字提供端点、服务器归属和销毁控制，应用数据由握手后的独立加密套接字收发。关闭监听器不取消已接受的连接。同步销毁原始套接字会阻止 ALPNCallback 和 secureConnection，客户端在 end 后收到 ECONNRESET。握手前等待应用确认的上限为 5 秒。
- [握手身份对照](../../tools/node-compat/tls-keycert-interop.mts) 用两个独立信任链核对 ALPNCallback 中的 TLSSocket.setKeyCert。Rust 暂停当前 ClientHello，向应用传递服务器名、协议列表和请求编号。应用选择已安装身份后，宿主校验指纹并只为该次握手配置解析器。分别验证原始选项和 SecureContext 输入、后续默认连接与并行连接。额外官方用例所用 agent2 是 X.509 v1 证书，当前 rustls 路径拒绝该身份。
- [握手期间写入对照](../../tools/node-compat/tls-handshake-write-interop.mts) 核对 ALPNCallback 内的 write 和 end。握手期间复用现有套接字的等待机制，继续由 Writable 控制背压。待宿主安装连接编号后按原顺序发送。单独检查无正文关闭、分次写入、回调异步执行和服务端套接字身份。未覆盖 newSession 回调延迟的情形。
- [TLS 客户端预先读取](../../tools/node-compat/tls-pending-read-interop.mts) 使用独立线程中的回环服务端，在握手结束后立即发送正文。发起连接的客户端在握手前调用 read(0) 时保留读取请求，等 secureConnect 监听器执行后才允许原生端读取应用数据。回调中启用跟踪仍能看到后续接收记录。测试只授权指定的回环端口。
- [记录跟踪对照](../../tools/node-compat/tls-trace-interop.mts) 在原生 TCP 上核对 enableTrace 选项、握手后开关和关闭后返回值。读写方向分别按实际传输长度解析记录头。仅输出方向、版本、类型、长度及首个明文 ClientHello 或 ServerHello 名称，队列紧张时放弃诊断。跟踪不复制记录内容，输出格式和信息量与 Node 有差异。
- [TLS 服务端上下文对照](../../tools/node-compat/tls-sni-interop.mts) 在 Linux 使用两条独立证书链，比对 Server.addContext、Server.setSecureContext 的监听前注册、覆盖顺序、已有连接、握手选中的本地和对端证书以及空名称错误。原生 TCP 仅允许选择宿主启动时安装的身份，每个监听器最多 64 个命名上下文。单标签通配匹配另有 Rust 单测。未实现完整的 TLS 参数热切换，Unix 套接字不支持选择其他身份。
- `TLSSocket.getSharedSigalgs()` 在使用 rustls 的原生 TCP 监听器上按服务端固定偏好顺序返回客户端 ClientHello 请求且提供方支持的公开签名算法名称，连接销毁后返回 `null`，未请求的客户端和未连接套接字返回空数组。[握手对照](../../tools/node-compat/tls-sigalgs-interop.mts) 在 TLS 1.2 和 1.3 下分别反转客户端的算法顺序，检查返回值和副本隔离。其他监听类型未支持。
- [TLS 导出对照](../../tools/node-compat/tls-export-interop.mts) 在 Linux 对真实连接两端调用 rustls 的公开导出接口。核对标签、上下文、视图、长度、握手前与关闭后的错误，记录布尔结果，导出字节仅在夹具内比较。宿主请求上限为 1 MiB，标签最多 249 字节、上下文最多 65535 字节，实际输出还受协商的协议和提供方约束。
- [TLS 分片对照](../../tools/node-compat/tls-fragment-interop.mts) 在两次回环连接核对 `TLSSocket.setMaxSendFragment` 的参数、边界、重复设置及写回调。按连接限制每次交给 rustls 的明文字节数。读端一次消费一个缓冲片段，避免合并多个 TLS 记录。收到 EOF 后在 `end` 内销毁的空闲 TLS 连接先回送关闭通知。两条连接各传输并逐字节核对 10,000 字节。
- [TLS 连接控制对照](../../tools/node-compat/tls-control-interop.mts) 使用实际证书链验证握手前设置服务器名、服务端拒绝修改、传输正文和 TLS 1.3 重协商回调时序。全新的 `TLSSocket` 和 `tls.connect` 共用宿主证书及主机名验证。正在连接、已连接或已关闭的套接字均拒绝重拨。rustls 始终禁用传统重协商，重复禁用不改变状态。TLS 1.2 的成功重协商未实现。
- [证书回环对照](../../tools/node-compat/tls-peer-interop.mts) 比较握手前后和关闭后的套件、临时密钥、服务端本地证书和客户端对端证书。X509 对象保留传入的中间证书，旧式详细结果还会尝试从宿主提供的 extra 补全根证书。两个上游用例另测重复 OU 和改写公开原型后的证书行为。另用 848 个输入组合对照 checkHost、checkEmail 和 checkIP 的返回值和错误码，覆盖 DNS、邮件地址、IPv4、IPv6、主题回退和选项校验。通配符证书另测整标签、部分标签、多级匹配和子域名。原生层仍由 Rustls 验证路径和主机名。服务端本地证书仅随已获准的连接提供。原生写端关闭最多等待 5 秒。
- `tls.getCACertificates()` 按来源缓存冻结数组，`tls.setDefaultCACertificates()` 支持 PEM 字符串与字节视图，解析失败保留旧配置。9 个上游用例覆盖读写和错误处理。[HTTPS 回环对照](../../tools/node-compat/tls-ca-interop.mts) 检查新连接是否使用更新后的根证书、显式覆盖和回滚。内置 Mozilla 根来自 Rust 的 `webpki-root-certs`，版本可能与 Node 不同。宿主提供的根列入 extra，system 为空，缺省清单合并 bundled 与 extra。实际可用的根始终限于宿主授权范围。使用 X.509 v1 叶证书 agent8 的 4 个 HTTPS 上游用例在 Rustls 加载服务端身份时失败，单独记录，未计入 474 项。
- Linux 上通过 Rust 的 `socket2` 设置 TCP 选项，`resetAndDestroy()` 使用零延迟关闭。套接字与监听器的 `unref()` 只影响事件循环是否等待，连接仍占用配额。HTTP/2 服务端销毁会话时会取消活动流，并拒绝在对端收到 GOAWAY 之前已经发出的后续请求。
- `console.table` 支持数组、对象、集合和 Map。SpiderMonkey 缺少非消耗式迭代器预览，表格会推进传入的 Map 或 Set 迭代器，二元数组值也可能被当成条目。控制台的 TTY 清屏和颜色在自定义输出流上验证。
- `util.diff` 使用线性工作空间计算字符串或字符串数组的最短编辑路径。对由 `a` 和 `b` 组成的长度 0 至 6 的字符串两两比较，16,129 组输出与参考端相同。`util.aborted` 覆盖正常中止、已中止和参数错误，尚未验证强制回收场景。
- [缓冲区显示对照](../../tools/node-compat/inspect-buffers-interop.mts) 比较普通及共享缓冲区的字节、空值、截断、颜色、隐藏属性、转移后的分离状态和 Symbol 着色。嵌套自定义属性和完整代理显示仍有差异。
- [格式化对照](../../tools/node-compat/format-interop.mts) 比较 util.format、inspect 的稀疏数组尾部空位、额外属性、数组子类、类实例、无原型对象及参数校验。原型被显式置空后，SpiderMonkey 不再提供原始构造器名称，官方 test-util-format.js 在该断言仍失败。
- [模块对照](../../tools/node-compat/module-interop.mts) 分别在开启和关闭 Source Map 时比对 22 种路径输入、配置状态、入口映射、调用位置及搜索路径。原生端读取宿主显式传入的 `NODE_OPTIONS=--enable-source-maps`，入口脚本只解析内联数据或应用私有文件。SpiderMonkey 保留原有堆栈格式。生成代码开关记录在配置中，未加载运行时生成的脚本。
- 单独运行的 `test-find-package-json.js` 仍在动态加载嵌套 CJS 文件时失败。前面的参数校验和文件 URL 断言通过，后续 ESM、子进程、加载钩子等分支未完整验证。
- 另行运行的 `test-util-format.js` 未通过，不计入 510 个回归用例。将实例原型设为 null 后，参考端打印原类名 Foo，SpiderMonkey 只能获取 Object。后续断言尚未全部验证。
- Linux 原生端通过 Rust 标准库、nix 和 rustix 提供转码、系统信息、文件系统统计和时间戳。文件访问仍由宿主授权。复制普通文件到已有符号链接时，默认替换链接本身，保留所指向的文件或目录。[链接复制](../../crates/cavetto-spidermonkey/src/node_tasks/links/copy.rs)支持将应用内的符号链接复制到不存在的目标，包括悬空链接。默认按源父目录将相对文本转换为虚拟绝对目标，`verbatimSymlinks` 保留仍在应用内的相对文本。按原样复制链接时逐级检查父目录，拒绝经过中间符号链接、具有多个硬链接的源链接和已失效的跨层移动标记。开启 `dereference` 时仍不支持源或目标链接。Linux 通过已打开的链接描述符设置链接时间，依赖内核对 utimensat 空路径的支持。只读目录描述符支持 fsync。[文件系统对照](../../tools/node-compat/fs-descriptors-interop.mts) 覆盖悬空链接、禁止覆盖、时间戳和回调时序。文件权限保留应用私有语义。
- 原生 `fs` 和 `fs/promises` 在应用目录内支持硬链接、符号链接及读取链接目标。路径限 UTF-8。虚拟绝对链接在磁盘上使用相对目标，跨目录层级移动后可能失效。Linux 通过 rustix 执行 `chown`、`fchown`、`lchown` 及 `FileHandle.chown`，遵循系统权限。多硬链接普通文件不允许修改所有权。与 Node 24 Linux 一致，`fs.lchmod`、`fs.lchmodSync` 的值为 `undefined`，Promise 版本拒绝并报告 `ERR_METHOD_NOT_IMPLEMENTED`。
- 原生 `fs.Utf8Stream` 保留 Node.js v24.24.0 的 [MIT 许可流实现](../../tools/node-compat/vendor/node/UPSTREAM.md)。构建时注入参数校验、计时器和应用内的 `fs`。Rust 继续管理文件描述符和刷新，同步重试等待 100 ms。每个应用同时提交最多 8 项异步文件操作，等待队列另限 256 项和 8 MiB。[调度测试](../../tools/node-compat/file-queue.test.mts) 检查异步刷新和关闭会等待同一描述符先前提交的写入，其他文件可以继续执行。对描述符调用异步 `writeFile` 和 `appendFile` 时，未传取消信号的字符串和字节视图立即提交。带信号的写入在向原生派发前检查取消状态，已经派发的写入不保证撤销。可迭代输入在收集前登记，计入 256 项等待上限，不占用 8 个原生执行槽位。输入失败或宿主拒绝提交时解除等待。扩展测试覆盖部分写入、重试、重新打开、定时刷新和子进程输出。
- Linux 的进程和线程 CPU 时间按微秒返回。[进程统计](../../tools/node-compat/process-metrics.ts)中的 RSS 包含宿主开销。`memoryUsage()` 和诊断报告另返回当前 SpiderMonkey 堆的已分配块容量及已用 GC 分配区大小。`heapUsed` 不含新生代，未提供独立的 `external` 或 `arrayBuffers` 计数。`memoryUsage.rss()` 单独读取 RSS。`getActiveResourcesInfo()` 统计已接入的计时器、文件请求、TCP 等资源，尚未覆盖全部句柄。
- `process.env`、`title`、`umask` 只更改当前应用，文件创建仍受宿主掩码约束。`os.userInfo()` 返回当前 Linux 账户信息，应用主目录路径保持虚拟化。优先级读写仅面向当前运行线程。共享宿主默认不授权修改优先级，独占运行线程可通过 `NodeConfig.allow_thread_priority` 开启。
- 文件 Blob 按块读取并核对元数据，watchFile 使用轮询。
- **Web Preview 的 `node:zlib`**。[可移植实现](../../tools/node-compat/zlib.cjs)在检测到 WASI 私有编解码绑定后启用 `brotliCompress`、`brotliDecompress`、`zstdCompress`、`zstdDecompress`、对应同步方法、构造器和流工厂。它复用 Linux 的[流和选项处理](../../tools/node-compat/zlib-codecs.cjs)，支持 `info`、`flush`、`reset`、`bytesWritten` 与 `rejectGarbageAfterEnd`。Worker 在本地同步处理每个数据块，应用不能借此提交原生任务。
- [WASI 编解码器](../../crates/cavetto-spidermonkey/src/node_codec/web.rs)与 Web 标准流共享每个 Worker 的两个槽位。每条流累计输入和输出各限 8 MiB。字典计入输入额度，重置时保留累计计数和字典。Brotli 编码质量默认为 4，可选 0 至 4，`lgwin` 在 10 至 20 之间。[Zstd](../../crates/cavetto-spidermonkey/src/node_codec/zstd_stream.rs) 支持连续帧和 `pledgedSrcSize`，默认压缩等级为 3，等级与搜索策略最高为 4，窗口上限为 8 MiB。超出 Worker 支持范围的调优参数返回 `ENOTSUP`。
- `node:buffer` 的 `constants` 与旧名称共享数值。Buffer 上限来自 buffer 6，字符串上限来自 SpiderMonkey 的 `JS::MaxStringLength`。额外运行的 `test-buffer-constants.js` 因 V8 与 SpiderMonkey 的 RangeError 文本不同而失败。单独验证上限长度的字符串可创建，增加一个字符即抛出 RangeError。
- **Linux Worker**。普通预打包 Worker 可在应用的资源限制内启动子 Worker。父机退出时先取消所有直接子机，再逐个等待所属子树退出。父线程传给子线程的新端口使用独立的移交路由，`receiveMessageOnPort(parentPort)` 可同步接收队首的移交消息。内部服务帧不作为普通消息返回。
- 原生 `node:worker_threads` 支持同一应用实例的 `BroadcastChannel`、`postMessageToThread` 和 `locks`。Rust 队列区分普通消息与内部通知。应用实例负责路由消息和协调锁，工作线程退出时清理订阅和锁。锁支持共享、独占、排队、取消和抢占，`query()` 只显示调用线程的记录。`BroadcastChannel` 与 `postMessageToThread` 使用有界 JSON。主线程和 Linux 普通工作线程均支持定向消息的超时参数。此前的联测未覆盖嵌套 Worker 和端口转移。双端联测使用预打包的工作线程，未运行要求动态脚本求值的上游文件。
- 原生 `node:http` 提供与全局对象相同的 `MessageEvent` 和 `CloseEvent` 构造器。消息端口和广播的回调接收带目标的消息事件。原生 `WebSocket` 使用 Rust 的 tokio-tungstenite 在已授权的 TCP 或 rustls 流上握手。每条消息和待发字节各限 8 MiB，最多排队 4096 项。[回环对照](../../tools/node-compat/websocket-interop.mts) 检查子协议、文本、Blob、跨块二进制及两端发起的关闭。未协商压缩扩展，尚未对照 wss 或自定义 dispatcher。
- 原生 HTTP 客户端按应用复用响应解析器，`setMaxIdleHTTPParsers` 调整空闲数量上限。`setGlobalProxyFromEnv` 可替换和恢复 HTTP、HTTPS 默认 Agent。代理与目标均须通过相同范围的 TCP 授权。转发请求和 CONNECT 使用已核验的数字地址，保留原 Host 与 TLS 主机名。[代理对照](../../tools/node-compat/http-proxy-interop.mts) 覆盖 HTTP 代理认证、绕过、HTTPS 隧道和还原，未覆盖代理本身使用 TLS 的情况。
- `node:test` 支持进程内套件、子测试、断言注册、计划计数、条件等待、预期失败和作用域内模拟。快照通过应用文件权限读取，仅按 Node 生成的字面量格式或普通文件内容进行比对，不执行快照源码。可用 `snapshot.setResolveSnapshotPath` 指定路径。文件发现、多进程、模块替换和命令行更新快照尚未接入。
- **模拟时钟**。Linux 与 Web 的 `mock.timers` 和 `t.mock.timers` 支持 `enable({apis, now})`、`tick()`、`setTime()`、`runAll()` 和 `reset()`。[可选 API](../../tools/node-compat/mock-timers.ts)包括 `Date`、`setTimeout`、`setInterval`、`setImmediate` 和 `AbortSignal.timeout`。两端均可单独模拟 `scheduler.wait`，Promise 计时器跟随对应的回调计时器。
- [时钟队列](../../tools/node-compat/mock-clock.ts)按截止时间和调度顺序执行。`setTime()` 只改时间，`runAll()` 推进到调用时最晚的截止时间。每个时钟最多保留 16,384 个计时器，一次推进中的回调也受同一上限约束。重叠的模拟不能同时接管同一应用实例内的同一 API。测试结束、显式重置或释放会恢复原有属性。测试框架的真实超时、轮询与断言等待独立于模拟时钟，缺少真实计时器的 Web 宿主不支持这些定时操作。
- `test-runner-assert.js` 原先因缺少源表达式而失败，修复后单独运行双端通过，不计入 510 项。[断言对照](../../tools/node-compat/assert-ok-interop.mts) 检查 `t.assert.ok` 的显式消息和 `generatedMessage`。省略消息时，原生宿主按调用位置从应用文件系统读取不超过 512 KiB 的源文件，在 64 KiB 内定位点号调用链。源码不可读或定位失败时保留原错误。复杂表达式及跨行接收者尚未完整支持。
- 单独诊断的 `test-runner-mocking.js` 仍因私有字段访问异常文案而失败。`test-runner-aftereach-runtime-skip.js` 在 SpiderMonkey 通过，参考端显式跳过两个子测试，也未计入双端通过数。
- `node:test/reporters` 的五个公开名称均可加载。双端冒烟用合成事件检查 JUnit 嵌套和转义、Spec 缩进与诊断、LCOV 多文件覆盖率输出。未接入 Node CLI 加载报告器和重定向输出的流程，因此未将上游 CLI 测试计为通过。TAP 仍为简化实现，Spec 覆盖率表、颜色和错误堆栈尚未对齐。
- 原生 `node:perf_hooks` 支持手动记录资源计时，含网络阶段、响应体属性、缓冲区溢出事件与观察者。Linux 的全局 [fetch 计时](../../tools/node-compat/fetch-timing.ts)按首次请求的 URL 登记，去掉用户名、密码和片段。重定向沿用同一条记录，取最终响应状态和接收时间。解析器报告编码体积，未观测的解码体积保持未定义。未收到最终响应头时不登记。事件循环利用率按当前应用进入宿主事件循环后等待下一次输入的时长计算，应用内同步操作计为活跃时间。未接入 fetch 自动采集。常量表用于读取参考数值，不采集 V8 垃圾回收事件。
- 原生 `node:perf_hooks` 的稀疏 HDR 直方图支持快照、差分、合并、滑动窗口和事件循环延迟监控。`timerify` 支持构造调用以及同步和异步函数采样。Rust 使用 minicbor 处理直方图编码，使用 statrs 计算置信区间和分位数密度。与 Node 双向核对了 15 组 CBOR 字节，密度估计使用上游 R 参考数据验证。同一应用实例内单独或嵌套克隆直方图时共享测量数据，副本不获得事件循环监视器的定时器。未覆盖跨 Worker 传递。
- **Web Preview 的 `node:repl`**。[交互接口](../../tools/node-compat/repl.ts)要求应用提供可读的 `input`、可写的 `output` 与 `eval` 回调，支持行编辑、补全、上下文重置、自定义命令与内存历史。Web 不提供默认脚本求值、宿主标准流、`.load` 或 `.save`。调用 `setupHistory` 时回调异步收到 `ENOTSUP`，`isValidSyntax` 在 Web 同步抛出此错误。
- 原生 `node:repl` 的 `isValidSyntax` 通过 Rust 绑定解析并直接释放 SpiderMonkey stencil，不实例化、缓存或执行输入。顶层 await 的支持仍受脚本解析语境限制。编辑模式支持补全共同前缀。额外运行的 `test-repl-custom-eval.js` 在 SpiderMonkey 通过，参考 Node 超时。
- 原生 `node:repl` 支持自定义求值回调、上下文重置、点命令、历史文件及退出事件。终端模式支持回显、退格与行首 Ctrl+D。默认脚本求值依赖引擎上下文，仍不可用。测试套件支持通过 `concurrency` 并行调度子用例。
- 原生 [`node:wasi`](../../tools/node-compat/wasi.ts) 的 preview1 和 unstable 均提供 Node 24.24.0 的 46 个导入名。支持为已有实例绑定线性内存、初始化、运行、参数与环境编码、时钟、随机数、标准流与退出码。参数和环境先检查字符串区和指针区，再写入来宾内存。应用 CSP 保持不变。Web 不注册此模块。
- **Linux 预打开目录**。[路径适配](../../tools/node-compat/wasi-path.ts) 支持 `path_open`、`path_filestat_get`、`path_filestat_set_times`、`path_create_directory`、`path_remove_directory`、`path_unlink_file`、`path_readlink`、`path_symlink`、`path_link` 和 `path_rename`。路径及符号链接目标限不含 `..` 分量的 UTF-8 相对路径，最长 4095 字节。硬链接和重命名可跨同一预打开根下的目录。来宾两端须各有对应权限，宿主从同一根句柄分别核验并绑定源目录和目标目录。时间按 Node 24.24.0 的 uvwasi 行为取整秒。
- [原生文件服务](../../crates/cavetto-spidermonkey/src/node_tasks/wasi.rs) 通过 `storage.app.files` 复核预打开根和当前目录的路径、设备号与 inode。目录缺少身份信息时返回 ENOSYS。`fd_readdir` 按宿主顺序重新枚举一层，目录变动时游标可能改变。每个 WASI 实例最多保留 128 个来宾打开的文件和目录。普通文件沿用应用的虚拟描述符、读写预算和撤权清理。根目录与多重硬链接的元数据修改仍受文件服务限制。
- **Linux 标准流**。[内嵌标准流](../../tools/node-compat/stdio.ts) 只授予对应方向的读或写及轮询权限。读取返回已有字节，默认空输入报告 EOF。输出遇到背压即停止继续写入。轮询不读取输入，按已绑定的流判断缓冲、EOF、可写与错误。对显式重定向的输出只检查已授权句柄的就绪状态，并保留原输出额度。
- **Linux 轮询**。[`poll_oneoff`](../../tools/node-compat/wasi-poll.ts) 每次接受 1 至 1024 项订阅，优先报告已就绪的描述符或无效描述符事件。没有描述符事件时，返回最早到期的一个时钟事件。尚未就绪的流或 CPU 时钟不会阻止其他计时器到期。[虚拟机工作线程](../../crates/cavetto-spidermonkey/src/spidermonkey/worker.rs) 可在当前执行预算内对实时或单调时钟进行一次可中断等待，唤醒后复核各时钟。仅需等待 CPU 时钟或流、超出预算时返回 ENOSYS。取消或未到期时不发布时钟事件。`sched_yield` 在同一预算内让出当前线程。
- **宿主限制**。不向共享宿主发送进程信号，`proc_raise` 返回 ENOSYS。没有来宾可用的预打开套接字。`sock_*` 检查参数、缓冲区与描述符，在参数有效时对缺失描述符返回 EBADF，对文件和目录返回 ENOTCAPABLE，不发起网络操作。上述新增能力按源码登记，未计入实测。
- 应用标准输出和错误输出连接到日志，标准输入无交互终端。行编辑、进程间通信、网络地址族并发回退和动态模块装载仍需完善。显式传入的数据可用于 SourceMap 位置查询。

### 文件句柄生命周期与异步上下文复测

[文件句柄对照](../../tools/node-compat/file-handle-gc-interop.mts) 验证两个丢失引用的句柄在回收后不可用，各自报告关闭警告，每个应用环境只报告一次 DEP0137。显式关闭会注销回收处理，仍持有的其他句柄保持可用。原生测试驱动只在显式启用时接收回收请求，在两次事件循环之间调用 SpiderMonkey 回收接口。普通应用没有新增全局 GC 函数。上游 `test-fs-promises-file-handle-close.js` 通过原有警告断言。

[异步存储对照](../../tools/node-compat/async-stores-interop.mts) 分别验证 await、回环 HTTP 和 zlib 的上下文传播与退出后的存储状态。跨 VM 上下文、V8 对象查询和私有 HTTP 解析器池仍未覆盖。两项依赖 OpenSSL 版本的用例继续记录为跳过，独立检查先在 Node 24.24.0 执行完整原例，再在 SpiderMonkey 执行原断言。

### Linux 固定样例复测（文件句柄回收修正前）

使用 Node.js v24.24.0、SpiderMonkey 153.9.0 和同一份 142 项清单，每项限时 4 秒。上游源码版本为 `5ce7963b998f5e944b6f18def1dbe23e7e2e164d`。切换到 Rust 密码库后，原生端通过 123 项，14 项运行失败，3 项打包失败，2 项由上游跳过。参考端通过 140 项，两项 DNS 默认地址顺序测试超时。两端均通过 121 项。

| 模块 | 迁移前通过 | 本轮通过 | 参考端通过 | 固定样本 |
|---|---:|---:|---:|---:|
| Crypto | 26 | 26 | 37 | 37 |
| WebCrypto | 6 | 9 | 13 | 13 |
| HTTPS | 8 | 11 | 11 | 11 |
| HTTP | 18 | 18 | 18 | 18 |
| 文件系统 | 28 | 28 | 29 | 29 |
| DNS | 10 | 10 | 8 | 10 |
| zlib | 12 | 12 | 12 | 12 |
| AsyncLocalStorage | 9 | 9 | 12 | 12 |
| 合计 | 117 | 123 | 140 | 142 |

本次相对上轮 119 项新增通过 `test-crypto-key-objects.js`、`test-webcrypto-export-import-rsa.js`、`test-https-autoselectfamily.js` 和 `test-https-localaddress.js`。HTTPS 回环样例由宿主预置 agent1 证书、签发 CA 和指定的服务名称映射。

此前与迁移前相比，新增通过 `test-webcrypto-rsa-exponent-length.js`、`test-webcrypto-rsa-shared-key.js` 和 `test-https-client-reject.js`。共享密钥测试使用三个独立 SpiderMonkey Worker，以共享内存同步，在父子线程中验证 RSA-OAEP 加解密。自签名 HTTPS 用例依赖宿主预先信任上游测试证书。

原生端没有 OpenSSL 版本标识。上游将 `test-crypto-publicDecrypt-fails-first-time.js` 和 `test-crypto-rsa-pss-parameters.js` 标记为跳过，后者迁移前通过。两项都没有计入本轮通过数。[独立验证](../../tools/node-compat/rsa-provider-cases.mts)在 SpiderMonkey 上运行两份上游文件的断言体，分别通过首次私钥签名恢复和 RSA-PSS 盐长度元数据检查。

[签名向量检查](../../tools/node-compat/rsa-vectors.mts) 单独验证上游 18 组 RSA 签名。使用 `--ec` 还可验证 18 组 SHA-2 和 SHA-3 的 ECDSA 签名，以及 Ed25519 和空上下文 Ed448。检查覆盖参考签名、签验往返、签名截断、数据和签名篡改拒绝，不计入官方文件通过数。

除下列四项引擎依赖外，范围内官方通过 123/138，另有 2 项独立验证通过。Crypto 仍有 9 项失败，其中 7 项要求 512 位 RSA 生成，其余涉及无填充 RSA 和 PKCS#1 SHA-1 签名。WebCrypto 仍有 4 项失败，其中 3 项要求 1024 位 RSA-PSS 生成，另 1 项要求 32 位 GCM 标签。

| 文件 | 引擎相关依赖 |
|---|---|
| `test-async-local-storage-contexts.js` | `vm` |
| `test-async-local-storage-weak-asyncwrap-leak.js` | `node:v8` 和手动 GC |
| `test-async-local-storage-http-parser-leak.js` | 手动 GC，还依赖私有模块 `_http_common` |
| `test-fs-promises-file-handle-close.js` | 手动 GC，文件句柄自动释放和警告行为仍需独立验证 |

#### 上一阶段的三轮复测

使用 Node.js v24.24.0 和 SpiderMonkey 153.9.0 运行[固定清单](../../tools/node-compat/official-cohorts.json)。每次都跑相同的 142 项，单项进程时限 4 秒。按文件名前缀分组，本次三轮结果如下。上次通过的 81 项在最终复测中全部保留。

| 模块 | 上次 | 第一轮 | 第二轮 | 最终复测 | 两端均通过 | 样例数 |
|---|---:|---:|---:|---:|---:|---:|
| Crypto | 16 | 17 | 18 | 19 | 19 | 37 |
| WebCrypto | 5 | 5 | 5 | 5 | 5 | 13 |
| HTTPS | 5 | 6 | 6 | 6 | 6 | 11 |
| HTTP | 16 | 16 | 16 | 16 | 16 | 18 |
| 文件系统 | 23 | 25 | 25 | 25 | 25 | 29 |
| AsyncLocalStorage | 9 | 9 | 9 | 9 | 9 | 12 |
| DNS | 1 | 6 | 6 | 6 | 4 | 10 |
| zlib | 6 | 12 | 12 | 12 | 12 | 12 |
| 合计 | 81 | 96 | 97 | 98 | 96 | 142 |

参考端通过 140 项，两个 DNS 默认地址顺序用例在 Node.js 端超时，在 SpiderMonkey 端通过。两端均通过 96 项。第二轮开始读取 Linux 实际链接的 OpenSSL 版本，执行原先跳过的两项 RSA 用例。最终复测使用 OpenSSL 3 对应的 CBC 末块长度错误码。

SpiderMonkey 仍有 30 项执行失败、3 项无法打包、8 项缺测试辅助能力、2 项超时。另有 1 项资源检查失败，`test-fs-open.js` 完成回调断言后仍有文件描述符未释放。没有把跳过或未完成的项目计为通过。

`test-crypto-cipheriv-xts.js` 实际覆盖 AES-XTS，未运行 SM4-XTS 分支。HTTP Agent 上下文用例通过，但客户端仍每次新建连接。HTTPS 保留证书与主机名验证。上游源码和断言保持不变。复测使用 `official-baseline.cjs` 和 `validate-evidence.py --official-report`。结果只适用于这批 Linux 抽样文件。
