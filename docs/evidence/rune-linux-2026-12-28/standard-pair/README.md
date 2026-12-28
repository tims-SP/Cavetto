# Linux 与 Web Preview 的安装包实测

本组复核 M1-CI、M2-SM 和 M3-TOOLS 在本地可运行的入口，覆盖 FTR-IFC-004。以 `8f0b3c54` 的应用和浏览器文件为基线。Release 工具来自 `90ab7622`，两个修订的 Rust 源和 Cargo 清单一致。Web 驱动采用 `dda6c9c9` 的检查，测试 SDK 与驱动取自 `786a52ad`。收藏板的后续修复另见[工作台恢复](../workspace-recovery/README.md)。

## 复现与结果

在本机独立目录用同一套依赖生成 debug 和 release 包，核对 WebAssembly 接口，运行 TypeScript 契约对照。复制运行输入到没有 SDK 源树的目录，用 npm 离线安装[实测的测试 SDK](../test-sdk/README.md)。包 SHA256 为 `ce0a149fef553822143efd1cd091a96563b142bc2b4175a17a094ef9e7ee07a1`。仅将 `tests/ts/run-runtime-suite.ts` 和 `tests/ts/run-live-intervention-and-replay-e2e.ts` 的源码相对导入换为 `@cavetto/test-sdk`。核对解析到安装目录与包内文件摘要，使用独立数据目录、Xvfb 与软件 Vulkan。执行时指定同一套发布工具的路径。

```sh
python3 -Bu tools/e2e/run-xvfb-e2e.py --all --tls --profile release --app-bin "$HOST" --cli-bin "$CLI" --out-dir "$LINUX"
python3 -Bu tools/e2e/run-web-chrome-e2e.py --all --tls --bridge-bin "$BRIDGE" --cli-bin "$CLI" --suite-dir "$WEB"
```

| 环境 | 测项及动作数 | Solid 完整场景回放 | 丢弃或覆盖 |
| --- | --- | --- | --- |
| Linux X11 | Solid 基准 30，Solid 完整 20，UIKit 20 | 20 次，100 个事件 | 0 |
| Chromium 预览 | Redux 10，Solid 10，UIKit 10 | 5 次，100 个事件 | 0 |

共 100 个动作，TS 对照记录 81 个组件。三组 Web 测项均有 WebAssembly、隔离页面与 SpiderMonkey Worker 的证据。存储结论读浏览器侧的 `os_smoke.browser_db5_backend`，顶层记录的是桥接程序的后端。Solid 覆盖 fetch 网关和重载后状态保持。三个浏览器内存请求都得到 `pending_timeout`，物理显示延迟未采集。基准测项与完整窗口场景分列。

## 复核边界

在本目录运行 `python3 -IBO verify.py`。脚本核对[七份原始结果](measurements/)与[文件摘要](SHA256SUMS)，调用仓库正式收集器，逐项验证缺行、虚假 Worker 标记、存储字段错误等 37 个反例被拒绝。缺少正式提交和运行编号时 CI 模式必须拒绝。本地收集结果保持 `unverified` 和 `source_matched=false`。未建立新性能基线，M1-CI 仍需正式同提交 CI。

首次在隔离环境跑 npm 全套检查时，空缓存缺少 Babel 依赖。用已有本地缓存按锁文件补齐后离线复跑。此操作不能证明公网首次安装可用。
