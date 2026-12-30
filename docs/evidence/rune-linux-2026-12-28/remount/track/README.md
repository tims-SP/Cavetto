# 活动轨道卸载后复用同名 ID

Linux X11 开发窗口和 Chromium Web Preview 在同一调试示例中得到相同结果。**重挂后，新 ID 和复用 ID 两条轨道都从 24 移到 93，暂停的邻轨停在 75。** 两端各用 Dev CLI 经 `host_input` 点击 Start、Remove、Remount，每次只提交一个 Scene 修订。时钟使用 `deterministic_test`。

| 阶段 | Scene 修订 | Motion 帧 | 新 ID / 复用 ID 的 Left | 节点归属（两条轨道、邻轨） |
| --- | ---: | ---: | --- | --- |
| old | 2 | 1 | 75 / 75 | A、B、C |
| removed | 3 | 1 | 均无 | 无、无、C |
| handoff | 4 | 1 | 24 / 24 | D、E、C |
| new | 4 | 2 | 93 / 93 | D、E、C |

`main.tsx` 是实测的无权限 SDK 示例。两张卡片在 128 ms 线性动画的第 32 ms 移除，源码查询均返回 `NODE_NOT_FOUND`。重挂时 `flush()` 让 Solid 先声明优先级 1 的 base，同一提交再声明采用 `cancel` 的 enter。两者在同一 Motion 帧开始。再次步进 32 ms，enter 的预期位置为 24 + (300 − 24) × 32 / 128 = 93。若 base 仍胜出，结果会是 63。

## 离线核验

用已安装 Pillow 的 Python 3.11 或更高版本，在此目录运行 `python3 -IB verify.py`。脚本核对摘要、示例、轨迹与八张原图。每图逐像素检查三个 348 × 40 区域，包括移除后的整块背景。可另传 `--kit` 指向本次开发套件压缩包，`--project` 指向原构建的项目目录，重算套件、源码、调试包和映射的 SHA-256。

- `summary.json` 记录提交 `6530d4f0` 的完整版本和产物摘要。两端共用同一套件、SDK、示例和调试包，原生宿主与 Web 桥及 WASM 分别登记。报告只保留摘要和选定观测，无法从截图重建原始事件。
- `samples` 与 `left_trace` 是复测两端核对一致后合并的记录。每端独立按首次出现顺序给节点编号。源码归属对应 `Lane` 的第一处 Animated（running）、第二处 Animated（remounted）和 `peer-card`。三列顺序与表格相同。轨迹依次为序号、Motion 帧、虚拟微秒、事件、轨道、值、打断策略。两端各 14 条，丢弃 0 条。
- `host_input` 依次为按钮、修订、确认绘制时的累计帧数。`drawn` 是四阶段采图前读到的绘制计数。Linux 保存 960 × 680 的窗口帧，Web 保存 1120 × 720 的 Canvas 读回。两端恢复 `live_debug` 后另拍的收尾图已到 300，邻轨仍在 75，未混入本表。

**保留首败。** 首轮 Linux 通过，Web 在 old 阶段的第 6 条事件后中止。校验器误要求应用填满整个画布。复测核对了预览栏占据顶部 40 像素，应用始于 y = 40，高 680。Web 首败原图与复测 `web/old.png` 逐字节相同。修正的是验证器对视口的假设，随后两端使用同一版验证器复测。

## 在新工程中复验

1. 使用同一 Linux 开发套件，按 `packages/cavetto-sdk/README.md` 从空目录初始化项目。应用 ID 用 `org.example.motionremount`，名称用 `Motion remount`，权限列表置空。用文末示例替换 `src/main.tsx`，运行类型检查和 debug 构建。
2. 分别以 `npm run dev -- --no-watch` 和 `npm run dev -- --web --no-watch` 启动全新目标。缩放设为 1，Web 仅打开一个预览页。每次用项目的对应就绪文件调用 Dev CLI。确认无活动轨道、未启用减少动画，再执行 `acquire --role controller --ttl-secs 240` 和 `clock mode deterministic_test`。
3. 依次执行 `act start --action click`、`clock step 32`、`act remove --action click`、`act remount --action click`、`clock step 32`。每次输入都核对路由、监听器和修订。自第一次步进起，每条命令后等待 `render stats` 的修订匹配且绘制计数推进，再执行 `motion snapshot` 和 `capture --out`（每阶段指定新 PNG）。用 `query --id` 和 `source --id` 分别检查 `fresh-card`、`reuse-card`、`peer-card` 的节点与源码。
4. 保存 `motion trace 256` 后执行 `clock mode live_debug`，退出该目标。失败时先保留现场，禁止重发输入覆盖首败。

本例只覆盖一次受控卸载和重挂。未测试物理输入、独立 Web、其他平台、动态父容器或长期内存趋势，也不替代缓存界面重复挂载的 CI 验收。

<details>
<summary>实测的 src/main.tsx</summary>

~~~tsx
import { createSignal, flush, Show } from "solid-js";
import { mount } from "@cavetto/sdk";
import { Animated, Button, Label } from "@cavetto/sdk/ui";

type Phase = "idle" | "running" | "removed" | "base" | "enter";
type LaneProps = { readonly name: "fresh" | "reuse"; readonly phase: Phase };

function Lane(props: LaneProps) {
  return (
    <panel id={props.name + "-lane"} width={348} height={40} background="#e2e8f0">
      <Show when={props.phase === "running"}>
        <Animated id={props.name + "-card"} trackId={props.name === "fresh" ? "fresh-old" : "reuse-enter"}
          channel="left" easing="linear" duration={128} from={0} to={300}
          position="absolute" top={8} left={0} width={20} height={24} background="#0f766e" />
      </Show>
      <Show when={props.phase === "base" || props.phase === "enter"}>
        <Animated id={props.name + "-card"} trackId={props.name + (props.phase === "base" ? "-base" : "-enter")}
          channel="left" easing="linear" duration={128}
          priority={props.phase === "base" ? 1 : 0}
          interruption={props.phase === "base" ? "retarget_preserve_velocity" : "cancel"}
          from={props.phase === "base" ? 24 : 0} to={props.phase === "base" ? 180 : 300}
          position="absolute" top={8} left={0} width={20} height={24} background="#2563eb" />
      </Show>
    </panel>
  );
}

function Remount() {
  const [phase, setPhase] = createSignal<Phase>("idle");
  function remount() {
    setPhase("base");
    // Publish the first Animated declaration to the Solid tree. The SDK
    // commits the Scene at the end of the turn, after both declarations.
    flush();
    setPhase("enter");
  }

  return (
    <column id="motion-demo" width="full" height="full" padding={16} gap={8} background="#ffffff" color="#0f172a">
      <Label>Track ownership</Label>
      <row gap={8}>
        <Button id="start" disabled={phase() !== "idle"} onClick={() => setPhase("running")}>Start</Button>
        <Button id="remove" disabled={phase() !== "running"} onClick={() => setPhase("removed")}>Remove</Button>
        <Button id="remount" disabled={phase() !== "removed"} onClick={remount}>Remount</Button>
      </row>
      <Label>Fresh ID</Label>
      <Lane name="fresh" phase={phase()} />
      <Label>Reused ID</Label>
      <Lane name="reuse" phase={phase()} />
      <Label>Paused neighbor</Label>
      <panel id="peer-lane" width={348} height={40} background="#e2e8f0">
        <Show when={phase() !== "idle"}>
          <Animated id="peer-card" trackId="peer-hold" action={phase() === "running" ? "start" : "pause"}
            channel="left" easing="linear" duration={128} from={0} to={300}
            position="absolute" top={8} left={0} width={20} height={24} background="#b45309" />
        </Show>
      </panel>
    </column>
  );
}

mount(Remount);
~~~

</details>
