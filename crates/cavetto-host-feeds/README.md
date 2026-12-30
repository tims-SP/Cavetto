# cavetto-host-feeds

> [架构定位](Cargo.toml) · `L2-services` · `DOM-CAP` · `CMP-HOST-FEEDS`

## 职责

[`parse` 和 `parse_foundation`](src/lib.rs) 解析 RSS 与 Atom，把文章描述转为纯文本，解析期间不加载外链。`Cache` 支持 OPML 导入导出。持久化时，`Cache::parts` 将订阅和阅读记录归入 `BusinessState`，将可刷新内容和刷新错误归入 `CachedState`。

## 调用方与边界

[Foundation 宿主](../cavetto-foundation-host/src/storage.rs)将解析结果转成[工作台](../../docs/product/features/FTR-ECO-002-foundation-workspace.md)文章。静态 [Web 宿主](../cavetto-rune-web-host/src/page.rs)复用[本地订阅读取](src/local.rs)和 [OPML 预览](src/directory.rs)。访问订阅源所需的授权见[能力与平台规范](../../docs/specs/capability-and-platform.md)。

## 测试与验证入口

在仓库根运行 `cargo test --locked -p cavetto-host-feeds --lib`，检查标记转纯文本、订阅状态和 OPML 导入。
