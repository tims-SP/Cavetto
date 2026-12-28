# Linux 安装版的显示恢复和文件选择

[M1-DISPLAY](../../../product/catalog.json) · [平台集成](../../../specs/capability-and-platform.md) · 2026-12-28 UTC

在 Debian 13 x86_64 上验证了提交 `1061e7741a29b5ea150b2e8e7a45453fdd63843b` 的便携包和 Debian 包。[结果清单](summary.json)记录两个包的 SHA-256、相同的 ELF 摘要、各次退出码和文件选择结果。验证使用独立用户目录、Xvfb、xfwm4 和嵌套 Sway 1.10.1，覆盖软件渲染。没有接入物理显示器或硬件 GPU。

## 显示与重开

从便携包安装后的实际路径，使用同一份配置重复下表五轮。45 次结果均符合预期。15 次进入 Home 时各有一个可见窗口，未发现 panic、退出后的遗留子进程或遗留窗口。

| 环境或操作 | 每轮次数 | 退出码 |
| --- | --- | --- |
| 无显示，运行 `--check` | 1 | 0 |
| 不传显示变量、变量为空、X11 地址失效、Wayland 地址失效、两者都失效 | 5 | 各 1，有诊断 |
| 正常打开 X11 窗口后关闭 | 1 | 0 |
| 打开后中断 X11 服务 | 1 | 1，Xlib 报告连接中断 |
| 复用配置，以失效的 Wayland 名称和有效的 X11 重开，禁用 Vulkan | 1 | 0 |

X11 断线时记录的是 Xlib 的退出诊断。这组结果无法证明进程退出前完成了每项析构。

[桌面安装套件](../../../../tools/e2e/run-linux-desktop.py)核对 11 张 X11 截图和 13 张 Wayland 截图。用桌面项启动，按 Reader → Add to board → Save as → Documents 保存文章。重开、移除便携安装和私有根内的 Debian 安装后，193 字节文件的内容摘要保持一致。

[Wayland 套件](../../../../tools/e2e/run-linux-wayland.py)在禁用 XWayland 的合成器上检查真实 `xdg_shell` 客户端。保存、合成器中断、重开、失效 X11 搭配有效 Wayland、仅预连接五次退出码依次为 0、1、0、0、0。启动时给出失效的另一个显示地址，两个方向均能正常打开窗口。

## 预连接下的 Files

相同设备分别运行旧安装包 `a6000003` 和新安装包。两次都让客户端只继承预连接的 Wayland 套接字，移除两个显示名称。文件门户与客户端使用同一私有会话总线，GTK 系统选择器显示在独立 Xvfb 上。

| [旧版](before.png) | [新版](files.png) |
| --- | --- |
| ![旧版空列表，无操作按钮](before.png) | ![新版提供导入单个文件的按钮](files.png) |

旧版仅在命名的 Wayland 会话显示导入和打开目录。新版本在只有继承连接时提供单文件导入。进程外的目录工具无法复用窗口的连接，因此这里继续隐藏打开目录。

1. 从 Files 点击 **Import a file…**。核对单文件门户调用由实际窗口进程发起，检查请求路径、应答来源和接收者。在 GTK 窗口点 Cancel 后，收到响应 1、零个 URI。[回到空列表](cancelled.png)，没有写入文件。
2. 再次打开选择器，选取自建的 33 字节文本样本。收到响应 0、一个 URI。[导入结果](imported.png)只含一个副本，内容与原件逐字节一致，两者存储独立。原件仍在，关闭后窗口消失，私有服务、临时安装和测试目录均已回收。

以上文件操作使用内置 Files 应用。第三方应用的声明、授权、代次和激活条件需另行验收。

## 复验

在具备 [Linux 发行环境](../../../../tools/e2e/run-linux-desktop.py)依赖和嵌套 Sway 的主机上执行以下命令，使用新的输出路径。额外的五轮矩阵和门户对照按本页所列条件单独执行。

```sh
python3 tools/package_core.py linux --release --deb --out linux-packages
python3 tools/e2e/run-linux-desktop.py --packages linux-packages --out desktop-results --wayland
```

首次运行的临时目录过长，Sway 在第二次启动时无法绑定 Unix 套接字。保留同一发行包，将临时目录缩短后完成复验。改由套件创建短的私有目录后，再用更长的外部输出路径重跑也通过。
