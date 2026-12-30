# cavetto-host-images

> [架构定位](Cargo.toml) · `L2-services` · `DOM-CAP` · `CMP-HOST-IMAGES`

## 职责

[`metadata` 和 `decode`](src/lib.rs) 读取图片信息和像素。`Edits` 记录编辑操作，`Preview` 生成预览和缩略图，`export_png` 对原始字节应用编辑后返回新的 PNG 字节，保留原图。

## 调用方与边界

[Foundation 宿主](../cavetto-foundation-host/src/providers.rs)为[工作台图库](../../docs/product/features/FTR-ECO-002-foundation-workspace.md)读取选定图片，保存编辑记录并处理导出。图片处理函数不选择文件或写入导出目录。访问范围见[能力与平台规范](../../docs/specs/capability-and-platform.md)。

## 测试与验证入口

在仓库根运行 `cargo test --locked -p cavetto-host-images --lib`，检查变换结果、无效输入、预览尺寸和预览与导出的一致性。
