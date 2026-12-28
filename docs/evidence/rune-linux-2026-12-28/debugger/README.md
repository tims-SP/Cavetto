# Linux 暂停后释放控制权、重连与关窗

2026-12-28 UTC · M1-DEBUG · 真实 SpiderMonkey、Rune CPU、Xvfb、xfwm4 和 XTEST

[Linux 驱动](../../../../tools/e2e/run-linux-debugger.py)在 Xvfb 中用 XTEST 点击 X11 窗口的主题按钮，确认命中断点、检查当前作用域、执行单步并恢复。控制租约到期后，窗口从[原画面](before.png)切换到[新主题](after.png)，场景修订从 3 变为 4。重新接入后可继续点击和重载。重载后原暂停标识失效，在新代次暂停时关窗，三个进程都以 0 退出。

| 运行 | 从申请 5 秒租约到观察到恢复 | 暂停时发起关窗到退出 |
| --- | ---: | ---: |
| 初次 | 5.498 秒 | 45.8 毫秒 |
| 复跑一 | 5.507 秒 | 44.3 毫秒 |
| 复跑二 | 5.333 秒 | 73.4 毫秒 |

[三次原始摘要](summary.json)中，五项输入和两张截图的 SHA-256 各自相同。每次都有 647,552 个像素改变。每次单独启动应用。表中观察耗时包含窗口重绘和轮询，不能据此测算定时器误差。

## 单独检查调试器的时间预算

- [运行时测试](../../../../crates/cavetto-runtime/src/lib.rs)用模拟宿主验证同一暂停重复查询返回相同标识，单步完成后旧标识失效。
- [真实 VM](../../../../crates/cavetto-spidermonkey/tests/paused_turns.rs)用 500 毫秒执行预算停在断点处。等待 575 毫秒仍保持暂停，对当前帧执行无限循环后，求值在 5 秒测试期限内终止，执行结果明确为超出预算。另测直接断开解除暂停与断点、再次接入、租约到期后无需继续请求即可释放。
- [批次](../../../../crates/cavetto-spidermonkey/tests/paused_batch.rs)与[同级实例](../../../../crates/cavetto-spidermonkey/tests/paused_sibling.rs)验证其他实例可回复和重载。SpiderMonkey 库 12 项、三个集成测试文件 6 项均通过。仅在本地 Linux 运行，未覆盖移动宿主。

## 复测

工具和设置应用来自 `90ab7622`。后两轮于 `c0e635e1` 复跑，窗口驱动与初次相同。首次把 VM 作为根工作区成员执行时，Cargo 因其是独立包而在测试前退出。以下命令分别使用两个锁文件。在仓库根目录设置套件路径、调试包路径和新输出目录。

```sh
RUNE_CPU_FIRST=only python3 -B tools/e2e/run-linux-debugger.py \
  --dev-home "$KIT" --bundle "$SETTINGS" --out "$OUT"
cargo test --locked -p cavetto-runtime --lib a_debugger_stop_has_one_id_and_a_finished_step_retires_it
cargo test --locked --manifest-path crates/cavetto-spidermonkey/Cargo.toml \
  --features devtools --lib --test paused_turns --test paused_batch --test paused_sibling -- --test-threads=1
```
