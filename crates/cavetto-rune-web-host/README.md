# cavetto-rune-web-host

> 架构定位　`L6` · `DOM-PLT` · `CMP-PLATFORM-WEB` · **浏览器 WASM 宿主组装入口（Rune + Host Renderer）**

本单元遵循 [项目说明](../../AGENTS.md)、[分层约束](../../docs/architecture-policy.json) 和 [运行时规范](../../docs/specs/runtime-and-core.md)。

## 职责

- `src/page.rs` 在浏览器主线程启动 Rune，使用与原生宿主共享的 `cavetto-rune-host-renderer`。应用通过 SpiderMonkey WASI Worker 提交本地操作，工作区协调器负责合成和换代。
- Rune 启动时可以用 CPU 绘制，在合适的 WebGPU 设备上交接。输入使用 `canvas[data-rune-canvas]`。CPU 绘制期间，上层画布仍然接收输入，像素来自下层 `canvas[data-rune-cpu]`。
- 首次布局前由 Rune 加载 `pkg/` 中的 Inter Regular、Medium 和 SemiBold。字体缺失时可回退到内嵌子集，但构建和发行验收必须核对三个完整字体和许可。浏览器负责补充字体未覆盖的字符。
- 只在 Rune 报告绘制后公开对应的节点布局和焦点。帧号、首次绘制和应用可交互时间分别记录。未观测到 GPU 呈现延迟时保持空值。
- 截图使用 Rune 的 `Tx::capture_frame` 回读当前 CPU 或 WebGPU 的 RGBA 像素。浏览器只负责编码 PNG。Web 的 `capture.render` 只支持当前画布的尺寸和缩放比例。场景换代、读回失败或请求自定义尺寸时返回错误。
- `src/motion.rs` 与实际渲染使用同一个 Motion 域。确定性时钟下，虚拟帧由调试命令推进。

## 非职责与边界

开发控制服务、包校验、应用存储和 Worker 管理由各自宿主管理。浏览器端保留隔离存储和能力差异。Web Preview 的验收证据只覆盖对应浏览器与构建。

## 构建和验证

准备仓库根目录所列 Rust、Node、WASI SDK 和与锁文件匹配的 wasm-bindgen 工具。通过 `node tools/dev-preview.mjs` 构建并启动本地服务。开发桥提供跨源隔离响应头和同源命令通道。

单独验证浏览器渲染包时，在仓库根目录执行

```sh
cargo build --locked -p cavetto-rune-web-host --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir pkg "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/cavetto_rune_web_host.wasm"
node tools/verify-web-abi.mjs --stage-fonts --wasm=pkg/cavetto_rune_web_host_bg.wasm
```

分发时保留生成的 `pkg/snippets` 子目录、Inter 字体和许可。应用入口使用 `tools/e2e/run-web-foundation.py` 验证真实浏览器操作，独立 SDK 应用使用 `tools/e2e/run-web-project.py`。运行时需要浏览器支持跨源隔离和 SharedArrayBuffer。
