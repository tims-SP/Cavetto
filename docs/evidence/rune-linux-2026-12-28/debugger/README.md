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

## M2-MAPS 工程源码定位与换代

2026-12-28 UTC，在同一台 Linux 机器上使用独立临时项目。双端驱动见 `cd5c85d4`，大小边界回归见 `25b8f2f3`。下面三组测试各自验证不同环节。

| 运行 | 操作与结果 |
| --- | --- |
| [Notes 双端](maps.json) | Linux X11 和 Chromium 156 Web Preview 分别从 A 启动。A 的保存按钮在第 33 行，B 改到第 66 行。两端逐版核对源码、配置、bundle、映射和修订。每端 7 次定位，含双向查询。 |
| [独立监听与 Linux 调试](maps-hosts.json) | 两个同名工程各一次构建失败，Alpha 另有一次重载失败，失败后保留原代次。两者分别修复进到第二代。跨项目游标返回 `WATCH_STALE_CURSOR`。Linux 再次在生成的 JS 断点暂停、单步、等待释放、重连、重载并关窗，5 项输入和两张截图与上文三轮相同。 |
| 共享 Runtime | 常规 138 项通过，其中包含 15 项与映射相关的测试。另在 Xvfb 下补跑剪贴板，单独运行存储进程夹具。有效 UTF-8 JSON 正好 16 MiB 可装载，多一个空格或解析失败均保留旧节点和源码归属。 |

控制方在 A、B 都通过 CLI 读取工程侧映射文本并加载。B 拒绝 A 的旧文本，返回 `STALE_SOURCE_MAP`。观察者提交 B 的正确文本也收到 `PERMISSION_DENIED`。每次拒绝后都复查原有节点和组件链，旧行无匹配，保存仍触发 B 的行为。两端保存画面见 [Linux](maps-native.png) 与 [Web Preview](maps-web.png)。RPC 路径、错误修订和错误摘要的拒绝由 [Runtime 测试](../../../../crates/cavetto-runtime/src/lib.rs)覆盖。

双端项目使用 `maps.json` 中摘要为 `48e3728d` 开头的 SDK，独立监听使用开发套件内 `c6c458da` 开头的 SDK。两组分别记录。使用已核过摘要的本地开发套件，未重制正式包。这里的真实断点位于 Linux 的 Settings 生成文件，未验证 TypeScript 行断点，也未把 Web Preview 声明为支持 VM 暂停。

在本目录运行 `python3 -IBO verify_maps.py` 复核摘要和顺序。监听记录只选取验证所需事件，省略临时地址。复测用各自匹配的 SDK 和空的新输出路径，在根目录执行以下命令。

```sh
RUNE_CPU_FIRST=only python3 -Bu tools/e2e/run-project-maps.py \
  --dev-home "$KIT" --sdk "$SDK" --executable /usr/bin/chromium --offline --out "$OUT/maps"
python3 -Bu tools/e2e/run-preview-watch-projects.py \
  --dev-home "$KIT" --sdk "$KIT/cavetto-sdk-0.1.0.tgz" --chromium /usr/bin/chromium --offline --out "$OUT/watch"
cargo test --locked -p cavetto-runtime --lib sourcemap
```
