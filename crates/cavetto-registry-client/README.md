# cavetto-registry-client

> [架构定位](Cargo.toml) · `L3-core` · `DOM-ECO` · `CMP-CAVETTO-CORE`

## 职责

[`Client::list` 和 `Client::download`](src/transport.rs) 从回环应用仓库读取目录，按 `Release` 指定的应用标识和版本下载候选包。只有启用 `publisher` 功能时才提供 `Client::publish`。

## 调用方与边界

[CLI](../cavetto-dev-cli/src/registry.rs) 和[桌面应用管理器](../cavetto-dev-host/src/bin/cavetto/manager/registry.rs)共用客户端。目录条目只供选择。[`Candidate::verify`](src/lib.rs) 用调用方提供的公钥验签，并核对请求的应用和版本。通过验证的 `Download` 仍须遵循[独立应用](../../docs/product/features/FTR-ECO-005-independent-apps.md)的安装审批流程。签名与安装边界见[运行时与核心规范](../../docs/specs/runtime-and-core.md)。

## 测试与验证入口

在仓库根运行 `cargo test --locked -p cavetto-registry-client --lib`，检查回环地址、目录元数据和从选择到下载的版本一致性。
