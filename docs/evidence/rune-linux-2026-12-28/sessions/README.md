# 两个窗口轮流重开时，保留端仍可编辑

2026-12-28 UTC · M2-SESSIONS · Linux X11（Xvfb、XTEST）与 Chromium 156 Web Preview（CPU）

同一份 SDK 笔记项目先保持浏览器窗口，三次打开和关闭原生窗口。再交换两端，保持原生窗口，三次打开和关闭浏览器窗口。每轮都在两个窗口同时打开时编辑，再关闭其中一个，检查保留端的旧文字并继续编辑。全程不保存到存储。

| 保留端 | 另一端启动次数 | 两端同时打开时的检查 | 最后一次关闭另一端后 |
| --- | ---: | --- | --- |
| Web Preview | 3 | 控制页面和 Worker 未换，未保存文字仍在 | [web 2 alone](web-2-alone.png) |
| Linux | 3 | 原生窗口、所属进程和代次未换，未保存文字仍在 | [native 2 alone](native-2-alone.png) |

[驱动](../../../../tools/e2e/run-project-sessions.py)检查存活端就绪文件的设备号、索引节点和修改时间均未变。退出端只清除自己的文件。四次重开都核对了新页面或新进程。每次重叠时通过两端反查同一保存按钮，再在同一台机器上复用 [Web 权限检查](../../../../tools/e2e/run-web-project.py)。每轮 9 个未获授权的桥请求得到 403，2 个项目文件请求得到 404。没有把窗口、页面、进程标识或临时授权值写入回执。

## 复核

- [实测回执](summary.json)共 82 条，包含 8 次启动与清理、6 次重叠、20 次源码查询、18 次输入及 6 组权限检查。只附最后两张输入原图。离线复算可检查回执顺序和内容，窗口连续性须在运行时检查。
- 使用 `90ab7622` 的开发套件和另行打包的 SDK，后者包含 `804e7395` 的 Solid 归属改动。驱动与 `e5a1dfb3` 一致。40 个输入摘要见回执的 `versions`，其中 SDK 为 `48e3728d…`，调试程序为 `rev-5331ce8c1d6d`。较早的对照组少 6 组权限检查，其余 76 条除启动耗时和首次观测帧号外逐项一致。
- 另一个相同 SDK 的示例在两个宿主上各确认只读观察者不能执行输入。本例覆盖开发套件的本地回环场景。未测试远程连接、正式 Web 或产品分发。

在本目录核对清单及[事件顺序](verify.py)。

```sh
sha256sum --check SHA256SUMS
python3 -IBO verify.py
```

在仓库根目录复跑。指定新的输出目录，离线模式需要已缓存的 npm 依赖。

```sh
RUNE_CPU_FIRST=only python3 -B tools/e2e/run-project-sessions.py \
  --sdk "$SDK" --dev-home "$KIT" --executable "$CHROMIUM" --out "$OUT" --offline
```
