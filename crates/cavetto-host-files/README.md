# cavetto-host-files

> [架构定位](Cargo.toml) · `L2-services` · `DOM-CAP` · `CMP-HOST-FILES`

## 职责

在 Unix 和 Windows 上，[`Directory::open_selected`](src/scoped.rs) 将文件操作限定在选定目录内。`read` 限制读取大小，`publish` 仅在提供的旧内容仍与文件一致时允许替换。Linux、Android 和 Windows 还支持[本地文件管理](src/local.rs)和 [WebDAV 传输](src/dav.rs)。[`SubtitleRequest`](src/lib.rs) 将一次字幕读取绑定到选定的 WebDAV 文件版本。

## 调用方与边界

[Runtime 夹具](../cavetto-runtime/src/fixtures.rs)负责文件访问策略，使用 `Directory` 读写，在[依赖声明](../cavetto-runtime/Cargo.toml)中关闭默认的 `webdav` 功能。[工作台](../../docs/product/features/FTR-ECO-002-foundation-workspace.md)面向用户开放的文件操作还受[平台能力与授权](../../docs/specs/capability-and-platform.md)约束。

## 测试与验证入口

在仓库根运行 `cargo test --locked -p cavetto-host-files --lib`，检查拒绝覆盖、取消传输和字幕单次读取。用 `cargo check --locked -p cavetto-host-files --no-default-features` 检查本地文件配置。
