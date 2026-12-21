# 已签名 Linux 应用的一次性文件授权

2026-12-20 02:54–03:02 UTC。[验收驱动](../../../../tools/e2e/run-linux-picker.py) 以独立 SDK 工程构建并签署三个版本的 Feed Inspector。发行者和接收者分别使用临时目录。通过 Apps 的应用管理器选取签名包与独立公钥，核对完整 SHA-256 指纹后安装、启动、更新和卸载。Linux Xvfb、XTEST 和 GTK 桌面门户执行真实窗口操作。该轮运行使用调试版桌面、本地构建的 CLI 与 SDK 包，不覆盖发行包、实体桌面或其他平台。

[完整记录](summary.json) 的 SHA-256 为 `54546730165befc2c6bdff8d7c932f9e1cbd17ab96e2669a61368c587d95b7e8`。桌面 `de09da99`、CLI `1db48de6`、SDK `756c668d` 的完整摘要以及应用源文件和签名包摘要均可在记录中核验。两次桌面进程均以 0 退出。共记录 47 次点击、15 项请求结果，核对全部 70 帧原图 SHA-256，随附 17 幅关键原图。报告中的重复帧按摘要可再匹配。未保存私钥、订阅内容、系统选择器画面或用户路径。

| 步骤 | 实测结果 |
| --- | --- |
| [安装版本 1](first-denied-review.png) | 未声明权限，点击后[拒绝读取](first-not-declared-result.png)。 |
| [取消更新](first-candidate-cancelled.png) | 仍打开版本 1，点击后仍拒绝读取。 |
| [安装版本 2](first-declared-review.png) | 显示 `file.picker`、2 MiB 上限和逐次选择说明。[延迟请求](first-selected-deferred-result.png) 被拒绝。 |
| [取消](first-selected-cancel-result.png)或[关闭](first-selected-closed-result.png)选择器 | 显式取消返回取消状态。GTK 未完成的关闭返回读取失败。两种情况均无内容。 |
| 错误输入 | 分别拒绝[错误扩展名](first-selected-wrong-result.png)、[错误编码](first-selected-encoding-result.png)、[无效订阅](first-selected-content-result.png)和[超过上限一个字节](first-selected-large-result.png)的文件。 |
| 同一文件修改后重选 | 首次 [2 篇、375 字符](first-selected-read-2-result.png)，重新选择后 [3 篇、479 字符](first-selected-read-3-result.png)。 |
| 重启桌面与应用 | 延迟请求仍被拒绝，并可再次取消。手动选择含 BOM、CRLF、中文和表情的 Atom 文件，得到 [5 篇、508 字符](restart-again-read-5-result.png)。 |
| [更新至版本 3](restart-removed-review.png) | 移除了文件权限，点击后[拒绝读取](restart-no-longer-declared-result.png)。[卸载并清除数据](restart-delete-result.png)后，状态查询确认无已安装版本和保留沙盒。 |

复验使用[应用验收指南](../../../product/features/FTR-ECO-005-independent-apps.md#check-one-file-consent-in-a-signed-linux-application)。示例应用核对返回对象的全部自有字段。成功时只接收正文，失败时只接收错误码，界面仅显示统计值和状态。早期测试把订阅文件放到 `/dev/shm`，命中了 Core 对设备目录的拒绝规则。本轮仅将测试订阅文件放到普通的私有临时目录，以便独立验证格式和编码检查。
