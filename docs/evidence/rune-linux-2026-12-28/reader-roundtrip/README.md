# Reader 与收藏板的返回路径

2026-12-28 UTC，Release 应用 `cb522927b189f9aedb112a322861f07f0b10b308`。本组补充[工作台](../../../product/features/FTR-ECO-002-foundation-workspace.md)和[文章保存](../../../product/features/FTR-ECO-003-article-save.md)的本地验证。五次运行使用相同的 Shell、Reader、Board 和 Files 应用包。发布工具单列摘要，见[观测记录](observations.json)。

**Linux 原生窗口可以从第二页返回上次请求保存的文章。** 在 1180 × 920 的 Xvfb 桌面用 XTEST 点击 26 次。按界面顺序，首篇 Harbor Notes 在修订 20 选中，21 打开保存选择器，23 收到 Files 的 Verified 回执。读回 Documents 中唯一文件的全部 49 字节，摘要匹配合成原文。

| 操作 | 场景修订 | 窗口实况 |
| --- | ---: | --- |
| 翻到第二页，点最后一篇 | 26 → 27 | [Meadow Notes，6 / 6](board-page-two.png)，有返回按钮 |
| 点 Return to last save request | 28 | [Harbor Notes，1 / 6](board-returned.png)，恢复第一页四行，返回按钮消失 |
| 点 Open in Reader，再打开 Files | 29 → 30 | Reader 标题和正文匹配首篇，Files 仍只有原文件 |

返回画面稳定后第 146、625、1124 毫秒均为修订 28。三次查询均未显示保存选择器，原文件的 inode、修改时间、长度及字节不变，引用索引也未改变。该结论限于可观察的界面和存储。未追踪每条 VM 内部消息。

## 独立的工作台和预览样本

| 环境 | 点击 / 截图文件 | 实测范围 |
| --- | ---: | --- |
| Linux X11，960 × 680 | 21 / 20 | 在 Control 打开 Reader 后代次保持不变，切换亮色并从最近访问重开，重启保留亮色且不带入旧最近访问 |
| Linux X11，320 × 568 | 21 / 20 | 深色与亮色标题、正文均有像素。[窄窗亮色首屏](reader-narrow.png)的正文下缘仍有裁切，未验证全文可见 |
| Chromium 156 Web Preview，OPFS | 77 / 26 | 三次启动，导入本地 RSS、从收藏回到第二篇、重启继续阅读、损坏索引隔离与恢复 |
| 同一浏览器，IndexedDB | 80 / 27 | 同一流程，另验证 1,083,586 字节的目录列表被拒绝，搜索入口不显示 |

Web 两组均在第一次启动后至少 31 秒才切换布局。第二次启动以本地源的第二条 ID 和阅读页号 0 核对检查点，点击继续阅读。第 2 版收藏文档中仅有该 ID。第三次启动前，驱动在隔离库写入错误的收藏 ID 和书架格式。重试和再次收藏均不能覆盖损坏记录。**由驱动放回原先保存的有效索引后**，点击重试才恢复第二篇，书架恢复原文与书签。自动修复、Web 上的跨页返回、旧输入排队竞态和其他平台均未由这五次运行验证。

两组预览都因 WebGPU 适配器不可用而在初始化时回退 CPU。六次启动各有八个实例，首帧均有绘制。复核跳过顶部 48 像素并仅比较画布不透明区，画布与页面的最大通道平均差均为 0。没有 WebGPU 或独立站点的通过结论。

## Linux 窄窗滚动补测

另开一个 320 × 568 的 Xvfb 窗口，使用同一组 Release 应用和默认欢迎文章。从首页打开 Reader，切换亮色主题，再从最近访问重开。[首屏](reader-narrow.png)只露出第五行的顶部。在正文坐标 (160, 465) 用 XTEST 向下滚三格，[整篇正文](reader-bottom.png)随即显示，末句以 “files untouched.” 结束。在原处向上滚三格，整张窗口截图与首屏逐字节相同。

[滚动记录](rolling.json)中，正文顶端从 424.75 移到 374.75，再回到 424.75，可见高度从 99.25 增至 135。三帧均为场景修订 8，页码始终为 1 / 1。将下滚截图的正文区域放大三倍，用 Tesseract 5.5.0 英文单段模式识别，合并空白后与欢迎文章的 168 个字符一致。此补测单独归档，校验和覆盖新图和记录，原核验脚本仍只检查前五次运行。

## 复核

在本目录运行 `sha256sum -c SHA256SUMS` 和 `python3 -IBO verify.py`。核验脚本重建合成 RSS 和预期导出，检查保留的三张原图、动作和拒绝条件。归档前已在采集环境核对 99 份截图摘要和六份画布回执，重算 Reader 文字像素及画布差异。未归档的原始报告与其余帧只保留摘要或选取的数值，不能仅靠摘要复证现场。

- `board.readback` 记录修订和窗口标题 OCR。跨页驱动独立运行，归档记录其摘要。复现时用 `foundation_x11.FoundationWindow` 和临时配置，按 `verify.py` 中的顺序生成六条 RSS 并逐篇收藏，随后依表操作。六个标题按看板次序列出，RSS 输入次序相反。
- `workspace` 按宽度区分。各主题的 `ink` 依次为标题和正文前景像素数。
- `preview` 按存储区分。`events` 依次为启动序号、操作控件、观察控件和前后场景修订。`frames` 依次为实例数、首帧序号、修订、不透明比例、两图较小的通道标准差和最大通道平均差。`readbacks` 依次为原始画布回执和对应 PNG 的 SHA256。

以下四组从含匹配应用包和平台文件的仓库根执行。使用独立空输出目录，并将变量指向对应的发布工具和浏览器。

```sh
python3 -Bu tools/e2e/run-linux-workspace.py --profile release --host "$HOST" --cli "$CLI" --width 960 --height 680 --out "$OUT/wide"
python3 -Bu tools/e2e/run-linux-workspace.py --profile release --host "$HOST" --cli "$CLI" --width 320 --height 568 --out "$OUT/narrow"
for store in OPFS IndexedDB
do
  python3 -Bu tools/e2e/run-web-foundation.py --profile release --web-bridge "$BRIDGE" --cli "$CLI" --executable "$CHROMIUM" --storage "$store" --out "$OUT/$store"
done
```
