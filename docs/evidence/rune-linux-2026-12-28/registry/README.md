# Linux 本机目录服务回归

`60b25980` 的 [registry 集成测试](../../../../crates/cavetto-dev-cli/tests/registry.rs) 在普通用户下串行运行 **16 项，全部通过**。这次显式启用 Linux 通知，并在一次性 X11、D-Bus 会话及 dunst 服务下执行。第一次单独运行了通常忽略的 `signed_update_consent`，随后整组再次覆盖它，合计仍是 16 个不同用例。

| 关注点 | 本次能核实的行为 | 尚缺的验收 |
| --- | --- | --- |
| M5-OWNERSHIP | 服务退出时，分别保留内容相同的替换件、重建的发布文件，并回收仍归本进程的那一件 | Windows 句柄、macOS 文件身份及跨平台复核 |
| M5-DISCOVER | 受控发布、展示名称、下载、安装、重启和更新中断恢复 | 真实管理窗口中的分页、取消重试和旧凭据失效 |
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
