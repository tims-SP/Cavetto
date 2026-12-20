# Node.js API 兼容台账（Linux 优先 / 六端对齐）

- **Status:** A01/A02 生成台账；参考 Node.js `v24.24.0` 的 `node:module` 内置模块与公开导出。
- **Owning plan:** [node-compat.md](node-compat.md)
- **Reference inventory:** [../evidence/node-api-reference-v24.24.0.json](../evidence/node-api-reference-v24.24.0.json)
- **Machine ledger:** [../evidence/node-api-ledger.json](../evidence/node-api-ledger.json)
- **Generator:** `tools/node-compat/generate-api-ledger.cjs`（由 Node v24.24.0 运行；`--check` 可离线比对生成结果）

> 公开导出名称/类型与运行时注册只表示表面清单，不表示行为兼容。实现/验证状态来自 `tools/node-compat/api-ledger-policy.json` 与既有运行证据；未列出的 Node API 不因同名导出而算作已支持。

## 摘要

- 参考内置模块：72 个；参考公开顶层导出：1480 个。
- Cavetto 当前运行时 registry 声明：31 / 72 个模块（对应参考导出名称 1123 / 1480；不是兼容率）。
- 模块状态分布：已实测 0，部分实现 29，未实现 25，明确不支持 17，未验证 1。
- 目标阶段分布：`out_of_scope` 16，`R10` 2，`R10.6` 1，`R10.7` 1，`R11.1` 1，`R11.2` 4，`R11.3` 3，`R11.4` 1，`R11.5` 4，`R11.6` 1，`R11.7` 12，`R11.8` 2，`R12.3` 1，`R13` 14，`R8` 1，`R9.1` 1，`R9.2` 1，`R9.3` 2，`R9.4` 2，`R9.5` 1，`R9.6` 1。
- 台账原则：每个模块必须盘点；显式 `unsupported`/未实现/未验证不计入兼容；行为证据记录在模块行和机器台账中，不通过伪造成功或跳过测试提高通过率。

## 状态定义

| 状态 | 含义 |
|---|---|
| 已实测 (`tested`) | 已有实际运行测试覆盖所声明表面，且未隐藏跳过/失败；不等于完整模块兼容 |
| 部分实现 (`partial`) | 已实现并验证部分 API/行为，仍缺完整 Node 语义 |
| 未实现 (`unimplemented`) | 目标范围内尚未实现 |
| 明确不支持 (`unsupported`) | 明确不支持/不适用，或显式 ENOTSUP stub |
| 未验证 (`unverified`) | 已注册或存在表面但尚未验证行为，不计为兼容 |

## 全量模块台账

| 模块 | 别名 | 运行时注册 | 状态 | 目标阶段 | 参考导出数 | 已测范围 / 限制 | 源码与证据 |
|---|---|---|---|---|---:|---|---|
| `_http_agent` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 3 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_http_client` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 1 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_http_common` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 12 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_http_incoming` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 7 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_http_outgoing` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 8 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_http_server` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 8 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_stream_duplex` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 3 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_stream_passthrough` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 0 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_stream_readable` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 5 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_stream_transform` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 0 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_stream_wrap` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 1 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_stream_writable` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 3 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_tls_common` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 3 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `_tls_wrap` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 4 | 内部 Node 绑定/旧式别名，不是公开应用 API；不以同名导出冒充兼容<br>internal binding | `docs/specs/node-compat.md` |
| `assert` | — | 是 | 部分实现 (`partial`) | `R11.7` | 22 | 已测：官方样本中可由纯 JS shim 执行的基础断言<br>纯 JS shim（npm assert）；仅覆盖常用断言表面，错误栈/细节语义未逐项对齐 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-p0-local-baseline.json` |
| `assert/strict` | — | 是 | 部分实现 (`partial`) | `R11.7` | 22 | 映射为 assert.strict 或 assert；未独立验证全部 strict 断言 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/README.md` |
| `async_hooks` | — | 是 | 部分实现 (`partial`) | `R11.4` | 7 | 已测：AsyncLocalStorage/AsyncResource 原生上下文传播；OpenTelemetry context manager 与 Express 异步上下文<br>AsyncLocalStorage 与 AsyncResource 子集已实现；createHook、execution/trigger async ID 与完整资源生命周期未支持 | `tools/node-compat/async-hooks.cjs`<br>`crates/cavetto-spidermonkey/src/spidermonkey/async_context.rs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r6-ci-final.json`<br>`tools/node-compat/r6-context.cjs` |
| `buffer` | — | 是 | 部分实现 (`partial`) | `R11.1` | 14 | 已测：Linux 对照 Node 24.24.0 验证 UTF-8 的 Buffer.from、byteLength、toString 字节范围和 TextEncoder.encodeInto；Linux SpiderMonkey 文件流用例覆盖孤立代理项、截断序列和受限目标视图<br>共享 JS 适配只覆盖部分接口。其他编码、流式解码及非标准参数仍需逐项验证 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/host-globals.cjs`<br>`tools/node-compat/README.md`<br>`tools/node-compat/official-baseline.cjs`<br>`tools/node-compat/encoding-smoke.cjs`<br>`tools/node-compat/verify-encoding.cjs`<br>`docs/evidence/node-utf8-linux-2026-12-20.json` |
| `child_process` | — | 否 | 未实现 (`unimplemented`) | `R13` | 8 | 宿主授权下的可选能力，当前未暴露进程创建/管道接口 | `docs/specs/node-compat.md` |
| `cluster` | — | 否 | 未实现 (`unimplemented`) | `R13` | 13 | 依赖多进程与 worker 模型，当前未实现 | `docs/specs/node-compat.md` |
| `console` | — | 否 | 未实现 (`unimplemented`) | `R11.5` | 25 | 全局 console 存在于 bootstrap.js，但 require("console") 未注册为内置模块 | `crates/cavetto-spidermonkey/src/bootstrap.js`<br>`docs/specs/node-compat.md` |
| `constants` | — | 是 | 部分实现 (`partial`) | `R11.5` | 240 | 仅从 fs 模块提供文件系统常量子集；不是完整 240 项 OS/errno/信号常量表 | `tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/builtin-registry.json`<br>`tools/node-compat/README.md` |
| `crypto` | — | 是 | 部分实现 (`partial`) | `R8` | 77 | 已测：R8.1 AES-CBC/CTR/GCM 与 ChaCha20-Poly1305 加解密/分片边界；R7 RSA/ECDSA/Ed25519 签名验签与 Node 双向互通；R6 Hash/HMAC/PBKDF2/HKDF/WebCrypto 密钥句柄；jose/node-jose/jsonwebtoken 真实 npm 工作负载；R8.2.1–R8.2.4 RSA-OAEP 加解密（SHA-1/256/384/512、label、密钥生成、WebCrypto RSA-OAEP）；R8.2.5 RSA-PSS SHA-1/256/384/512 与 saltLength（-2/-1/0/16）；R8.2.8 jose/node-jose RSA-OAEP-256 JWE 互操作；R8.4 scrypt RFC 7914 同步/异步向量与 WebCrypto HKDF deriveBits/deriveKey 及错误边界；R8.3 ECDH P-256/P-384 与 X25519 密钥协商（createECDH、diffieHellman、WebCrypto deriveBits/deriveKey、raw/JWK/PKCS8 导入导出）；R8.5 加密 PKCS#8/PEM 与 DER 导入导出（PBES2+PBKDF2-SHA256+AES-128/256-CBC、错误口令失败、Node 固定向量互通）<br>AES-CBC/CTR/GCM、ChaCha20-Poly1305、Hash/HMAC、PBKDF2/HKDF、scrypt、RSA/ECDSA/Ed25519 签验、RSA-OAEP 与 RSA-PSS 参数、ECDH/X25519 密钥协商、加密 PKCS#8/PEM（PBES2+PBKDF2-SHA256+AES-128/256-CBC）、KeyObject 与 RSA/EC/X25519 密钥生成子集；X509Certificate、流式 AEAD 语义、其他加密导出 cipher/KDF 变体等未实现 | `crates/cavetto-spidermonkey/src/node_crypto.rs`<br>`crates/cavetto-spidermonkey/src/node_cipher.rs`<br>`crates/cavetto-spidermonkey/src/node_asymmetric.rs`<br>`tools/node-compat/crypto.cjs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r81-ci-final.json`<br>`docs/evidence/node-r7-ci-final.json`<br>`tools/node-compat/r81-cipher.cjs`<br>`tools/node-compat/r7-asym.cjs`<br>`docs/evidence/node-r82-rsa.json`<br>`tools/node-compat/r82-rsa.cjs`<br>`docs/evidence/node-r84-scrypt-hkdf.json`<br>`tools/node-compat/r84-scrypt-hkdf.cjs`<br>`docs/evidence/node-r83-ecdh.json`<br>`tools/node-compat/r83-ecdh.cjs`<br>`docs/evidence/node-r85-encrypted-pkcs8.json`<br>`tools/node-compat/r85-encrypted-keys.cjs` |
| `dgram` | — | 否 | 未实现 (`unimplemented`) | `R9.6` | 2 | 未提供 UDP 能力与授权模型 | `docs/specs/node-compat.md` |
| `diagnostics_channel` | — | 是 | 部分实现 (`partial`) | `R11.8` | 6 | 最小 channel/subscribe/publish/tracingChannel 表面；无完整诊断通道语义与性能观测 | `tools/node-compat/optional.cjs`<br>`tools/node-compat/README.md` |
| `dns` | — | 是 | 部分实现 (`partial`) | `R9.3` | 50 | 已测：受权 hostname lookup 与拒绝路径<br>仅 hostname lookup 子集，依赖 network.dns.lookup 显式授权；Resolver 与 MX/TXT/SRV 等记录查询未实现；DNS 授权不扩张 TCP 权限 | `tools/node-compat/dns.cjs`<br>`crates/cavetto-spidermonkey/src/node_io.rs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-p0-source-audit.md` |
| `dns/promises` | — | 是 | 部分实现 (`partial`) | `R9.3` | 46 | 同 dns：仅 lookup 子集；记录查询未实现 | `tools/node-compat/dns.cjs`<br>`tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/README.md` |
| `domain` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 4 | Node 已弃用的旧式错误域模型，不在兼容目标内<br>deprecated legacy API | `docs/specs/node-compat.md` |
| `events` | — | 是 | 部分实现 (`partial`) | `R11.3` | 17 | 纯 JS events shim；封装完整 EventTarget/错误语义未逐项验证 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/README.md`<br>`tools/node-compat/official-baseline.cjs` |
| `fs` | — | 是 | 部分实现 (`partial`) | `R10` | 107 | 已测：open/close/read/write/readv/writev/fstat/truncate/sync；FileHandle 与范围读写流、描述符配额；权限撤销、generation 隔离与资源归零；graceful-fs 真实依赖；Linux 对照 Node 24.24.0 验证 FileHandle.close 单次通知、受限字符串长度读取与非法写入拒绝；readv、writev 与 readdir 的回调参数同步校验<br>仅应用沙盒 node-files 根，拒绝越界/符号链接逃逸/特殊文件；标志、元数据与异步取消语义为子集；watcher 未实现；FD 为虚拟描述符 | `crates/cavetto-spidermonkey/src/node_files.rs`<br>`crates/cavetto-spidermonkey/src/node_io.rs`<br>`tools/node-compat/fs.cjs`<br>`tools/node-compat/fs-handles.cjs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r4-final.json`<br>`tools/node-compat/fs-handles-smoke.cjs`<br>`tools/node-compat/fs-arguments-smoke.cjs`<br>`docs/evidence/node-utf8-linux-2026-12-20.json` |
| `fs/promises` | — | 是 | 部分实现 (`partial`) | `R10` | 33 | 已测：Linux 对照 Node 24.24.0 验证 FileHandle.close 单次通知、受限字符串长度读取与非法写入拒绝<br>复用 fs 子集与虚拟描述符；watcher/完整标志与元数据未实现 | `crates/cavetto-spidermonkey/src/node_files.rs`<br>`tools/node-compat/fs.cjs`<br>`tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/fs-handles.cjs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r4-final.json`<br>`tools/node-compat/fs-arguments-smoke.cjs`<br>`docs/evidence/node-utf8-linux-2026-12-20.json` |
| `http` | — | 是 | 部分实现 (`partial`) | `R9.4` | 22 | 已测：HTTP/1.1 客户端与服务端；Express/Koa/ws 真实 npm 工作负载与 TLS；1000 并发连接与权限撤销；非法帧/Content-Length 冲突拒绝<br>Hyper HTTP/1.1 客户端/受权 loopback 服务子集；无连接池/keep-alive 完整语义；请求/响应体 8 MiB、单请求每连接、无 HTTP/2/转发代理；严格 CSP 下 Fastify 5.6 因 new Function 被拒绝 | `crates/cavetto-spidermonkey/src/node_server.rs`<br>`crates/cavetto-spidermonkey/src/node_io.rs`<br>`tools/node-compat/http.cjs`<br>`tools/node-compat/http-server.cjs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r5-ci-final.json`<br>`tools/node-compat/r5-express.cjs`<br>`tools/node-compat/r5-koa.cjs`<br>`tools/node-compat/r5-fastify.cjs` |
| `http2` | — | 是 | 明确不支持 (`unsupported`) | `R9.5` | 11 | createServer/createSecureServer/connect 为显式 unsupported stub（ENOTSUP），不伪造成功 | `tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/optional.cjs` |
| `https` | — | 是 | 部分实现 (`partial`) | `R9.4` | 6 | 复用 TLS/HTTP 子集；必须校验证书，无完整 Agent/连接池配置 | `tools/node-compat/https.cjs`<br>`crates/cavetto-spidermonkey/src/node_server.rs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r5-ci-final.json` |
| `inspector` | — | 否 | 未实现 (`unimplemented`) | `R13` | 9 | 需与 Cavetto DevTools 对齐，当前未实现 Node inspector 协议 | `docs/specs/node-compat.md` |
| `inspector/promises` | — | 否 | 未实现 (`unimplemented`) | `R13` | 9 | 同 inspector | `docs/specs/node-compat.md` |
| `module` | — | 否 | 未实现 (`unimplemented`) | `R12.3` | 21 | 依赖模块加载器/解析语义，当前未提供 node:module 兼容面 | `docs/specs/node-compat.md` |
| `net` | — | 是 | 部分实现 (`partial`) | `R9.1` | 16 | 已测：受权 TCP/TLS 客户端连接；并发连接配额、撤销与资源关闭；1000 连接压力回归<br>TCP 客户端与受权 loopback ingress 子集；raw TCP server/listener API 未实现；socket 端点由宿主选择，TLS 验证强制 | `tools/node-compat/net.cjs`<br>`crates/cavetto-spidermonkey/src/node_host.rs`<br>`crates/cavetto-spidermonkey/src/node_server.rs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r5-ci-final.json`<br>`tools/node-compat/run-linux-ci.sh` |
| `node:sea` | — | 否 | 未实现 (`unimplemented`) | `R13` | 5 | — | `docs/specs/node-compat.md` |
| `node:sqlite` | — | 否 | 未实现 (`unimplemented`) | `R10.7` | 5 | SQLite 能力与存储配额/隔离边界需单独评估 | `docs/specs/node-compat.md` |
| `node:test` | — | 否 | 未实现 (`unimplemented`) | `R13` | 17 | 评估作为上层应用测试工具的必要性，当前未实现 | `docs/specs/node-compat.md` |
| `node:test/reporters` | — | 否 | 未实现 (`unimplemented`) | `R13` | 5 | — | `docs/specs/node-compat.md` |
| `os` | — | 是 | 部分实现 (`partial`) | `R11.5` | 23 | 仅 homedir/hostname/platform/EOL 的固定最小表面；不暴露宿主真实 OS 信息 | `tools/node-compat/optional.cjs`<br>`tools/node-compat/README.md` |
| `path` | — | 是 | 部分实现 (`partial`) | `R11.7` | 16 | path-browserify 纯 JS 实现；不是完整 Node 24 path 跨平台语义 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/README.md` |
| `path/posix` | — | 否 | 未实现 (`unimplemented`) | `R11.7` | 16 | 未注册子路径；path 主模块可用但不代表 posix 子路径完整兼容 | `docs/specs/node-compat.md` |
| `path/win32` | — | 否 | 未实现 (`unimplemented`) | `R11.7` | 16 | 未注册子路径；Windows 对齐阶段需验证 | `docs/specs/node-compat.md` |
| `perf_hooks` | — | 是 | 部分实现 (`partial`) | `R11.8` | 15 | 仅暴露 globalThis.performance 映射；无完整 PerformanceObserver/Entry 语义 | `tools/node-compat/bootstrap.cjs`<br>`docs/specs/node-compat.md` |
| `process` | — | 是 | 部分实现 (`partial`) | `R11.5` | 67 | env/argv/nextTick/hrtime/事件空壳等最小表面；不伪造完整进程控制；version/versions 为固定兼容值而非宿主 Node 版本 | `tools/node-compat/process.cjs`<br>`tools/node-compat/README.md` |
| `punycode` | — | 否 | 未实现 (`unimplemented`) | `R11.7` | 6 | Node 24 仍为内置但已弃用；当前未注册 | `docs/specs/node-compat.md` |
| `querystring` | — | 是 | 部分实现 (`partial`) | `R11.7` | 7 | 纯 JS querystring shim；仅常用 parse/stringify/escape 表面 | `tools/node-compat/querystring.cjs`<br>`tools/node-compat/README.md` |
| `readline` | — | 否 | 未实现 (`unimplemented`) | `R13` | 8 | — | `docs/specs/node-compat.md` |
| `readline/promises` | — | 否 | 未实现 (`unimplemented`) | `R13` | 3 | — | `docs/specs/node-compat.md` |
| `repl` | — | 否 | 未实现 (`unimplemented`) | `R13` | 8 | — | `docs/specs/node-compat.md` |
| `stream` | — | 是 | 部分实现 (`partial`) | `R11.2` | 20 | 已测：readable-stream 基础 Transform 管道；官方样本中的 streaming 子集<br>readable-stream 4.7.0 浏览器 shim；仅选定的 stream 表面；stream/web、stream/consumers 未实现 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/README.md`<br>`tools/node-compat/official-baseline.cjs` |
| `stream/consumers` | — | 否 | 未实现 (`unimplemented`) | `R11.2` | 6 | — | `docs/specs/node-compat.md` |
| `stream/promises` | — | 是 | 部分实现 (`partial`) | `R11.2` | 2 | 仅 finished/pipeline（readable-stream 子集）；完整 Node 24 语义待验证 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/README.md` |
| `stream/web` | — | 否 | 未实现 (`unimplemented`) | `R11.2` | 18 | 当前未注册；不能以全局 Web Streams 存在冒充 node:stream/web 兼容 | `docs/specs/node-compat.md` |
| `string_decoder` | — | 是 | 部分实现 (`partial`) | `R11.7` | 1 | 纯 JS string_decoder 1.3.0 shim；有限编码/边界验证 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/README.md` |
| `sys` | → `util` | 否 | 未实现 (`unimplemented`) | `R11.7` | 35 | Node 弃用的 util 旧别名；当前 registry 未注册 sys | `docs/specs/node-compat.md` |
| `timers` | — | 是 | 部分实现 (`partial`) | `R11.3` | 7 | 已测：定时器创建/清除/取消与 generation 关闭<br>基于 Core 定时器桥的最小 setTimeout/Interval/Immediate 表面；重复定时器合并与取消有界；未实现所有 Node timer 选项/ref/unref 语义 | `tools/node-compat/timers.cjs`<br>`crates/cavetto-spidermonkey/src/node_tasks.rs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r6-ci-final.json` |
| `timers/promises` | — | 是 | 部分实现 (`partial`) | `R11.3` | 4 | setTimeout/setImmediate/Interval/scheduler 子集；AbortSignal 语义需逐项复核 | `tools/node-compat/timer-promises.cjs`<br>`tools/node-compat/README.md` |
| `tls` | — | 是 | 部分实现 (`partial`) | `R9.2` | 19 | 已测：受权 TLS 客户端/服务端握手；证书校验失败拒绝；1000 并发 TLS 连接与撤销<br>rustls 强制证书校验与受权端点；无完整 Node TLS 配置/会话复用/证书细节；TLS 身份由 Rust 持有，不向 JS 暴露密钥 | `tools/node-compat/tls.cjs`<br>`crates/cavetto-spidermonkey/src/node_host.rs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r5-ci-final.json`<br>`docs/evidence/node-r81-ci-final.json` |
| `trace_events` | — | 否 | 未实现 (`unimplemented`) | `R13` | 2 | — | `docs/specs/node-compat.md` |
| `tty` | — | 否 | 未实现 (`unimplemented`) | `R13` | 3 | — | `docs/specs/node-compat.md` |
| `url` | — | 是 | 部分实现 (`partial`) | `R11.7` | 14 | url + whatwg-url 组合；旧式 url.parse/format 与 Node 24 边界语义需复核 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/README.md` |
| `util` | — | 是 | 部分实现 (`partial`) | `R11.7` | 35 | npm util shim；仅常用格式化/继承/类型判断表面 | `tools/node-compat/builtin-registry.json`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-p0-local-baseline.json` |
| `util/types` | — | 是 | 未验证 (`unverified`) | `R11.7` | 43 | 已注册但回退为 util.types 或空对象；未验证导出覆盖与行为 | `tools/node-compat/bootstrap.cjs`<br>`tools/node-compat/builtin-registry.json` |
| `v8` | — | 否 | 未实现 (`unimplemented`) | `R13` | 23 | 跨引擎等价子集需单独裁决；当前无 V8 宿主接口 | `docs/specs/node-compat.md` |
| `vm` | — | 否 | 明确不支持 (`unsupported`) | `out_of_scope` | 10 | 严格 CSP 禁止 eval/new Function；不通过 eval 伪造隔离 VM | `docs/specs/node-compat.md`<br>`tools/node-compat/README.md` |
| `wasi` | — | 否 | 未实现 (`unimplemented`) | `R13` | 1 | WASI 实验性接口；按运行模型评估，当前未实现 | `docs/specs/node-compat.md` |
| `worker_threads` | — | 否 | 未实现 (`unimplemented`) | `R11.6` | 21 | 当前为单应用 realm/Worker 桥接实验，未提供 Node worker_threads API | `docs/specs/node-compat.md`<br>`tools/node-compat/README.md` |
| `zlib` | — | 是 | 部分实现 (`partial`) | `R10.6` | 154 | 已测：一次性压缩/解压与输出预算；流式分块预算与取消<br>原生 flate2 一次性压缩 + 浏览器 JS 流式子集；输出 8 MiB/流 64 MiB 上限；Brotli/Zstd 新 API 与完整 Node zlib 选项未实现 | `crates/cavetto-spidermonkey/src/node_io.rs`<br>`tools/node-compat/zlib.cjs`<br>`tools/node-compat/zlib-native.cjs`<br>`tools/node-compat/README.md`<br>`docs/evidence/node-r4-final.json` |

## 维护方式

```sh
# 需要 Node v24.24.0；参考端与 Cavetto registry 同步更新后重新生成
/path/to/node-v24.24.0/bin/node tools/node-compat/generate-api-ledger.cjs
/path/to/node-v24.24.0/bin/node tools/node-compat/generate-api-ledger.cjs --check
```

后续每个 R8.2–R13 功能 PR 更新对应模块的 `status`、`tested_surfaces`、`restrictions`、`evidence` 与 `source_refs`，并在存在真实运行证据后提升状态；六端对齐阶段把平台限制与裁决写入 `platform_limits`。
