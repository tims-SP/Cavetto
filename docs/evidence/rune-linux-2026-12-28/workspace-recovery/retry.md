# 搜索、保存中断与过期点击

2026-12-28 UTC · [本轮摘要](retry.json) · [Linux 定位结果](located.png) · [Web 导出的摘录](saved.png)

- **搜索**。[上一轮](README.md)记录了初次并发失败和错峰复测。重新用两个 OPFS 与两个 IndexedDB 的独立浏览器目录同时运行。旧驱动两次 OPFS 失败，一次没等到设置入口，另一次没等到 Escape 关闭。驱动 `d214cb14` 改为核对搜索词和焦点所在的场景再发键，两轮四实例全部通过。合计 24 次启动、628 次点击和 212 次截图。每轮各实例的运行区间重叠。这里测的是等待条件与导航结果，未测每帧延迟。
- **静态 Web**。原先摘录写入后中断，重启时即使内容相同也无法找回目标。旧版缺少类型字段，按旧结构重放时两种存储都返回未知。`87eaa234` 保存目标类型并验证实际路径。两种存储共 98 次点击、48 个检查点，覆盖旧回执、同内容不同文件、错误类型、内容修改和删除。对照使用 `99cf411d` 的静态 Wasm 产物，锁定九个应用输入，只更换宿主脚本和自动生成的离线清单。
- **Files**。`2b82b012` 在定位前刷新状态，并重新核对用户展开的回执。过期点击先有 5 项失败，修复后 12 项 Node 回归全部通过。正常定位在 Linux 窗口与两种 Web 存储上实测。Linux 30 次点击，目的地及写入失败、取消、重试和重启后均符合预期。浏览器分别 34 和 41 次交互，回执和定位结果为同一路径。宿主实测未注入过期点击。

Files 初次打包复用软链接导致其他应用模块路径发生变化。改用独立依赖副本重建。最初的比对漏算两份随 Files 更新的完整性摘要，另一次把序列化清单当作对象。复核最终 18 个构建输入，只有 Files 源码和清单变化。63 个站点文件仅 Files 包、两份引用摘要和离线清单发生变化，两代离线清单均按全量输入重新核算。

在本目录运行 `python3 -IBO verify_retry.py`。摘要保留两轮结果、首败、每次原始报告的 SHA-256 和两张截图。复测搜索时并行启动[上一轮](README.md)中的 Web Preview 命令的四个独立副本，每个副本指定不同输出目录。复测保存和定位需使用匹配的静态站点和发行应用。

```sh
python3 -Bu tools/e2e/run-web-save-recovery.py --site "$SITE" --excerpt --out "$OUT/recovery"
python3 -Bu tools/e2e/run-linux-files-retry.py --profile release --host "$HOST" --cli "$CLI" --out "$OUT/files"
python3 -Bu tools/e2e/run-web-books.py --site "$SITE" --sharing --storage OPFS --out "$OUT/books-opfs"
python3 -Bu tools/e2e/run-web-books.py --site "$SITE" --sharing --storage IndexedDB --review-save --out "$OUT/books-idb"
```
