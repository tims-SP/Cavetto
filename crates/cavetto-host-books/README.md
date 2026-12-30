# cavetto-host-books

> [架构定位](Cargo.toml) · `L2-services` · `DOM-CAP` · `CMP-HOST-BOOKS`

## 职责

[`Book::parse`](src/lib.rs) 在内存中读取 TXT、Markdown、HTML 和 EPUB，提取书名、作者、章节和段落。`Book::chapter` 把阅读位置映射到章节。解析时不执行脚本、不访问外链，也不把 EPUB 条目解压到文件系统。

## 调用方与边界

[Foundation 宿主](../cavetto-foundation-host/src/providers.rs)管理[工作台](../../docs/product/features/FTR-ECO-002-foundation-workspace.md)的书架、进度、书签和摘录。静态 Web 通过 [`parse_local_epub`](../cavetto-rune-web-host/src/page.rs) 复用 EPUB 解析，其他文本格式由 [Web 工作台](../../platforms/web/cavetto-foundation.js)处理。文件访问遵循[能力与平台规范](../../docs/specs/capability-and-platform.md)。

## 测试与验证入口

在仓库根运行 `cargo test --locked -p cavetto-host-books --lib`，检查多语言文本定位、HTML 可见正文和 EPUB 章节顺序。
