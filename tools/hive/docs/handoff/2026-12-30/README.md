# 第 186 轮 Linux 与 Web 交接

[接手步骤](../README.md) · [第 185 轮](../2026-12-29/README.md#第-185-轮-linux-与-web-接续开发) · [产品任务](../../../../../docs/product/catalog.json#/delivery/tasks) · [产品决策](../../../../../docs/product/catalog.json#/delivery/decisions) · [分工与复核](../../checklist/README.md)

[PR #192](https://github.com/tims-SP/Cavetto/pull/192) 从 `iterate/20261224-resume` 指向 `main`。本轮代码从 `0b708921ffed2788c26d05b04087d9ae59f361e7` 推至 `742575b5ce0c0c5049078f7c674cf39f97b1e2cb`。核对远端时，自 `2cf04379` 起共 137 笔，含积压 61 笔、上轮 60 笔（含交接）和本轮 16 笔。目标分支为 `a8dfab27`，共同祖先为 `06c683d5`。后续纯文档提交另计。

## 已落地的源码

- Web 正式站点接入[签名应用的订阅文件选择](../../../../../packages/cavetto-sdk/README.md#在正式-web-站点选择订阅文件)。新装和更新后默认阻止请求，试用版不开放。每次选择须确认接收方，交付前重核安装版本与权限。Books 保存恢复副本前比对主索引和旧副本，避免覆盖其他会话的更新。
- Linux 在安装确认前查找可显示签名应用名称的本机字体。仍可能缺字时提示核对应用 ID 和发布者指纹。Node 兼容层修复异步定时器订阅失败后的句柄释放，补充按文件显示的覆盖率与未覆盖行。
- [Rune](../../../../../docs/specs/rune-backend.md#画布和图表) 按动画目标协商 `ClipRect`，将采样矩形用于子树绘制与指针命中。仅覆盖标识唯一且不滚动的 Container、Row、Column 和 Button。任意内容裁剪仍待处理。

## 派工与接续

12 月 30 日 00:00:23 UTC 起按派工记录统计，现有 Hive Pool 调用 Codex CLI 共 71 单，开发 63 单、复核 8 单，实际并发峰值 11。该统计不含最终静态复核，派工量不代表完成功能数。新增的 [`--source-only` 与 `--follow-develop`](../../../flow/README.md#连续实施同一批生产功能) 仅做静态核对，本轮派工未使用这两个入口。

接续时由调度席按同一版本和业务范围接入具名批次，实施席分域交回提案，效率席跟踪空档与阻塞。主控处理跨域决策、集成和推送。源码模式仅生成提案，不能用作正式预检或验收。本轮授权限当前环境、Linux 和 Web，由主控核对上述分支后小步普通推送。接手时重新确认授权。

## 检查范围与首败

- `9ab3744c` 的 Rune Web 默认与 `static-web` 两种配置通过 `cargo check`，两套 TypeScript 检查和九份 JS 发布构建与语法检查通过。
- Web Picker 首次检查时，静态架构检查所用的 Tree-sitter Rust 解析器无法解析 `9ab3744c` 的 `match` 模式字段上的 `cfg`。原代码可由 `rustc` 编译。`742575b5` 仅改动 `crates/cavetto-spidermonkey/src/lib.rs`，将安装代次校验移到单独的条件分支。
- `742575b5` 的 WASI Web 普通与 `devtools` 两种配置通过 `cargo check`，七个 Hive Python 文件编译通过。以 `0b708921` 为基线，静态架构检查 `check --all` 扫描 1,668 个文件，无硬错误，20 条提示中已复核 13 条，接口组发现一处 `ClipRect` 命名问题待修。Linux 桌面编译结论待补。

## 仍待处理

- 保留[Books 快速操作首败](../2026-12-29/README.md#本批统一验收)。输入后立即保存或查找仍可能点击旧画面，需在新画面重试，禁止重放旧点击。`M1-CI` 仍为验收失败，保留 `d3570cc` 交互包缺少 sidecar 和 Web 预览桥 404 的记录。
- Linux Foundation 尚需接入已授权的远程保存提供方。`M5-SERVER` 和 `M1-RUNE-MOTION-RFC` 仍待分析。目录未销项，本轮未做 Linux 或 Web 真实运行、输入和绘制验证，未完成正式验收或合入。
