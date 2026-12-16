# R8.2.0 RSA 加密/密钥生成 Provider 选型决策（2026-12-17）

> 范围：Issue #59 阶段 B / R8.2（RSA-OAEP、`publicEncrypt`/`privateDecrypt`、WebCrypto RSA-OAEP、`generateKeyPair(Sync)`、RSA-PSS 参数、密钥格式、密钥句柄与异步队列）。
> 约束：不自研 RSA 底层数学；不引入与 `node-compat-web` WASI 构建冲突的原生 C 依赖；不改变现有授权、配额与密钥所有权边界。

## 1. 现状核对

`crates/cavetto-spidermonkey/Cargo.toml` 现有密码学依赖：

| 依赖 | 版本 | 现有用途 | 是否覆盖 R8.2 |
|---|---|---|---|
| `ring` | 0.17 | 现有 RSA PKCS#1 v1.5 / PSS 签名与验签、ECDSA/Ed25519、AES-GCM/ChaCha20、随机数 | **否**：ring 不提供 RSA 加密/OAEP 与 RSA 密钥生成 |
| `p256` / `p384` | 0.13 | EC 签名、密钥解析 | 否（曲线不同） |
| `pkcs8` / `spki` / `pkcs1` / `sec1` | 0.10 / 0.7 | 密钥 DER/PEM 编解码 | 仅格式能力，无 RSA 原语 |
| `aes` / `cbc` / `ctr` / `cipher` | — | AES 对称模式 | 否 |
| `hmac` / `sha2` / `zeroize` / `base64` | — | 摘要/派生/清零/编码 | 复用 |

`node-compat-aws-lc` feature 目前只会切换 `rustls/aws_lc_rs`；`aws-lc-rs` 不是直接依赖，且 `aws-lc-rs 1.19.0` 已存在于本地 cargo 缓存（随 rustls 可选路径）。crates.io 上 RustCrypto `rsa 0.10.0`（MSRV 1.87，默认 feature `std` / `encoding` / `getrandom`，内置 `oaep`、`pkcs1v15`、`pss` 模块）已确认可获取。

## 2. 候选对比

| 维度 | ring 0.17 | RustCrypto `rsa 0.10` | AWS-LC (`aws-lc-rs` 1.19 / `aws-lc-sys`) |
|---|---|---|---|
| RSA-OAEP 加密/解密 | 不支持 | 支持 `Oaep`（SHA-1/256/384/512、MGF1、label） | `PublicEncryptingKey` / `PrivateDecryptingKey` 支持 OAEP SHA-1/256/384/512 与 label |
| RSA 密钥生成 | 不支持 | 支持 `RsaPrivateKey::new`（依赖 `rand_core`，可接系统随机源） | 支持 2048/3072/4096 生成 |
| 与现有 RSA 签名路径 | 已是签名/验签实现 | 可并用（签名继续用 ring，或统一迁移） | 可并用；现有 `node-compat-aws-lc` 仅覆盖 rustls |
| WASI / Web 构建 | 已支持（node-compat-web） | **纯 Rust，可直接进入 WASI/Web、iOS、Android** | C/汇编与 CMake/bindgen 构建链，WASI 浏览器目标存在高风险，需额外验证 |
| 与现有密钥格式生态 | ring 自己解析 PKCS#8/PKCS#1 | 自带 `encoding`（pkcs1/pkcs8/spki），可经 DER 与现有 `pkcs8 0.10` 互转 | 需额外 DER 转换 |
| 性能 | 现有路径快 | 纯 Rust，2048 位加解密/生成比 AWS-LC 慢，需基准 | 最快（AWS-LC 优化汇编） |
| 依赖/升级成本 | 已存在 | 新增纯 Rust 依赖树，无 C 构建 | 需把 `aws-lc-rs` 提升为直接依赖并承受 C 构建与交叉编译矩阵 |
| 可迁移到六端 | 已覆盖 | 纯 Rust 六端一致 | WASI/部分移动交叉编译成本高 |

## 3. 决策

1. **R8.2–R8.6 的 RSA 加密（OAEP/PKCS#1 v1.5）、RSA 密钥生成与 PEM/DER/JWK 导入导出统一使用 RustCrypto `rsa 0.10`**（默认 feature `std`、`encoding`、`getrandom`；通过 `node-compat` / `node-compat-web` 引入，不引入 C 依赖）。
   - 原因：唯一同时满足「不自行实现 RSA 数学」「六端（含浏览器 WASI）可构建」「具备 OAEP + keygen + 标准编码」的方案；与现有 RustCrypto `pkcs8`/`spki`/`pkcs1`/`sha1`/`sha2`/`zeroize` 生态一致。
   - 现有 `ring` RSA 签名/验签路径保持不变，避免在一个 PR 内改动已验收行为；R8.2.5 的 RSA-PSS 参数扩展可继续复用 ring，或在基准后评估统一迁移。
2. **`aws-lc-rs` 不作为 R8.2 实现依赖**，只保留为现有 `node-compat-aws-lc` TLS 可选路径与后续性能对照基准（R8.2.9 可在 Linux 上以 Node/OpenSSL 作为独立参考，不要求把 AWS-LC 引入 Core 加密 provider）。
3. **不引入 `aws-lc-sys` 直接调用**；不使用 `unsafe` FFI 实现 RSA 数学。
4. 需要明确记录的差异：RustCrypto RSA 与 OpenSSL 在错误消息、填充校验细节、超大密钥生成耗时上可能不同；所有行为差异以官方 Node 参考 verdict 与 Core verdict **分别记录**（`official-cohorts.json` 已预先固定 R8.2 的 14 个官方样本，分母不随实现调整）。

## 4. 接入设计（R8.2.1–R8.2.9）

- **依赖**：`crates/cavetto-spidermonkey/Cargo.toml` 增加可选依赖 `rsa = { version = "0.10", default-features = false, features = ["std", "encoding", "getrandom", "sha1"] }`，并加入 `node-compat` 与 `node-compat-web` feature 列表；`Cargo.lock` 同步更新。
- **Rust provider**（`node_asymmetric.rs` + `node_crypto.rs`）：
  - 在 `AsymKey` 中保留现有 ring 签名状态，同时为 RSA 密钥保存可复用的 RustCrypto 公钥/私钥句柄（惰性构造或导入时构造），避免每次操作重复解析 DER。
  - 新增 `asym.encrypt` / `asym.decrypt` 操作：参数 `padding`（`oaep` / `pkcs1`）、`hash`（`sha1`/`sha256`/`sha384`/`sha512`）、`label`（base64 或字节数组）、`mgf1Hash`（R8.2.1 先要求与 OAEP hash 相同，或按 Node 语义校验）。错误路径返回 `EINVAL`/`ERR_OSSL_*` 语义的显式错误，不泄漏明文。
  - `generateKeyPair(Sync)` RSA 使用 `RsaPrivateKey::new` + 现有派生公钥编码路径；保持 2048–4096 位与既有 `rsa_validate` 策略。
  - 句柄仍走现有 `asym` 表与任务队列（`node_tasks`），保持容量/所有权/关闭清理逻辑；不新增独立密钥表。
- **JS 表面**（`tools/node-compat/crypto-asymmetric.cjs`、`crypto.cjs`）：
  - R8.2.1/R8.2.2：`publicEncrypt(key, buffer, options)`、`privateDecrypt(key, buffer, options)`；`options` 支持 `oaepHash`、`oaepLabel`、`padding` 常量与默认 `RSA_PKCS1_OAEP_PADDING`。
  - R8.2.3：WebCrypto `RSA-OAEP`（`encrypt`/`decrypt`/`importKey`/`exportKey`/`generateKey`），复用 `asym.encrypt`/`asym.decrypt` 与密钥句柄。
  - R8.2.4：`generateKeyPair(Sync)` 的 `rsa` 类型与 `publicKeyEncoding`/`privateKeyEncoding`。
  - R8.2.6/R8.2.7：复用 `KeyObject` 的导入导出、提取性与句柄释放路径。
- **测试与证据**：
  - Rust 单测：OAEP SHA-1/256/384/512 加解密、label 一致性/不匹配失败、篡改密文失败、错误 hash/密钥类型拒绝、生成密钥位长边界。
  - JS/官方样本：`official-cohorts.json` 已固定 14 个 R8.2 官方样本；每个阶段 PR 同步 API 台账 `tools/node-compat/api-ledger-policy.json`、生成器检查、`docs/evidence/node-r82-*.json`（使用 `evidence-schema.json` 统一封装）与 `python3 tools/docs_catalog.py --check`。
  - 生态：R8.2.8 的 `jose` RSA-OAEP JWE、`node-jose`、`jsonwebtoken` 实测脚本放在 `tools/node-compat/`，固定 fixture。
  - R8.2.9：Linux 官方测试 + 性能压测（2048/3072/4096、1000 并发）+ GC/取消/关闭/隔离/非法密钥/篡改密文/异常输入回归；通过 `run-stage-a.py --level acceptance` 汇总。

## 5. 待后续 PR 落地（不在本决策 PR 修改代码）

1. PR-R8.2.1：增加 `rsa` 依赖 + `asym.encrypt`/`asym.decrypt`（OAEP）+ Rust 单测。
2. PR-R8.2.2：JS `publicEncrypt`/`privateDecrypt`（含 `oaepHash`/`oaepLabel`/默认 padding）+ JS 测试。
3. PR-R8.2.3–R8.2.7：WebCrypto RSA-OAEP、`generateKeyPair(Sync)`、PSS 参数、密钥格式与句柄复用。
4. PR-R8.2.8–R8.2.9：生态实测、性能压测、官方样本运行与证据收束、台账四同步。