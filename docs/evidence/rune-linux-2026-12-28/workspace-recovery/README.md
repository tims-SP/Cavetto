# 工作台恢复与权限回归

本组补充 FTR-ECO-002、FTR-ECO-003 和 FTR-ECO-004 的本机证据。关注损坏收藏、阅读位置与共享存储，保留修复前的结果作为对照。执行目录与用户库隔离，使用本机回环、临时 X11 桌面和 Chromium 156 CPU 路径。

## 收藏板修复

错误的旧版文章 ID 或不完整的摘录快照会在文档解析时抛错。原应用没有把这两类拒绝转成请求失败，导致预览第三次启动时 Worker 退出。修复在应用消息入口准确识别这两类错误。解析器仍拒绝损坏内容，代次不匹配仍报错。编译后单独复现两个异常，再验证无效旧数组、摘录、文章和截断 JSON 均被拒绝，下一笔有效事务可以继续。

应用修复和实测脚本见 `c11ae840`。构建边界是 `8f0b3c54` 的应用、`90ab7622` 的发布工具以及本次收藏板修复。两次重建仅改变 staging-board 的发布 JS、调试 JS、调试源码映射和两个清单。补充测试返回类型后重跑 `npm run ci` 通过，制品摘要不变。应用与 JS 运行时的回归不代表其他平台已验证。

| 真实输入 | 动作 | 截图 | 复核结果 |
| --- | ---: | ---: | --- |
| Linux X11 XTEST，恢复旧收藏 | 18 | 4 | 并发恢复后拒绝过期操作，[保留第 2 条选择](linux-restored.png)，两个进程正常退出 |
| Linux X11 XTEST，断开与恢复连接 | 38 | 12 | 断开、恢复阅读、恢复保存、部分文章与原订阅源，三个进程正常退出 |
| Web Preview，OPFS | 77 | 26 | 三次启动，先[隔离损坏收藏](web-rejected.png)，修复原索引后回到[第 2 页与原书签](web-repaired.png) |
| Web Preview，IndexedDB | 80 | 27 | 三次启动，相同恢复流程，再拒绝过大的目录列表 |

两种存储都在启动满 31 秒后切布局。通过真实文件选择器导入同一份 RSS，重启前后核对第二篇的 ID 与页号，实际点击继续阅读。读取第 2 版收藏文档时核对完整唯一条目。书库提示可恢复副本时，先确认没有覆盖任一损坏索引。测试只放回同一临时目录中刚刚记录的有效索引，再点击重试。没有替用户接受回滚提示。

## 分开的对照

- 使用修复前的同套应用，`run-web-reader.py` 在两种存储各四次启动、22 个操作。临时源与持久源即使共享文章 ID 也不会借用对方的进度。
- `run-foundation-cli.py` 的基础、引用、排队和签名四种模式在此前发布包各跑一次。Linux 共 152 条动作、47 份截图，Web 共 132 条动作、42 份截图。包含被拒绝的点击。两端等待中的保存都能重新接入并取消，未发布字节，新任务写满 79 字节。签名试用故意失败，首帧确认版本依次为 1、1、2、1、2，恢复后更新授权代次。Web 拒绝未知清理范围。这组不代替修复后的点击流程。
- Chromium 和 Firefox 的 OPFS 与 IndexedDB 适配器测试通过。撤权夹具原本把隐藏目录误当成文件名，未命中暂存文件。修正后核对暂存关闭和回退写入各触发一次撤权，拒绝后无残留，原文件逐字节不变，同名重试成功。WebKit 当前没有 OPFS，保留正式失败记录。仅 IndexedDB 的补测不能覆盖完整门槛。[Worker 换代与写冲突](../worker/README.md)另列。
- 早期工作台脚本用临时源预期跨会话续读、按数组计算新版收藏数量、沿用旧书库提示，均已纠正。并发实测中出现过 Escape 与 Tab / Enter 超时。错峰复测在 320 × 568 下通过，没有调宽超时。高负载输入时序仍待验证。

## 复核方法

在本目录运行 `sha256sum -c SHA256SUMS` 和 `python3 -IBO verify.py`。核验[选取的结果](summary.json)、[浏览器适配器记录](adapter.json)与三份原始截图。其余截图在采集环境逐一核对摘要。摘要不能独立证明执行过程。复跑时从含匹配 dist、pkg 与平台文件的工作区开始，为每次运行分配空输出目录。

```sh
for script in run-linux-board-recovery run-linux-board-restore
do
  python3 -Bu "tools/e2e/$script.py" --profile release --host "$HOST" --cli "$CLI" --out "$OUT/$script"
done
for store in OPFS IndexedDB
do
  python3 -Bu tools/e2e/run-web-foundation.py --profile release --web-bridge "$BRIDGE" --cli "$CLI" --executable /usr/bin/chromium --storage "$store" --out "$OUT/$store"
done
```
