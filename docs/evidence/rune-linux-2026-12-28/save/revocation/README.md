# 保存排队时撤销 Board 到 Files 的授权

**两次 Linux 原生开发窗口实测均在释放写锁前看到第二笔保存自动取消。** 重启后仍禁止保存，Files 显示第一篇文章的成功回执。重新授权后，只有再次选择目的地才写入第二篇文章。

使用 `6530d4f0` 的 Linux x86_64 DevKit、SpiderMonkey 和九份 Foundation release 脚本。每轮在独立 Xvfb 桌面用 XTEST 操作同一临时资料，三个窗口依次打开，每次正常退出。每轮 28 次点击观察到 Scene 修订推进，另有两次点击禁用的 Save as，未要求禁用点击推进修订。

| 窗口 | 实际操作与结果 |
| --- | --- |
| 首次打开 | 保存欢迎源第一篇至 Documents，核验 193 字节。第二篇选择 Archive 后受竞争写锁阻塞。经 Apps 撤销 Save，未点击 Cancel save。同一任务的修订从 2 进至 132，进度保持 0 / 206，Files 显示 Save cancelled。 |
| 第一次重开 | Reader 到 Board 仍允许，Save 仍禁用。两次禁用点击分别发生在重启前后，均未新增任务。第一份文件和发布记录未替换。重新确认授权并选择 Archive 后，独立的新任务写入 206 字节。 |
| 第二次重开 | Files 显示第二篇的成功回执。再次核对两份导出、三笔任务和最近一次发布记录。 |

[窗口驱动](../../../../../tools/e2e/run-linux-save-revocation.py)从内置 RSS 独立构造预期字节，核对磁盘文件、任务归属、发布记录绑定和 Files 回执。任务身份只在测试过程中比对。范围限于[应用间的保存授权](../../../../product/features/FTR-ECO-003-article-save.md#confirmed-local-saves)，未测试系统权限、崩溃、其他平台或正式安装包。[便携版安装实测](../README.md)另有记录。

## 版本和离线核验

第一轮在 `60b25980` 应用与 `85106fcb` 一致的测试补丁，第二轮使用组装提交 `d62cb2e7`。两轮驱动主体和应用输入摘要一致。源码清单中只有 `project_sdk.py` 的摘要变化，变更涉及示例项目的源码反查，本场景调用的等待、断言和散列函数未变。

在此目录用 Python 3.11 或更高版本运行 `python3 -IB verify.py`。[摘要](summary.json)合并共同观测，单列两份原报告、源码清单和各自 `blocked` 截图的 SHA-256。`clicks` 按窗口分组，各行依次为控件、横纵坐标、点击前和确认后的 Scene 修订、观察目标。脚本复原两份报告和源码清单的字节顺序并核对摘要，同时检查点击、权限、进度和回执。未附原图或临时资料，无法据此重验像素或直接重读当时的文件。

可追加 `--source` 指向组装版源码根，核验驱动、欢迎源及两篇导出的预期内容。`--kit` 接受原开发套件 tar.gz 并检查内部两件工具，`--dist` 接受实测的 release 脚本目录，均只读。

## 重新实测

按[Linux 开发套件说明](../../../../specs/devtools-and-ci-runbook.md#linux-开发套件和-web-preview)准备工具及依赖。在含上述应用脚本和清单的仓库根目录执行，每轮给 `OUT` 指定新的输出目录，失败时保留现场。

```sh
python3 tools/e2e/run-linux-save-revocation.py --profile release \
  --host "$CAVETTO_DEV_HOME/bin/cavetto-dev-host" --cli "$CAVETTO_DEV_HOME/bin/cavetto-dev" \
  --feed apps/foundation/welcome.xml --out "$OUT"
```
