# 安装后的 Test SDK 在 Linux 上的验证

本组记录针对 M3-TOOLS 和 FTR-IFC-004，使用本地打包的私有包 `@cavetto/test-sdk@0.1.0`。源码基线为 `8f0b3c54`，SDK 和驱动使用同一份候选修改。原生发行宿主来自 `90ab7622`，其 Runtime、开发宿主和场景输入代码与基线一致。Settings 使用 Solid 调试构建，渲染器含 `804e7395` 的改动。运行前后核对了宿主、脚本、源码映射和清单。事后核对清单所列 31 个模块的摘要，均与本次源码及依赖一致。完整标识和样本见 [summary.json](summary.json)。

## 操作和结论

在各自的空目录离线安装旧包与新包，逐一比对 6 个文件。Node.js 24.22.3、npm 11.19.1，TypeScript 7.0.2 采用严格 NodeNext 模式。两包都有 2 个运行时导出和 72 个客户端方法。逐一核对源文件、公共类型及直接模块入口，在内存模拟传输中核对单请求参数和调试优先测试的步骤顺序。公开类型从 12 个增至 13 个。

- 将 [scenario.mts](../../../../tools/e2e/fixtures/installed-test-sdk/scenario.mts) 放在安装目录，用 `tsc --ignoreConfig --strict --noEmit --target ES2022 --module NodeNext --moduleResolution NodeNext scenario.mts` 检查。旧包拒绝导航和重启参数。双源请求测试还证实旧客户端没有传出 `restartFrom`。同一用例在新包通过。
- 用同一个 `run-sdk-and-replay.mjs`，只把 SDK 的相对导入换成包名。旧包首次执行即在第 0 轮重启导航断言失败。该次只保留了失败断言，未记录原始错误码。新包和仓内原导入各自用独立临时目录运行，均完成 20 次真实进程重启，涵盖切页、返回、保存和重试。每轮核对两条场景终结事件。驱动同时要求拒绝同进程重启和缺失路由。
- 另一次使用新安装包与独立宿主。能力清单含 16 项，初始场景有 175 个节点。SDK 向主题按钮派发一次点击，追踪记录的会话、代、目标和输入均匹配。按钮从 Light Mode 切到 Dark Mode，修订从 1 到 2，帧序从 2 到 5。布局和绘制回执均已完成。缺失根节点返回 `NODE_NOT_FOUND`。缺失路由和缺少重启证明均返回 `UNSUPPORTED_CAPABILITY`。
- `runDebugFirstTest` 在一次尝试内记录了三个成功步骤。独立反例中，调用方捕获了有意抛出的错误，首次尝试和唯一的步骤仍以失败结束。

[同会话对照](interfaces/README.md)覆盖 Linux 与 Web Preview 的 SDK、CLI 和 MCP 观察结果、截图来源及业务错误。[输出失败与重试](output/README.md)核对已存在的文件、无效尺寸和后续成功写入。每组可分别离线复核。

## 复核方法与局限

在本目录执行 `python3 -B verify.py` 检查摘要内部一致性和八个变异反例。可附加 `--previous 旧包.tgz --package 新包.tgz --repo 候选根目录 --host 宿主文件 --bundle settings-solid.debug.js`，逐一比对本地提供的文件、包内内容和驱动构造结果。裸摘要检查无法替代原始运行。

现场使用私有 Xvfb、独立临时用户目录、软件 Vulkan 和仅本机的测试通信。复验时用 `npm pack --offline` 和 `npm install --offline 本地包.tgz`，在独立安装目录运行上述包名导入版驱动，参数依次是宿主路径和 Settings 调试脚本路径。短测沿用该驱动在创建临时数据目录之前的代码，接上 [smoke-tail.mjs](../../../../tools/e2e/fixtures/installed-test-sdk/smoke-tail.mjs)。每轮测试都由驱动负责创建和回收自己的测试宿主。

这里的重启回放使用运行中的应用。能力报告只记录宿主声称的支持情况。独立 VM 离线回放、断点暂停、源码级调试、真实用户物理输入、硬件 GPU、其他平台和公共 npm 发布均未据此验证。
