# 内层滚动在两次重载后仍保持命中

2026-12-28 UTC · M1-SCROLL · Linux X11 与 Chromium Web Preview

三种配置都在打开和两次重载后，依次用真实滚轮下翻、按控件返回、在顶部再向上滚、按坐标下翻。**36 步均在各自 5 秒期限内结束。** 其中 9 步触及顶部，均按预期拒绝并保持位置。内层第三行上移 32 个逻辑像素，外层锚点始终不动。

| 环境 | 三页或三代的第三行纵坐标，每次相同 | 12 步中最慢一次 | 原图或数据 |
| --- | --- | --- | --- |
| Xvfb，Rune CPU | 467.5 → 435.5 → 467.5 → 467.5 → 435.5 | 656.880 ms | [起点](cpu-start.png) · [下翻](cpu-end.png) |
| Xvfb，指定 Vulkan，SoftwareGpu | 467.5 → 435.5 → 467.5 → 467.5 → 435.5 | 667.512 ms | [起点](gpu-start.png) · [下翻](gpu-end.png) |
| Chromium 156.0.8078.79 | 507.5 → 475.5 → 507.5 → 507.5 → 475.5 | 1,341.998 ms | [逐步回执摘录](summary.json) |

## 读图与核对帧

- [X11 驱动](../../../../../tools/e2e/x11_nested_scroll.py)按应用代次 1、2、3 分别确认已绘制的几何。内层左边缘的逻辑点为 (201, 448.5)，真实鼠标按整数坐标定位。滚轮使用 X11 按钮 5。第三行上移到终点时，末行底边恰好对齐视口下沿 476.5，首行已不可见。每步计时含输入、观察和客户区截图。
- 两个 X11 后端各 15 张现场图。每个后端的 9 张起点、返回和触顶图逐字节相同，6 张滚轮和按坐标下翻图也逐字节相同，故各保留两张。客户区 960 × 680，缩放 1 倍。前后差异仅位于内层，变化框为 (200, 421) 至 (279, 477)，不含右下端。取横向从 203 开始的 128 列，跳过裁剪后的上边缘，纵向从 421 开始的 23 行在起点图中只有向下平移 32 像素才能匹配，共 2,944 个像素。两后端同一状态的 128 × 56 行文本区域也完全相同。
- [浏览器驱动](../../../../../tools/e2e/web_nested_scroll.py)按新文档和启动标识确认页面更换。三页各自从代次 1 开始。嵌套页使用 WASM 的同帧已绘制快照，未另存 PNG。按边界算出的逻辑点为 (201, 488.5)。内层偏移依次为 0、32、0、0、32，外层两轴偏移始终为 0。浏览器计时覆盖输入和位置读回。各端计时包含不同工作，不能据此比较渲染速度。
- [公共回执检查](../../../../../tools/e2e/compositor_scroll.py)要求 CLI 的两次有效位移都经宿主输入，路由到同一个内层节点和落点，事件已派发，应用监听器未被调用。布局与绘制回执的帧和修订均须吻合。该示例允许无监听器滚动。触顶须得到 `NODE_NOT_ACTIONABLE`。边界后可以沿用同一帧，不能倒退或改变位置。

在 `nested` 中，`frames`、`y`、`first`、`last` 按起点和四步排列。后两项表示首末行是否可见。`ms` 只含四步，`receipts` 依次为按控件返回、边界拒绝、按坐标下翻。每份回执的帧须晚于操作前观察，且不晚于操作后观察。Web 的页内帧要先加上各自的桥接偏移 0、38、66。例如第二页返回的页内帧 24 对应桥接帧 62。跨页或跨代不沿用节点身份。

## 补充对照与限制

- 两组 X11 完整模式的外层变换区纵坐标均为 459 → 344 → 459，回程图与各自的起点图相同。软件 Vulkan 的两种画面还分别与[此前起点图](../initial.png)和[此前去程图](../scrolled.png)逐字节相同。Chromium 普通页的外层偏移是 0 → 133.5 → 0 → 0 → 133.5。普通套件没有逐步记录相同的 5 秒计时。Solid 的 30 步基准另作回归对照，未计入滚动。
- 以前的[首次超时与结果未知](../README.md)仍保留。本轮没有强制触发超时。[输入许可](../../../../../crates/cavetto-scene-mutation/src/ui_backend/permit.rs)区分派发前取消 `HOST_ACTION_EXPIRED` 和已开始但结果未确认 `HOST_ACTION_RESULT_UNKNOWN`。不能把未确认当作未执行。此次未复测超时注入、应用监听器主动处理、物理 GPU 或显示延迟。Web 只覆盖 Preview。
- [运行入口](../../../../../tools/e2e/run-xvfb-e2e.py)在 GPU 模式指定 Vulkan，现场层级是软件 GPU。嵌套记录不含独立设备型号。原始回执和启动标识不公开，离线数据不能重放输入或重新证明物理送达。重复的几何、锚点和层级在确认稳定后仅存一份。`report` 为各原始摘要文件的 SHA-256。

## 版本与复核

本机运行时及 UI Kit 调试应用的构建版本为 `90ab762247c4db20a98223c317644c412cf88ec1`。六个滚动相关脚本与 `3b606515465617580eeb2da1ebecd586576d80b5` 对齐。X11 嵌套模式直接核对了三份脚本摘要。完整模式和基准的 `2845338d` 加补丁与该提交的差异完全一致。Web 在 `d1fd3cd2` 基础上运行，六份脚本逐一同哈希。两个 Web 报告直接记录了相同的 44 项输入，均与源码或构建清单相符。`webInputs` 是按键排序、不含额外空白的输入 JSON 的 SHA-256。

X11 的二进制和应用摘要取自本轮构建清单，现场摘要未逐次记录加载字节。这是事后交叉核对。两个版本之间的运行时、UI Kit 示例、包和 Web 源码无差异，仍应区分构建版本与驱动版本。

在本目录用 Python 3.12 和 Pillow 运行[离线检查](verify.py)。它核对[文件清单](SHA256SUMS)、行像素、滚动终点、回执区间和时限，并在内存中检查过期帧、错代、错误边界、方向颠倒与超时等反例。

```sh
python3 -B verify.py --self-test
```

复跑时使用带上述构建产物的仓库根目录、已安装的 Xvfb 与 Chromium、全新输出目录。两种 X11 参数分别执行一次。[Web 入口](../../../../../tools/e2e/run-web-rendering.py)使用本机桥和项目资源。

```sh
for renderer in cpu gpu
do
  python3 -B tools/e2e/run-xvfb-e2e.py --framework uikit --mode nested-scroll \
    --app-bin target/release/cavetto-dev-host --cli-bin target/release/cavetto-dev \
    --bundle dist/uikit-showcase.debug.js --uikit-renderer "$renderer" --out-dir "$OUT/$renderer"
done
python3 -B tools/e2e/run-web-rendering.py --verify-nested-scroll --browser chromium \
  --web-bridge target/release/cavetto-web-bridge --cli target/release/cavetto-dev \
  --bundle dist/uikit-showcase.debug.js --out "$OUT/web"
```
