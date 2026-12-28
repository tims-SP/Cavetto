# Linux 本机目录服务回归

`60b25980` 的 [registry 集成测试](../../../../crates/cavetto-dev-cli/tests/registry.rs) 在普通用户下串行运行 **16 项，全部通过**。这次显式启用 Linux 通知，并在一次性 X11、D-Bus 会话及 dunst 服务下执行。第一次单独运行了通常忽略的 `signed_update_consent`，随后整组再次覆盖它，合计仍是 16 个不同用例。

| 关注点 | 本次能核实的行为 | 尚缺的验收 |
| --- | --- | --- |
| M5-OWNERSHIP | 服务退出时，分别保留内容相同的替换件、重建的发布文件，并回收仍归本进程的那一件 | Windows 句柄、macOS 文件身份及跨平台复核 |
| M5-DISCOVER | 受控发布与中断恢复。两轮 Linux 窗口另测分页、取消重试、旧凭据失效、更新和回退，见[第二轮记录](window-b.json) | 本机回环以外的远程分发单独跟踪 |
| M5-SERVER | 目录同步出错可重试，版本冲突后旧版本仍可用，重启不产生第二份发布对象 | 统一服务提案的差异评估与迁移决策 |
| 签名更新 | 文件和本机目录两种来源的权限确认，真实通知服务路径与合成支持路径分别运行 | 其他系统的通知与授权交互 |

## 复验

在已备好依赖的 Linux 检出中编译，使用原提交、锁文件和独立构建目录。本次禁用增量编译和测试调试符号。下面命令的输出中选取目标名为 `registry`、带 `executable` 的测试产物。

```sh
CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 \
  cargo test --locked --offline -p cavetto-dev-cli -p cavetto-capability-gateway \
  --features cavetto-capability-gateway/linux-notifications \
  --test registry --no-run --message-format json-render-diagnostics
```

复用 [project_x11.desktop](../../../../tools/e2e/project_x11.py) 的临时主目录、Xvfb 和会话总线。用相同环境启动 dunst，运行 `gdbus wait --session --timeout 15 org.freedesktop.Notifications` 确认服务就绪。将上一步的可执行文件路径设为 `REGISTRY`，分别在两个干净会话内执行下列两行，退出前核实通知服务仍在运行。

```sh
"$REGISTRY" --ignored --test-threads=1 --exact signed_update_consent
"$REGISTRY" --include-ignored --test-threads=1 --nocapture
```

核对两次进程退出码为 0，完整运行的测试名单须与[实测记录](results.json)一致，失败、忽略及过滤数均为 0。保留标准错误，若出现 `directory permissions bypassed` 则未覆盖同步失败分支，不能记为通过。本机未出现该提示。记录中的 `outcome` 是当次终行，`sha256` 对应合并输出原字节，包含耗时。复跑时耗时和构建路径可能不同。

目录服务使用临时数据和本机回环。这里不涉及线上发布、产品签署或迁移决定。管理窗口的其他操作见[安装版实测](../manager/README.md)。

## M5-DISCOVER · Linux 管理窗口

2026-12-28 UTC 的[第二轮](window-b.json)使用 `3c2d0ee3` 的[窗口测试](../../../../tools/e2e/run-linux-registry.py)，[第一轮](window.json)使用 `845a67fa`。五个有输入摘要的脚本中只有 [manager_x11.py](../../../../tools/e2e/manager_x11.py) 改变。桌面程序、CLI 和 SDK 的 SHA-256 两轮一致。桌面程序与[便携版记录](../manager/cjk/summary.json)的 `builds.after.elf` 相同，来自 `47e03aa8`。两轮分别创建临时发布者和四个签名版本。CLI 发布并核对安装状态，用户操作由 XTEST 在 Xvfb 中驱动真实管理窗口和 GTK 文件选择器。

每轮有 237 个事件。89 帧逐一复算摘要，79 次按钮点击逐一核对坐标。另有 15 次文件选择器操作。用两版读数逻辑复查三张确认页，完整指纹均与当轮观察者记录的独立公钥摘要相符。

- 关闭或取消选择后不能连接。手动选配置、确认地址、选版本、选公钥。错误公钥遭拒，换正确公钥后取消审阅仍无安装。重新选择并确认安装 1，启动并保存。
- 选好 2 和公钥后停止服务。下载失败，离线重开 1 仍读到原记录。同址重启后旧访问返回 HTTP 401。重新选择配置，取消进行中的下载，重试并确认更新。2 读回原记录并保存新内容。
- 14 次可见顺序见 `pages`。首页为 10、9、2，次页为 1。刷新中无旧选项，取消后仍在次页，重试回到首页。只看更新显示 10、9。从 9 返回保留筛选。直接安装旧版 1 遭拒。再次同址重启后，刷新返回 401 并清除旧选项，重新连接可见首页。
- 离线确认回退后 1 读到 2 的新内容。卸载并删除数据后无已装版本或保留的沙箱。两次桌面进程均正常退出。

窗口验证了普通降级拒绝。请求 2 却收到 1 的情形另见[历史 CLI 回归](results.json)的 `failed_redirected_or_substituted_downloads_do_not_touch_user_state`，该次使用不同的 CLI。两种情况分别取证。本次仅覆盖 Linux 虚拟桌面与本机回环，不涉及远程分发。

### 复查与重跑

在本目录核对两份投影。事件号从 1 开始。`checkpoints` 给出关键帧摘要。原始报告与完整帧留在本机，`frame_manifest_sha256` 按事件顺序对每帧摘要、两个空格、图片名和换行的 UTF-8 字节串计算。公开投影只能核对本次记录，不能单独复现屏幕。

```sh
sha256sum -c <<'EOF'
0778bcada21bf5b79c330096e42073f00b72d74ab9917c281826d5cceb491d8f  window-b.json
c466cc4cfe5d636c3083975c6d18bc88e18e12677b82d36292003b93a2262520  window.json
EOF
```

重跑需准备[窗口测试依赖](../../../../tools/e2e/run-linux-manager.py)、已解包的开发套件、桌面可执行文件、SDK 包和预热的 npm 缓存。在仓库根目录运行，指定全新的输出目录。系统 portal 通常使用 `/usr`。离线选项针对 npm，目录服务仍使用本机 TCP。重新签名后，包与画面摘要会变化。

```sh
python3 tools/e2e/run-linux-registry.py --offline \
  --desktop "$CAVETTO_DESKTOP" --dev-home "$CAVETTO_DEV_HOME" \
  --sdk "$SDK_TARBALL" --portal-prefix "$PORTAL_PREFIX" --out "$OUT"
```
