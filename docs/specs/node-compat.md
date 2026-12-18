# Node.js API 兼容建设规范（Linux 优先 / 六端对齐）

> **Status:** 现行兼容研究与分阶段实施规范（整合原 `NODE_API_COMPAT_LINUX_FIRST_PLAN` 与 `NODE_R82_CRYPTO_PROVIDER_DECISION`；台账见 [Node API 台账](node-api-ledger.md)）。

## 系统位置与跨域耦合

- **分层归属**：`crates/cavetto-spidermonkey`（L4 Node 兼容原生 Provider：`node_crypto.rs`、`node_asymmetric.rs`、`node_io.rs`、`node_host.rs` 等）、`tools/node-compat/`（CJS 兼容垫片、台账生成器与 Stage-A 测试）。
- **必须联检的邻居**：
  - 改加密/网络/文件系统权限边界 → 必须联检 [Capability & Platform](capability-and-platform.md)（[`AppGateway`](../../crates/cavetto-capability-gateway/src/app_gateway.rs::AppGateway) 与三空间 [`StorageSpaces`](../../crates/cavetto-core/src/storage.rs::StorageSpaces)，`node-files` 固定挂载于 `<app_sandbox>/storage/node-files`）。
  - 改 [SpiderMonkey](runtime-and-core.md#1-spidermonkey-js-运行时单一现行引擎) 宿主机宿主回调/WASI 构建 → 必须联检 [Runtime & Core](runtime-and-core.md)。
- **核心代码符号**：[`NodeConfig`](../../crates/cavetto-spidermonkey/src/node_host.rs::NodeConfig)、[`BinaryMetrics`](../../crates/cavetto-spidermonkey/src/node_binary.rs::BinaryMetrics)、[`Wake`](../../crates/cavetto-spidermonkey/src/node_io.rs::Wake)、[`api-ledger-policy.json`](../../tools/node-compat/api-ledger-policy.json)、[`run-stage-a.py`](../../tools/node-compat/run-stage-a.py::main)。

---

## 1. 定位、CSP 与安全边界

- **目标**：支撑 npm 生态所需 Node.js API（对照 Node.js `v24.24.0`），不是复制完整 Node 运行时或 Node-API/N-API 原生插件 ABI，明确不适配 `node:vm`。
- **严格 CSP 不变量**：全局 `APPLICATION_POLICY` 持续禁止 `eval`、`new Function` 与运行期 `WebAssembly.compile`（Fastify 5.6 因 `find-my-way` 无条件调用 `new Function` 记为 CSP 受限；Express/Koa/ws/pg/mysql2/redis/jose/jsonwebtoken 可在严格 CSP 下运行）。
- **权限不降级**：所有文件/网络/DNS 访问均走 `AppGateway` 与动态作用域；DNS 解析不自动扩张 TCP 权限；TLS 证书必须校验。

---

## 2. 阶段策略与密码学选型（R8–R13）

- **Linux 优先 → 六端对齐**：日常 PR 走 Linux 快速构建与回归（`.github/workflows/cavetto-node-async.yml`）；阶段 C 收束后集中推进六端（含 WASI/iOS/Android）对齐与完整矩阵 `workflow_dispatch` 验收。
- **RSA Provider 决策（R8.2–R8.6）**：RSA 加密（OAEP/PKCS#1 v1.5）、RSA 密钥生成及 PEM/DER/JWK 编解码统一采用纯 Rust `RustCrypto rsa 0.10`（可无障碍进入 WASI/Web、iOS、Android），保留现有 `ring` 签名路径；不引入 `aws-lc-sys` 裸 C/FFI 构建依赖进入核心加密边界。
- **诚实台账与固定分母**：对照样本固定在 `tools/node-compat/official-cohorts.json`，严禁靠删失败断言或把 `SKIP`/`导出同名` 算作兼容率。每次阶段推进同步更新 `api-ledger-policy.json`、[Node API 台账](node-api-ledger.md) 与 `docs/evidence/node-*.json`。
