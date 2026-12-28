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

## M5-SIGN 与 M5-DIST · Linux 回环分发、重装与写入中断

[脱敏回执](signed-installs.json)覆盖 Linux Xvfb 的受控测试。三组窗口演练的桌面程序、CLI 与 SDK 输入摘要相同。主链的管理窗口辅助脚本对应 `303613cc`，提前关窗与修复两组对应 `24d88960`。组内按报告核对签名包和发布者的一致性。没有据此认证外部发布者。

| 操作 | 复核结果 |
|---|---|
| 发布与试用 | 主链 264 个事件、96 张 PNG。三个版本的签名包摘要互异，与原两次安装恢复报告一致。第 2 版试用失败回到第 1 版，最高版本仍为 2。第 3 版更新成功，显式回退到第 1 版后，保留数据卸载再安装第 1 版被拒，最高版本仍为 3。 |
| 图形入口 | 管理窗口独立核对第 1、3 版，五次进程退出码均为 0。两次用同一第 3 版重装。保留数据后恢复旧内容，删除后显示初始状态。两张验收帧摘要不同，最终回执确认移除应用及私有数据。 |
| 空白试用与修复 | 另一应用第 5 版空白试用在 30.118 秒超时。单独一轮提前关窗在 0.316 秒时以 1 退出，两轮都恢复第 4 版。安装文件位翻转后，只接受原版修复，拒绝不同版本、同版不同内容及过期审批。禁用状态保留，两个应用的内容均可恢复。 |
| 安装中断 | 首装第 1 版和更新到第 3 版均在写入一半时由 `SIGXFSZ` 结束安装进程。首装重开时没有选中版本，半包留到重试。更新重开时保留第 1 版并清理半包。两次重试均待试用确认。随后拒绝第 2 版并保持第 3 版。原驱动 `845a67fa` 的普通与 Python 优化模式各有 9 个事件，两份报告逐字节一致。 |

主链还记录 7 条浏览器控制台错误和一次启动重试回执，涉及开发预览的缺模块、断开连接和 WebAssembly 重试演练。未逐条归因。主链、提前关闭、修复三组分别有 96、14、27 张 PNG，按内容去重后为 53、12、24 种。所有图与原回执中的摘要一致。内容判断沿用原驱动的界面检查，未再次做文字识别。`png_digest_multiset_sha256` 是各图 SHA-256 按十六进制排序后，将含重复项的原始 32 字节摘要依次拼接再取 SHA-256。

### 完整更新包写入后中断选择记录

`a53003f3` 的[恢复驱动](../../../../tools/e2e/run-install-recovery.py)在原有 8 个步骤和结束事件之间增加 3 个事件。两组普通与 `-O` 运行共 [4 份记录](record-recovery.json)，每份 12 个事件。CLI、分发主链及其三个包的摘要与原 9 事件记录一致，恢复驱动均未启用历史诊断兼容选项。移除新增的三个事件后，按原格式写回内存，四次均与原 9 事件报告的 SHA-256 相符。

新增步骤使用独立测试目录和一次性签名的小包。这里的第 2 版是从第 1 版更新的候选，和分发主链里被拒绝的降级包分开。驱动把安装子进程的文件大小上限设为旧记录长度减一。678 字节的更新包能完整写入，随后写选择记录时进程收到 `SIGXFSZ`，退出码 −25。

| 组别 | Python | 旧记录字节 | 中断前缀字节 | 重试记录字节 |
| --- | --- | ---: | ---: | ---: |
| 1 | 普通 | 1273 | 1272 | 1273 |
| 1 | `-O` | 1253 | 1252 | 1253 |
| 2 | 普通 | 1257 | 1256 | 1257 |
| 2 | `-O` | 1263 | 1262 | 1263 |

重开前驱动检查两份完整包仍在，旧记录逐字节未变，唯一暂存前缀与旧记录相同长度的部分不同。重开后状态仍等于第 1 版，未提交的新包和暂存文件都已清理。重试后选中第 2 版，最高版本为 2，仍需试用确认。中断片段逐字节匹配新记录的严格前缀，旧包与暂存均已清理。四份完整报告摘要各不相同。另有 5 次独立尺寸探测，未并入四次演练。

两次安装恢复命令使用更新后的驱动时各产生 12 个事件。复跑应检查每次真实长度及前缀关系。可运行 `python3 -IB tools/tests/test_install_recovery.py` 和对应的 `-IBO` 模式检查[拒绝用例](../../../../tools/tests/test_install_recovery.py)。摘要保留驱动的检查结果，没有原始记录内容。26 个离线变异仅检查证据一致性。未在这里运行应用、确认画面或模拟设备掉电。

### 复跑

在本目录核对公开摘要。摘要仅供比对，不能单独复原原始画面或签名包。

```sh
sha256sum -c <<'EOF'
e7a0722418b76c5aee7f8b52798d168535b85eb13594d787424107cfb91a7a3f  signed-installs.json
eecaf5c232b1ca587be42b039fe695e6785df8e08ec92f7866be1d7d07209a4c  record-recovery.json
EOF
```

按 [FTR-ECO-005](../../../product/features/FTR-ECO-005-independent-apps.md) 准备已安装的桌面程序、开发套件、SDK 包、Chromium、桌面门户和离线缓存。下列变量指向本机测试制品及全新输出目录。首条命令保留下载产物。最后两条分别使用全新输出目录，运行上面的 12 事件驱动。仅使用合成样例和本机回环。

```sh
python3 tools/e2e/run-ecosystem.py --dev-home "$DEV" --sdk "$SDK" --desktop "$DESKTOP" --executable "$CHROMIUM" --offline --out "$CHAIN"
python3 tools/e2e/run-ecosystem.py --dev-home "$DEV" --verify-only --out "$CHAIN"
python3 tools/e2e/run-registry-trial.py --dev-home "$DEV" --sdk "$SDK" --desktop "$DESKTOP" --offline --out "$EARLY"
python3 tools/e2e/run-linux-manager.py --dev-home "$DEV" --sdk "$SDK" --desktop "$DESKTOP" --offline --repair --out "$REPAIR"
python3 tools/e2e/run-install-recovery.py --dev-home "$DEV" --ecosystem "$CHAIN" --out "$CUT"
python3 -O tools/e2e/run-install-recovery.py --dev-home "$DEV" --ecosystem "$CHAIN" --out "$CUT_OPT"
```

[安装存储](../../../../crates/cavetto-core/src/install.rs)先同步暂存内容，再重命名并同步目录。安装记录的重命名是选择提交点。进程中断覆盖部分写入后的恢复，硬件掉电与缓存持久性仍待验证。错误公钥、同址重启后旧访问返回 401 和中断下载重试见独立的[管理窗口记录](window-b.json)。这些步骤未计入本次三版本链。线上分发和其他系统另验。18 个离线反例只验证记录核查能拒绝不一致，不能替代产品拒绝测试。
