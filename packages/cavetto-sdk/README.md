# @cavetto/sdk

将 Solid 2、Cavetto UI Kit 和应用编译器装入一个 npm 包。从外部目录开发应用只需要 Node.js 22.12 以上、npm 和可信来源的 SDK 压缩包。首次安装依赖需要 npm 镜像或已有缓存。启动原生窗口、Web Preview 和连接调试器还需要对应平台的 Cavetto 开发工具。

完成快速开始后，如需签名与安装独立应用，请参阅[签名与安装独立应用](#签名与安装独立应用)，该示例仅用于本机自托管测试，实际启动窗口还需另行安装 Linux 桌面程序。

## 从空目录开始

把 SDK 压缩包放在当前目录，在 Linux 终端运行以下命令。请把示例 ID 换成自己的反域名标识。初始化只创建新目录，已有同名目录会得到错误。

~~~sh
sdk="$PWD/cavetto-sdk-0.1.0.tgz"
npm exec --yes --package="$sdk" -- cavetto-app init notes \
  --sdk="$sdk" --id=org.example.notes --name="我的笔记"
cd notes
npm install
npm run typecheck
npm run build -- --profile=debug
npm run build
~~~

保留 SDK 包及其相对位置，提交生成的应用源码和 package-lock.json。后续在相同目录结构下运行 npm ci 即可复原依赖。开发工具和应用项目可放在仓库之外。

编辑 src/main.tsx 即可更改笔记功能。模板通过公开的 Input、Button、Card 和 Label 组件显示文本、保存状态和读写错误。选择 Save 后等待 Saved，再关闭并在相同项目、相同宿主和相同应用 ID 下重启。Restored 表示恢复了上一次保存的本地数据。拒绝访问或不支持存储时会给出错误码。未保存的内存状态会在重载或退出时丢失。

## 连接本地开发工具

从与 SDK 同一次源码构建的开发套件中解压 `cavetto-dev`，将 `CAVETTO_DEV_HOME` 设为该目录的绝对路径。分别取得 SDK 和套件时，先用构建记录核对两者的源码提交及产物摘要，并确认套件架构与本机一致。只在信任的源码目录运行开发命令。启动器会执行该项目的 npm 构建脚本并仅在回环地址绑定开发服务。

如果启动时报 `Set CAVETTO_DEV_HOME to the absolute path of the Cavetto development tools`，请检查变量是否已导出并指向解压后的套件根目录。应用已安装或构建成功后，原生启动仍需该目录中的可执行文件 `bin/cavetto-dev-host` 和 `bin/cavetto-dev`。Web Preview 使用 `bin/cavetto-web-bridge` 和 `bin/cavetto-dev`。如果报 `ENOENT` 或 `EACCES` 且错误路径位于 `bin/`，请检查该文件是否存在且可执行。

~~~sh
export CAVETTO_DEV_HOME="$HOME/cavetto-dev"
npm run dev
~~~

在另一个终端进入同一项目目录，设置相同的环境变量后运行 Web Preview。按终端打印的本地地址打开浏览器。工具包需包含两端的开发宿主、cavetto-dev、平台脚本、WASM 和 Worker 资源。保留 pkg 中的 cavetto_rune_web_host.js、cavetto_rune_web_host_bg.wasm、cavetto_spidermonkey.wasm、Inter-Regular.ttf、Inter-Medium.ttf、Inter-SemiBold.ttf、Inter-LICENSE.txt 以及该版本 wasm-bindgen 引用的完整 snippets 目录。Web Preview 还需要随包提供的 `platforms/web` 脚本和 `pkg/cavetto_video.wasm`、`pkg/cavetto_video.LICENSE.txt`、`pkg/cavetto_video.RELINK.txt`。后两份文件分别说明解码器许可证和重新链接方法。

Web 启动器会在执行应用构建前核对浏览器导入的宿主函数、配套 JS 导出、静态解码器和字幕接口、字体及绑定模块引用的脚本。遇到资源缺失、说明文件为空或 ABI 不匹配时，请重新解压同一版本的完整工具包，无需单独安装 FFmpeg。普通笔记应用无需声明媒体权限。单独进行类型检查、应用构建或启动 Linux 原生宿主无需 Web 资产。

~~~sh
npm run dev -- --web
~~~

如果无法取得同版 Linux 开发套件，可检出 SDK 对应的源码提交，按仓库 `docs/specs/devtools-and-ci-runbook.md` 的「Linux 开发套件和 Web Preview」准备工具链和媒体依赖。在该检出目录运行 `npm run dev:core:web` 并正常退出，保留生成的 `pkg`、媒体缓存和 Cargo 目标目录，再执行：

~~~sh
cargo build --locked -p cavetto-dev-host -p cavetto-dev-cli \
  --bin cavetto-dev-host --bin cavetto-dev --bin cavetto-web-bridge
python3 tools/package_core.py linux --dev-kit --out target/linux-kit
~~~

输出目录须为空。在产物目录运行 `sha256sum -c SHA256SUMS` 校验 `Cavetto-DevKit-linux-$(uname -m).tar.gz`，解压后在 `cavetto-dev/` 内运行同一命令校验套件内容。套件内的 `cavetto-sdk-*.tgz` 来自同一次构建。

每个目标有独立的就绪文件。终端给出就绪信息后，可以从同一项目目录另开终端执行以下命令。Web 使用 .cavetto/web-runtime-ready.json。如开发服务设置了 CAVETTO_DEV_RUNTIME_TOKEN，CLI 也需要从受信环境继承它。不要把令牌写入项目文件。

~~~sh
cli="$CAVETTO_DEV_HOME/bin/cavetto-dev"
ready=.cavetto/native-runtime-ready.json
"$cli" --ready-file "$ready" app status
"$cli" --ready-file "$ready" cap list
"$cli" --ready-file "$ready" debug targets
"$cli" --ready-file "$ready" observe
"$cli" --ready-file "$ready" source --id note-input
~~~

保存 src 目录中的代码、cavetto.json 或 tsconfig.json 会触发调试构建并请求宿主重载。编译失败时，修复终端提示的错误并再次保存。更改应用 ID 需要先退出宿主，再重新启动。可加 --no-watch 关闭监听。Ctrl+C 结束当前开发会话。原生开发状态按项目真实路径和应用 ID 隔离，默认保存在 ~/.local/state/cavetto-dev/native/projects 下，设置 XDG_STATE_HOME 可以更改状态根目录。Web 与原生使用独立的数据空间。

Agent 可以在保存前执行 `"$cli" --ready-file "$ready" watch`，记下 `data.cursor`。保存后执行 `"$cli" --ready-file "$ready" watch --after "$cursor"`。构建失败或重载失败时，命令会以非零状态退出，仍需从标准输出读取 JSON，保留新的 `data.cursor` 供修复后使用。重载成功时核对 `data.active_code_revision`，再用 `query` 检查目标控件。Linux 和 Web Preview 各自保存游标，重启后重新获取。连续编辑可能合并成一次构建。

使用 MCP 的 Agent 可以通过 `app.status` 读取 `telemetry.project_watch`。在同一会话内比较保存前后的 `sequence`，序号增大时检查 `outcome` 和 `active_code_revision`。初始为 `idle`，构建失败为 `build_failed`，重载未获确认为 `reload_failed`，重载成功为 `reloaded`。若字段缺失、为 null 或 `connected` 为 false，监听结果不可用。

Linux 调试窗口和 Web Preview 都可以核对一次保存后实际绘制的工程版本。先选择一个目标，在保存前读取它的游标。若要同时观察两个目标，请在两个终端分别操作，保持各自的就绪文件和游标。

~~~sh
ready=.cavetto/native-runtime-ready.json
# Web Preview 使用 ready=.cavetto/web-runtime-ready.json
cursor=$("$cli" --ready-file "$ready" watch | node -p 'JSON.parse(require("node:fs").readFileSync(0,"utf8")).data.cursor')
# 现在保存工程，等 SDK 生成新的调试包
revision=$(node -p 'require("./dist/app.debug.js.manifest.json").code_revision')
"$cli" --ready-file "$ready" watch --after "$cursor" --expect-revision "$revision"
"$cli" --ready-file "$ready" inspect-node --id save-note
~~~

成功时，检查 `data.project_frame` 的 `generation`、`scene_revision`、`frame_seq` 与 `code_revision`。Linux 的 `source` 为 `linux`，宿主核对已提交的调试构建与当前窗口实际绘制的场景。Web Preview 还要求浏览器连接和 Worker 就绪。可通过 MCP 的 `app.status` 读取 `telemetry.project_frame`，对照 `ui.inspect_node` 的 `source.activeCodeRevision`。刷新浏览器时帧序号递增，应用代次可以保持原值。

版本不符、浏览器断开或画面尚未确认时，带 `--expect-revision` 的检查返回非零退出码并保留新游标。先用 `app status` 查看当前构建和画面。若只有旧版 Linux 工具，更新配套的宿主与 CLI 后再检查。核对实际交互和持久化仍需 `act`、`query` 和 `trace --op`，请勿自动重发未确认的写入。

在可写的笔记测试项目中，先确认保存按钮绑定的源码与当前版本一致，且当前提示不是 `Saved`。下面的操作会实际保存笔记。若已修改提示文本，请传入修改后的完整提示。

~~~sh
"$cli" --ready-file "$ready" acquire --ttl-secs 30
"$cli" --ready-file "$ready" act save-note --expect-revision "$revision" \
  --expect-id note-status --expect-text 'Saved'
"$cli" --ready-file "$ready" capture --out saved.png
~~~

[核对操作结果](../../crates/cavetto-dev-cli/README.md#核对操作结果)时，保留 `data.receipt.operation_id` 和 `data.verification`。检查存储还需在重新打开项目后读取笔记。MCP 可先调用 `session.lease.acquire`，将 `data.lease_epoch` 作为 `host.input` 的 `leaseEpoch`。派发后用 `trace.query` 查同一 `operationId` 的 `host.input.dispatched`，再用 `ui.wait` 等待大于原帧的 `afterFrameSeq` 条件，用 `ui.query` 核对完整结果。客户端不能自动重放未确认的写入。

查看 `cap list` 时先核对 `permission_target`。`runtime` 表示宿主运行时的权限。即使 `cap revoke storage.app` 成功，工程仍可能保存笔记。`cap grant` 也无法替工程添加缺失的声明。验证工程权限时，使用隔离的测试项目修改声明，确认重载成功并实际读写数据。

应用返回 `DENIED` 时，用 `cap list` 或只读 MCP `capability.list` 检查 `project.app_id`、`project.code_revision` 和 `project.declared`。例如，宿主对 `storage.app` 报告 `granted`，但运行中的工程未声明它，应用仍无法保存。请在 cavetto.json 的 permissions 中补上声明，等重载成功后再查。空数组表示未声明任何能力，project 为 null 或缺失时无法据此判断。声明本身不授予权限，选择文件仍需用户实际操作。

排查 Web Preview 的 `file.picker` 时，先确认工程已声明，再用 `app status` 或只读 MCP `app.status` 检查 `telemetry.browser_connected` 和 `telemetry.project_file_picker`。后者记录最近激活的浏览器工程握手。核对 `app_id`、`code_revision` 和 `protocol: 1`。值为 null 或字段缺失时，无法确认浏览器选择器已接入，请核对页面连接并使用配套的预览工具和 Worker。`cap list` 的 `file_dialog` 描述原生对话框。浏览器走单独的文件选择入口。

`activation: "user_gesture"` 表示每次都要用户在当前页面直接操作。Agent 的 `act` 能测试拒绝路径。验收成功路径时，在页面按钮的同步回调中发起请求，核对接收应用并选择文件，再检查应用显示的结果。握手信息不会随对话框开关改变，也不能证明用户已授权。

Web Preview 顶栏显示 **Build failed** 时，画面仍来自上一次成功构建。显示 **Reload failed** 时，构建已完成，自动重载未获确认。点击顶栏提示查看下一步，再检查启动预览的终端。如果另一个控制者持有租约，请等租约到期再保存。下一次保存并成功重载后，提示自动消失。

## 应用契约

cavetto.json 只接受以下四个字段。

~~~json
{
  "id": "org.example.notes",
  "name": "我的笔记",
  "version": 1,
  "permissions": ["storage.app"]
}
~~~

- id 最多 128 个 ASCII 字符，至少两段，以点分隔。每段首尾为小写字母或数字，中间还可以使用连字符。
- name 为 1 到 80 个 Unicode 标量值。允许自然书写的从右向左文字和组合表情。名称不能仅由空白和常见零宽字符组成，也不能包含控制字符、双向控制符或换行分隔符。
- version 是正的 JavaScript 安全整数。发行新版本时递增。
- permissions 接受空数组，或由 "storage.app"、"file.picker"、"notifications" 和 "clipboard" 组成的任意无重复子集。构建保留声明顺序。声明权限后仍由宿主对每次操作授权。
- 可选的 `"resourceReview": {"version": 1}` 独立于 permissions。签名清单保留该声明，供支持它的受信宿主识别单项资源申请。实际资源由宿主核对，读取仍须经过用户确认及当前授权。省略时沿用原清单格式。

SDK 的公开入口包括以下接口。

| 导入 | 用途 |
| --- | --- |
| @cavetto/sdk | mount、storage、JsonValue、StorageResult、onAdmissionAvailable、AdmissionSubscription、readAdmissionResult、AdmissionCheckpoint、AdmissionResultRead |
| @cavetto/sdk/ui | 与内置应用同源的 81 个 Solid UI Kit 组件及其属性类型 |
| @cavetto/sdk/tokens | 主题、尺寸和组件样式 |
| solid-js | createSignal、createMemo 等响应式接口 |

mount(view) 在当前应用代次内挂载一次。应用使用编译器生成的 JSX 类型和渲染入口，无需引入 DOM 或访问宿主内部对象。下面的写法可替换 src/main.tsx，用来确认交互与响应式刷新。

~~~tsx
import { createSignal } from "solid-js";
import { mount } from "@cavetto/sdk";
import { Button, Label } from "@cavetto/sdk/ui";

function Counter() {
  const [count, setCount] = createSignal(0);
  return (
    <column padding={16} gap={8}>
      <Label id="count" selectable>{count()}</Label>
      <Button id="increment" label="增加" onClick={() => setCount(value => value + 1)} />
    </column>
  );
}
mount(Counter);
~~~

需要让用户复制文字时，可以给 Label、Typography 或原生的 label、text、span、p、paragraph 设置 selectable。默认不启用。文字里的变量、空格和换行可以一起选中。独立的子控件和带样式的子元素保留单独的布局，此时请在需要复制的文字节点上分别设置这个属性。该选项不增加 Tab 停留点，也不允许应用自行读取剪贴板。

页内导航可以使用 `<Button role="link" label="阅读计划" onClick={openPlan} />`。由应用提供 openPlan，负责切换页面。按 Enter 或点击才会调用它。Space 在当前页面或弹层内向后滚动，Shift+Space 向前滚动。此角色不会打开外部网址或授予网络权限。

storage.get(key) 和 storage.set(key, value) 同步返回 StorageResult。只有 ok 为 true 时才读取 value。get 对缺失键返回 null，应用应校验读到的数据类型。set 接受 JSON 值，仅在应用激活后可写。键长度为 1 至 256 个 UTF-8 字节，包含键名和结构的请求上限为 64 KiB。不要用应用存储保存生产凭据。

这些接口只操作当前安装的私有键值存储；SDK 尚无 Files 提供方发现、选择、授权或保存 API。

在要求显式选择的保存流程中，由受信宿主确认选定实例的 `Subject`，再核对调用授权和保存目的地；单个候选的发现结果也不替代这些步骤。选定实例或代次失效时拒绝原请求，不隐式改路。重开或重选后，宿主重新核对存活主体与仍可用的批准，并确认本次保存。宿主接线见 [Core 指南](../../crates/cavetto-core/README.md)。

| 失败码 | 处理建议 |
| --- | --- |
| UNSUPPORTED_CAPABILITY | 当前宿主没有该能力，向用户提示缺少存储支持 |
| INVALID_ARGUMENT | 检查键、JSON 值和请求大小 |
| DENIED | 检查应用权限与宿主授权，保留未保存内容 |
| STORAGE_ERROR | 宿主调用或响应异常，向用户反馈失败并保留输入 |

原生 Notes 的存档损坏、不可读或写入失败返回 STORAGE_ERROR，不表示应用缺少权限。读取失败不会把旧档当作空白数据，写入失败不会覆盖损坏原档；保留输入并先处理存储故障。真实撤权、未声明能力及过期代次仍返回 DENIED。正式 Web 的错误投影独立验收，原生结果不能代替。

### 读取已受理任务的结果

已接入任务投递的原生宿主会在确认签名应用、执行代次和当前授权后，给指定应用一次读取机会。用 `onAdmissionAvailable(taskId => { … })` 注册监听。每个执行代次同时只允许一个监听，重复注册会返回 `BUSY`。离开时对注册成功的返回值调用 `dispose()`，不会清除已保存的数据。

通知只提供任务编号。用它查出自己的检查点，在回调的第一个 `await` 前调用 `readAdmissionResult({ taskId, committedCursor })`，传入原任务编号和自己已保存的 32 字节游标。可以等待这次调用的 Promise。若先等待其他操作再读取，本次机会已经结束。读取不会创建任务、重做保存或提交游标。应用应把业务结果和返回的 `cursor` 一起持久化，写入失败时保留旧游标。

- 成功返回的 `value` 为 `null` 时，没有新的终态。其余结果应按 `snapshot.status` 区分成功、失败和取消。遇到 `Failed: "UnknownOutcome"`，先核对原目的地。
- `INVALID_ARGUMENT` 表示检查点格式不正确。`DENIED` 表示本次读取未获准。`RESYNC_REQUIRED` 表示应向任务所有者核对原始记录。`READ_ERROR` 表示未取得可信回复。以上情况都保留原游标。
- 未接入该投递的宿主、普通 Web 运行环境和缺少专用读取入口的应用返回 `UNSUPPORTED_CAPABILITY`。应用存储权限不能代替任务授权。

仓库中的 `tools/e2e/admission-consumer.ts` 演示了检查点读取、重复投递和业务提交。可在支持 SpiderMonkey 的 Unix 桌面开发环境从仓库根目录运行以下命令。测试用 npm 归档编译外部应用，在受管子进程中启动两个签名实例，结束该进程后用原检查点继续。

~~~sh
work=$(mktemp -d)
export CAVETTO_TEST_ADMISSION_SDK="$work/consumer.js"
npm run test:app-sdk &&
  cargo test --locked -p cavetto-dev-host --lib two_signed_vms_recover_one_result_after_owned_process_exit -- --nocapture
unset CAVETTO_TEST_ADMISSION_SDK
~~~

## 用同一个应用检查键盘、菜单和确认操作

下面的草稿编辑器只保留内存状态，适合在开发环境验证交互。将整段示例写入 src/main.tsx。运行 npm run typecheck，再分别启动原生和 Web Preview。保留这两个窗口的数据隔离。

~~~tsx
import { createSignal } from "solid-js";
import { mount } from "@cavetto/sdk";
import { AlertDialog, Button, Checkbox, DropdownMenu, Label, Textarea } from "@cavetto/sdk/ui";
import { themes } from "@cavetto/sdk/tokens";

function Draft() {
  const theme = "light";
  const [text, setText] = createSignal("");
  const [locked, setLocked] = createSignal(false);
  const [menu, setMenu] = createSignal(false);
  const [confirm, setConfirm] = createSignal(false);
  const [editing, setEditing] = createSignal(false);
  return (
    <column width="full" height="full" overflow="scroll" padding={20} gap={12}
      background={themes[theme].background} color={themes[theme].foreground}>
      <Label>{editing() ? "编辑中" : "草稿"}</Label>
      <Textarea id="draft" theme={theme} name="草稿正文" value={text()} readOnly={locked()} height={132}
        onInput={setText} onFocus={() => setEditing(true)} onBlur={() => setEditing(false)} />
      <Checkbox id="lock" theme={theme} label="只读" checked={locked()} onCheckedChange={setLocked} />
      <Button id="actions" theme={theme} label="整理文字" disabled={locked() || !text()} onClick={() => setMenu(true)} />
      <DropdownMenu id="edit-menu" theme={theme} anchorRef="actions" open={menu()} onOpenChange={setMenu}
        items={[
          { id: "trim", label: "去掉首尾空白", onSelect: () => setText(text().trim()) },
          { id: "upper", label: "转为大写", onSelect: () => setText(text().toUpperCase()) },
        ]} />
      <Button id="clear" theme={theme} label="清空草稿" disabled={locked() || !text()} onClick={() => setConfirm(true)} />
      <AlertDialog id="confirm" theme={theme} title="清空草稿？" open={confirm()} onOpenChange={setConfirm}>
        <Button id="delete" theme={theme} label="确认清空" variant="destructive" onClick={() => {
          setText("");
          setConfirm(false);
        }} />
        <Button id="cancel" theme={theme} label="取消" autoFocus onClick={() => setConfirm(false)} />
      </AlertDialog>
    </column>
  );
}

mount(Draft);
~~~

把示例里的 theme 从 "light" 改成 "dark" 可检查另一套主题。根容器同时设置背景和前景，随组件一起切换。菜单和模态层也要显式传入 theme。没有传入主题的编辑框继承父级文字颜色。

1. 用 Tab 进入草稿框，输入英文和中文。候选词未确认时按 Esc，应保留已提交的内容。用平台快捷键复制选区、撤销和重做。
2. 选中“只读”后仍可复制，不能写入。两个修改按钮应停用。取消只读后，打开“整理文字”，用方向键选择“转为大写”并按 Enter。
3. 打开“清空草稿”。初始焦点应停留在“取消”。检查 Tab 循环、Esc 返回原按钮和外部点击不会清空草稿。再次打开并选择“确认清空”，两个修改按钮应停用。

对可能产生重复操作的异步提交，应用应在开始工作前记录进行中状态，在 finally 中复位。把这个状态传给 Button 的 loading 和可选的 loadingLabel。loading 期间按钮报告 busy 并停止触发 onClick。应用仍应在提交函数中检查同一个状态，防止其他入口重复提交。

autoFocus 只指定新打开的模态弹层中的初始焦点。普通页面不会因此抢走焦点。弹层可分别设置 dismissOnEscape 和 dismissOnOutside。AlertDialog 默认不因外部点击而关闭。关闭两个途径时，必须提供可达的关闭控件。上述步骤是验收方法，各平台需单独记录结果。

## 用键盘调整阅读偏好

将 src/main.tsx 替换为下例。RadioGroup 和 Select 共享一个受控值，切换任一处都会更新另一处。value 在同一个选项组内需要唯一。Tabs 省略 value 时在组件内记录选中项。

~~~tsx
import { createSignal } from "solid-js";
import { mount } from "@cavetto/sdk";
import { Label, RadioGroup, Select, Slider, Tabs } from "@cavetto/sdk/ui";
import { themes } from "@cavetto/sdk/tokens";

function Preferences() {
  const theme = "light";
  const [layout, setLayout] = createSignal("page");
  const [zoom, setZoom] = createSignal(1);
  const options = [
    { value: "line", label: "单栏" },
    { value: "book", label: "双页", disabled: true },
    { value: "page", label: "整页" },
  ];
  return (
    <column width="full" height="full" overflow="scroll" padding={20} gap={12}
      background={themes[theme].background} color={themes[theme].foreground}>
      <Label>阅读布局</Label>
      <RadioGroup id="layout" name="阅读布局" theme={theme}
        options={options} value={layout()} onValueChange={setLayout} />
      <Select id="picker" name="切换布局" theme={theme}
        options={options} value={layout()} onValueChange={setLayout} />
      <Label>正文字号倍率</Label>
      <Slider id="zoom" name="正文字号倍率" theme={theme} min={0.8} max={1.55} step={0.1}
        value={zoom()} onValueChange={setZoom} />
      <Tabs id="section" name="预览" theme={theme} items={[
        { value: "preview", label: "正文", content: <label id="preview" fontSize={16 * zoom()}>正文示例</label> },
        { value: "notes", label: "注释", content: <Label>暂无注释</Label> },
      ]} />
    </column>
  );
}

mount(Preferences);
~~~

用 Tab 进入单选组，焦点应停在“整页”。按向上键应跳过停用的“双页”，选中“单栏”。再按 Tab 和 Enter 打开选项列表。上下键只移动焦点，Esc 保留原值，Enter 提交选择并返回触发器。

拖动滑块时先预览位置，松开后更新正文，取消拖动保留原值。轨道有焦点时，方向键逐步调整，Home 和 End 到达两端。按钮可以执行相同的增减操作，达到边界后对应按钮停用。最后一个间隔可以小于 step，本例中从 1.5 调到 1.55 即达最大值。范围上下限必须为有限数值，max 大于 min，step 必须为正数且能改变端点值。无效配置会显示错误。继续按 Tab 进入选项卡，左右键切换正文和注释。

## 选择阅读计划的截止日期

把下面的示例复制到 src/main.tsx。示例从闰年的二月开始，演示每月 27 日不可选的业务规则。每列表示计划在五个等长时段末累计读到的页数。切换月份只改变视图。选中日期才更新页数。

~~~tsx
import { createSignal, Show } from "solid-js";
import { mount } from "@cavetto/sdk";
import { Button, Calendar, Chart, DatePicker, Label } from "@cavetto/sdk/ui";
import { themes } from "@cavetto/sdk/tokens";

type Day = { year: number; month: number; day: number };

function ReadingPlan() {
  const [date, setDate] = createSignal<Day>({ year: 2024, month: 2, day: 26 });
  const [page, setPage] = createSignal({ year: 2024, month: 2 });
  const [showRhythm, setShowRhythm] = createSignal(false);
  const toggleRhythm = () => setShowRhythm(visible => !visible);

  function choose(next: Day) {
    setDate(next);
    setPage({ year: next.year, month: next.month });
  }
  const closed = (day: Day) => day.day === 27;
  const target = () => date().day * 4;

  return (
    <column width="full" height="full" overflow="scroll" padding={16} align="center"
      background={themes.light.background} color={themes.light.foreground}>
      <row width="full" gap={20} align="start" justify="center" flexWrap={true} flexShrink={0}>
        <column width={268} gap={10}>
          <label fontSize={20} fontWeight="bold">月度阅读计划</label>
          <Label>从每月一日起，每天阅读四页</Label>
          <DatePicker id="choose-date" theme="light" locale="zh-CN"
            date={date()} onDateChange={choose} isDateDisabled={closed} />
          <Calendar id="reading-month" theme="light" locale="zh-CN"
            year={page().year} month={page().month}
            onMonthChange={(year, month) => setPage({ year, month })}
            date={date()} onDateChange={choose} isDateDisabled={closed} />
          <Label id="goal">{"本月累计目标 " + target() + " 页"}</Label>
          <row justify="center">
            <column width={202}>
              <Chart id="daily-pages" name="五个阶段的累计页数" onClick={toggleRhythm}
                values={[1, 2, 3, 4, 5].map(i => Math.round(target() * i / 5))} />
            </column>
          </row>
        </column>
        <column width={360} gap={10}>
          <Button id="toggle-rhythm" theme="light" expanded={showRhythm()}
            label={showRhythm() ? "收起阅读节奏" : "查看阅读节奏"} onClick={toggleRhythm} />
          <Show when={showRhythm()}>
            <Label>先专心读一段，稍作休息，再继续阅读。</Label>
            <custom_paint id="reading-rhythm" name="阅读节奏示意图" width={360} height={90}
              paintCommands={[
                { kind: "rect", x: 6, y: 6, w: 348, h: 78, radius: 6,
                  color: { r: 0.106, g: 0.110, b: 0.102, a: 1 } },
                { kind: "line", x1: 18, y1: 68, x2: 340, y2: 68, width: 2,
                  color: { r: 0.267, g: 0.278, b: 0.255, a: 1 } },
                { kind: "path", fill: false, stroke_width: 2.5,
                  color: { r: 0.510, g: 0.616, b: 0.537, a: 1 },
                  ops: [
                    { op: "move_to", x: 18, y: 60 },
                    { op: "curve_to", x: 140, y: 14, cx: 80, cy: 14 },
                    { op: "curve_to", x: 260, y: 52, cx: 200, cy: 52 },
                    { op: "line_to", x: 336, y: 22 },
                  ] },
                { kind: "text", text: "本月目标 " + target() + " 页", x: 66, y: 44, size: 12,
                  color: { r: 0.957, g: 0.945, b: 0.918, a: 1 } },
              ]} />
          </Show>
        </column>
      </row>
    </column>
  );
}

mount(ReadingPlan);
~~~

1. 用 Tab 进入日历。左右键逐日移动并跳过禁用日期，上下键沿同一星期列移动。Home 和 End 定位本行，配合 Ctrl 或 Command 定位整月。月初和月末使用上个月、下个月按钮翻页。
2. 选中 2 月 29 日，累计目标应从 104 页变为 116 页。打开上方的日期选择按钮，浏览别的月份后按 Esc 或取消。原日期和图表应保持不变。再选中 3 月 1 日，两个控件应同时更新。
3. 点击柱状图或「查看阅读节奏」展开示意图。曲线表示专注、短休和继续阅读的节奏。再点一次可收起。使用柱状图下方的数字按钮查看各阶段的累计页数。
4. 日期用本地公历的 year、month、day 表示。年份范围 1 到 9999，月份从 1 到 12。没有给定初值时显示当前本地月份，不预选日期。日历不把日期转换为午夜时间戳。locale 可选 en 或 zh-CN，默认分别从周日或周一开始。weekStartsOn 接受 0 到 6，0 代表周日。

Calendar 和 DatePicker 支持相同的 date 和 onDateChange。提供 date 时应用负责更新它，null 表示未选择。省略 date 可使用组件内部状态，用 defaultDate 设置初值。配对传入 year、month 与 onMonthChange 可控制翻页。只读的月份不显示为可翻页。isDateDisabled 接收完整日期，disabled 停用整个控件。旧的 Calendar.selectedDay、onSelectDay 与 DatePicker.value、onChange 仍适用于只处理日号的表单。需要跨月或区分年份时使用完整日期。

## 摘录与翻页

把下面的示例粘贴到 src/main.tsx。两篇小文各有三个片段。先从《雨后》翻到第二段，拖动选中文字，按 Ctrl+C，再把它粘贴到摘录框。切换到《清晨》时页码回到第一页，摘录不变。本例只在当前会话中保留摘录。要跨会话保存，沿用脚手架的 storage.get 和 storage.set。

~~~tsx
import { createSignal } from "solid-js";
import { mount } from "@cavetto/sdk";
import { themes } from "@cavetto/sdk/tokens";
import { Button, Carousel, Dialog, Input, Pagination, Typography } from "@cavetto/sdk/ui";

const works = [
  { title: "雨后", lines: ["雨停在窗沿。", "水滴落进茶杯。", "屋檐下又响起脚步。"] },
  { title: "清晨", lines: ["木门轻响。", "渔船离开小港。", "晨光掠过湿润的石阶。"] },
];

function Excerpts() {
  const [index, setIndex] = createSignal(0);
  const [page, setPage] = createSignal(1);
  const [note, setNote] = createSignal("");
  const [open, setOpen] = createSignal(false);
  const work = () => works[index()]!;
  const titles = works.map((item, i) => <label id={"title-" + i}>{item.title}</label>);
  return (
    <column width="full" height="full" padding={12} align="center" overflow="scroll"
      background={themes.light.background} color={themes.light.foreground}>
      <column width={292} gap={14}>
        <Typography variant="h2">摘录簿</Typography>
        <Carousel id="books" theme="light" locale="zh-CN" name="切换文章"
          items={titles} index={index()} onIndexChange={i => { setIndex(i); setPage(1); }} />
        <Typography id="excerpt" selectable>{page()}. {work().lines[page() - 1]}</Typography>
        <Pagination id="pages" theme="light" locale="zh-CN" name="选择片段"
          totalPages={work().lines.length} page={page()} onPageChange={setPage} />
        <Input id="clip" theme="light" name="我的摘录" value={note()}
          placeholder="将摘录粘贴在这里" onInput={setNote} />
        <Button id="clear" theme="light" variant="secondary" label="清空摘录"
          disabled={!note()} onClick={() => setNote("")} />
        <column id="reading-guide" height={110} overflow="scroll" gap={12}>
          <Dialog id="full-text" title={work().title} theme="light"
            open={open()} onOpenChange={setOpen}
            trigger={<Button id="read-more" label="查看全文" role="link" theme="light"
              variant="outline" onClick={() => setOpen(true)} />}>
            <Typography selectable>{work().lines.join("\n")}</Typography>
            <Button id="back" theme="light" label="返回" onClick={() => setOpen(false)} />
          </Dialog>
          <column gap={12} flexShrink={0}>
            <label id="guide-copy">拖动选中想保留的片段。</label>
            <label>按 Ctrl+C 复制，再粘贴到摘录框。</label>
            <label>你还可以在摘录框里写下自己的想法。</label>
            <label>切换文章时会保留摘录。</label>
            <label id="guide-last">退出应用前请自行保存摘录。</label>
          </column>
        </column>
      </column>
    </column>
  );
}

mount(Excerpts);
~~~

视口中的“查看全文”是页内链接。按 Enter 打开全文，按 Esc 返回。该链接有焦点时，Space 滚动提示文字，Shift+Space 反向滚动。

要核对调试器位置，在摘录簿启动后运行以下命令。沿用上文的 cli 和 ready 变量。默认显示《雨后》时 title-0 位于生成标题的 label。切换到《清晨》后，请改查 title-1。两者来自同一行，只有当前标题处于挂载状态。反向查询使用当前项目实际的行号。

~~~sh
"$cli" --ready-file "$ready" source --id title-0
"$cli" --ready-file "$ready" source --id excerpt
line=$(grep -n 'id={"title-" + i}' src/main.tsx | cut -d: -f1)
"$cli" --ready-file "$ready" source --file src/main.tsx --line "$line"
~~~

- Pagination 从第 1 页开始。省略 page 时由组件保存当前页，初值由 defaultPage 设置。totalPages 可以是 0。
- Carousel 从索引 0 开始。省略 index 时由组件保存当前位置，初值由 defaultIndex 设置。当前项以外的内容在切换时卸载，切回后恢复监听器。
- 传入受控值时由应用在回调中写回。缺少对应回调、disabled 为 true、集合为空或已到边界时，相应的翻页按钮停用。数量与位置须为安全整数。数量为负或数值非法时显示错误并停用翻页。集合缩小时当前位置限制到可用范围，不会自动调用回调。

## 上下文菜单与主操作

按钮的主操作和上下文请求可以不同。下面把“切换字号”设为常用操作，同时保留“更多字号”按钮作为无需手势的入口。将代码写入 src/main.tsx。

~~~tsx
import { createSignal } from "solid-js";
import { mount } from "@cavetto/sdk";
import { themes } from "@cavetto/sdk/tokens";
import { Button, ContextMenu } from "@cavetto/sdk/ui";

function ReadingSize() {
  const [points, setPoints] = createSignal(16);
  const [anchor, setAnchor] = createSignal<string>();
  return (
    <column width="full" height="full" padding={16} gap={16}
      background={themes.light.background} color={themes.light.foreground}>
      <row gap={10}>
        <Button id="font-toggle" label="切换字号" theme="light"
          description="按菜单键或右键可选择更多字号"
          onClick={() => setPoints(value => value === 20 ? 16 : 20)}
          onContextMenu={() => setAnchor("font-toggle")} />
        <Button id="font-more" label="更多字号" theme="light" variant="outline"
          expanded={anchor() === "font-more"} onClick={() => setAnchor("font-more")} />
      </row>
      <label id="reading-size" fontSize={points()}>山后升起了月亮。({points()})</label>
      <ContextMenu id="font-menu" anchorRef={anchor()} open={!!anchor()} theme="light"
        onOpenChange={open => { if (!open) setAnchor(undefined); }}
        items={[
          { id: "small", label: "紧凑 14", onSelect: () => setPoints(14) },
          { id: "normal", label: "常规 16", onSelect: () => setPoints(16) },
          { id: "large", label: "舒展 20", onSelect: () => setPoints(20) },
        ]} />
    </column>
  );
}

mount(ReadingSize);
~~~

1. 点击“切换字号”应从 16 变成 20。右键点击同一按钮应打开菜单并保持 20。按 Esc 返回该按钮。
2. 让“切换字号”保持焦点。使用系统菜单键或 Shift+F10 打开菜单，选择“紧凑 14”，正文随之缩小。快捷键能否送达取决于平台和浏览器。触屏设备可在支持时长按。
3. 点击“更多字号”并选择“常规 16”。菜单关闭后应返回“更多字号”。anchorRef 对应实际的触发按钮，所以不要在不同入口间共用一个固定锚点。

onContextMenu 仅适用于启用的普通按钮。它接收类型为 contextmenu 的事件，point 可提供窗口逻辑坐标。不要用它替代系统编辑菜单，也不要在触发按钮里嵌套输入框、可选文字或其他可聚焦控件。此示例要求开发宿主与 SDK 均支持按钮上下文事件。

## 打开本地订阅文件

在 cavetto.json 中把 permissions 设为 ["file.picker"]。替换 src/main.tsx 并重新构建。开启自动重载时，同一应用的新声明在构建和重载都成功后生效。关闭自动重载时需手动重载，变更应用 ID 时需重新启动。这个例子检查订阅文件的字符数和行数，不把原文写进界面、日志或存储。

~~~tsx
import { createSignal } from "solid-js";
import { mount, picker, type PickTextFailure } from "@cavetto/sdk";
import { themes } from "@cavetto/sdk/tokens";
import { Button } from "@cavetto/sdk/ui";

const feedback: Record<PickTextFailure, string> = {
  CANCELLED: "已取消，未读取文件。Selection cancelled.",
  DENIED: "未获授权，请检查权限后直接点击按钮。Check permission and click the button.",
  UNSUPPORTED_CAPABILITY: "系统文件选择器不可用。File picker unavailable.",
  BUSY: "请先完成上一次选择。Finish the current selection.",
  INVALID_ARGUMENT: "请选择订阅文件类型。Use the feed option.",
  INVALID_FILE: "请选择普通 XML、RSS 或 Atom 文件。Choose a regular feed file.",
  INVALID_ENCODING: "请使用 UTF-8 编码。Save the feed as UTF-8.",
  INVALID_CONTENT: "无法解析订阅源，请检查格式和文章数。Check the feed and article count.",
  TOO_LARGE: "文件超过 2 MiB。Choose a smaller feed.",
  TIMEOUT: "请求已过期，请重新选择。Selection expired. Try again.",
  IO_ERROR: "对话框关闭或读取失败，请重试。Dialog closed or read failed. Try again.",
};

function FeedCheck() {
  const [busy, setBusy] = createSignal(false);
  const [status, setStatus] = createSignal("Ready");
  const [details, setDetails] = createSignal("文件只用于统计，不会保存。");
  async function choose() {
    setBusy(true);
    setStatus("Choosing");
    setDetails("请在系统窗口中选择文件。");
    const result = await picker.pickText({ kind: "feed" });
    setBusy(false);
    if (!result.ok) {
      setStatus(result.code);
      setDetails(feedback[result.code]);
      return;
    }
    let characters = 0;
    for (const _character of result.text) characters++;
    const lines = result.text.split(/\r\n?|\n/).length;
    setStatus("Selected");
    setDetails(characters + " 个字符 · " + lines + " 行");
  }
  return (
    <column width="full" height="full" padding={20} gap={14}
      background={themes.light.background} color={themes.light.foreground}>
      <label fontSize={22}>订阅文件检查</label>
      <Button id="pick-feed" label="选择本地订阅文件" theme="light"
        loading={busy()} onClick={() => { void choose(); }} />
      <label id="pick-status">{status()}</label>
      <label id="pick-details">{details()}</label>
    </column>
  );
}

mount(FeedCheck);
~~~

可把以下内容按 UTF-8 保存成 example.atom，再在系统对话框中选中它。

~~~xml
<feed xmlns="http://www.w3.org/2005/Atom"><title>书架</title>
<entry><id>first</id><title>周记</title><content>新书到了。</content></entry></feed>
~~~

选择成功时，Promise 以 { ok: true, text } 完成。text 去掉开头的 UTF-8 BOM，保留换行。失败或取消时返回 { ok: false, code }，不包含原文。Linux 的明确取消操作返回 CANCELLED。有些系统门户把关闭窗口或 Esc 作为请求失败报告，这时会显示 IO_ERROR。切换应用代次、重新加载或退出会丢弃旧请求，不会给新应用发送结果。

此接口每次只读取用户选择的一份本地文件。扩展名必须是 .xml、.rss 或 .atom，包含 BOM 的原始大小上限为 2 MiB。内容需为宿主支持的 RSS 或 Atom，包含 1 至 64 篇正文非空的文章。每个标题最多 1024 个 Unicode 标量。宿主不会抓取链接，应用无法指定来源路径，也拿不到文件名、路径或长期读取权。请核对对话框中的应用身份。已经授权的应用可以使用选中的文本，只向信任的应用提供该文档。

请在用户直接激活按钮的 onClick 中立即发起调用，然后等待 Promise。不要先 await 其他操作。页面加载、计时器、委托冒泡、脚本回放和调试命令不能授予选择权限。一个窗口中只能有一个正在进行的请求。Web Preview 还要求同一浏览器会话的真实用户操作。旧宿主可能以 DENIED 或 UNSUPPORTED_CAPABILITY 拒绝。

### 在正式 Web 站点选择订阅文件

使用安全上下文打开站点。安装声明 `file.picker` 的签名应用。新安装和更新后的版本默认阻止订阅请求，试运行不开放选择器。`storage.app` 与此权限相互独立。

1. 关闭应用，进入 **Settings → Privacy & security → Feed requests**，在对应的应用行选择 **Check access** 或 **Refresh access**。
2. 核对应用 ID、版本及发布者指纹，选择 **Allow feed requests → Confirm access**。取消确认会保留原设置。
3. 打开应用，直接激活示例按钮。在站点的确认框中核对接收应用，选择 **Choose file…** 后在浏览器中选取 `example.atom`。每份文件都需要重新确认和选择。
4. 要阻止后续请求，关闭应用，回到同一设置页，再次选择 **Check access** 或 **Refresh access**，然后选择 **Block feed requests → Confirm block**。

站点在本地检查 UTF-8 编码及订阅格式。若站点提示不支持，请核对当前应用的安装记录、浏览器的用户激活支持和站点的正式 Worker 版本。

### 同一份源码在六端的选择边界

所有宿主复用相同的 file.picker 声明和 picker.pickText 数据契约。每个请求要求当前应用、当前代次和一次真实用户激活。取消、重载或失去授权后，宿主释放资源并阻止旧数据进入新实例。应用不处理操作系统路径、设备句柄、URI 或浏览器 File 对象。其他端的开发计划沿用同一套校验和结果类型。

| 使用环境 | 宿主如何获取这一次选择 | 当前验证范围 |
| --- | --- | --- |
| Linux 原生 | 通过桌面门户的 FileChooser 请求选择。系统窗口显示接收应用 ID。文件工作线程检查目录边界、普通文件、大小、编码和订阅格式，再核对授权。 | 已用 Rune 原生窗口、Xvfb、XTEST 和 GTK 门户验证键盘与鼠标、取消、无效文件、重载和无权限拒绝。其他门户和桌面组合仍待验证。 |
| Windows | 计划由宿主在窗口线程调用 IFileOpenDialog，再对所选文件执行一次受限读取，拒绝未获授权的重解析点。 | 独立应用尚未接入，待 Windows 原生窗口验收。 |
| macOS | 计划由宿主显示 NSOpenPanel，受沙盒限制时只在本次读取期间使用系统授予的访问范围。 | 独立应用尚未接入，待 macOS 沙盒验收。 |
| Android | 计划通过系统文件选择界面的 ACTION_OPEN_DOCUMENT 取得临时内容 URI，在后台对 ContentResolver 流执行限长读取。 | 尚未接入，待设备验收。 |
| iOS | 计划通过 UIDocumentPickerViewController 选择单一文档，按需协调读取并及时释放系统授予的访问范围。 | 尚未接入，待设备验收。 |
| Web Preview | 预览页校验可信激活，提示接收应用，确认后打开浏览器文件选择器。本机开发桥校验内容和授权，再向当前 Worker 交付结果。 | 已用 Chromium 和 WASI 验证授权、取消、受控文件选择、异常与重载。自动化通过浏览器文件选择接口提供测试内容。 |
| Web 正式产品 | 签名应用经用户授权后可发起请求。站点确认接收方、读取文件并在本地解析，交付前再次核对安装版本与权限。 | 已完成源码接线及静态复核，正式站点的浏览器交互待验证。 |

宿主未接入时请处理 UNSUPPORTED_CAPABILITY 或 DENIED。不要请求更广泛的文件系统权限作为替代。键盘操作和可访问名称的检查不代表已完成读屏器或真机验收。

## 粘贴与复制纯文本

在独立工程的 cavetto.json 中设置 `"permissions": ["clipboard"]`，把下面的示例放到 src/main.tsx。按[签名与安装独立应用](#签名与安装独立应用)安装发布版。在 Linux 桌面首次打开后关闭应用，选择 **Apps → Manage packages → Manage → Clipboard → Allow clipboard**。在其他应用中复制一段普通文本，再打开此应用并点击 **Paste note**。点击代码块的 **Copy** 可以把当前便笺写回系统剪贴板。展开该次操作的 **Details** 可查看 SDK 返回的 UTF-8 字节数或错误码。

~~~tsx
import { createMemo, createSignal, Show } from "solid-js";
import { clipboard, mount, type ClipboardResult } from "@cavetto/sdk";
import { Button, Card, CodeBlock, Label, Trace } from "@cavetto/sdk/ui";
import { themes } from "@cavetto/sdk/tokens";

function Note() {
  const [note, setNote] = createSignal("Draft note");
  const [pasteStatus, setPasteStatus] = createSignal<string>();
  const [copyReceipt, setCopyReceipt] = createSignal<ClipboardResult<{ readonly bytes: number }>>();
  const copySteps = createMemo(() => {
    const result = copyReceipt();
    if (!result) return [];
    return [{
      id: "copy",
      name: "Copy note",
      status: result.ok ? "Succeeded" : "Failed",
      details: result.ok ? `${result.bytes} UTF-8 bytes written` : result.code,
    }];
  });

  function paste() {
    const result = clipboard.readText();
    if (result.ok) setNote(result.text);
    setPasteStatus(result.ok ? "Paste complete" : result.code === "DENIED" ? "Paste denied" : result.code);
  }
  function copy(text: string) {
    const result = clipboard.writeText(text);
    setCopyReceipt(result);
    return result;
  }

  return (
    <column width="full" height="full" padding={20} gap={12}
      background={themes.dark.background} color={themes.dark.foreground}>
      <Card theme="dark" title="Quick note" description="The note lasts until you close this window.">
        <Button id="paste-note" theme="dark" label="Paste note" onClick={paste} />
        <Show when={pasteStatus()}>
          <Label id="transfer-status">{pasteStatus()}</Label>
        </Show>
        <CodeBlock id="note" code={note()} onCopy={copy} />
        <Show when={copyReceipt()}>
          <Trace id="clipboard-receipt" spans={copySteps()} />
        </Show>
      </Card>
    </column>
  );
}

mount(Note);
~~~

`clipboard.readText()` 成功返回 `{ ok: true, text }`，保留空白与换行。`clipboard.writeText(text)` 成功返回 `{ ok: true, bytes }`，按 UTF-8 计数。仅在用户主动发起复制或粘贴时调用。授权后应用运行期间可读写其他应用复制的文本。关闭应用并选择 **Clipboard → Block clipboard** 可同时撤销读写权限，之后可重新授权。X11 中退出拥有剪贴板的应用可能清空文本，具体取决于桌面剪贴板管理器。

失败返回 `{ ok: false, code }`。未获授权返回 `DENIED`，系统剪贴板忙或没有文本返回 `UNAVAILABLE`，传入非字符串、空字符 U+0000 或不完整的代理对返回 `INVALID_ARGUMENT`。此接口只支持已确认安装的 Linux 桌面应用。缺少宿主支持时返回 `UNSUPPORTED_CAPABILITY`。

## 发送 Linux 桌面通知

在独立工程的 cavetto.json 中设置 `"permissions": ["notifications"]`，用下面的示例替换 src/main.tsx。按[签名与安装独立应用](#签名与安装独立应用)安装发布版。首次打开后关闭应用，在 **Apps → Manage packages → Manage → Notifications** 中选择 **Allow notifications**，再打开应用并点击 **Send reminder**。要撤权，请关闭应用并在同一位置选择 **Block notifications**。取消确认不会改变权限。

~~~tsx
import { createSignal } from "solid-js";
import { mount, notifications } from "@cavetto/sdk";
import { Button, Card, Label } from "@cavetto/sdk/ui";
import { themes } from "@cavetto/sdk/tokens";

function StretchBreak() {
  const [status, setStatus] = createSignal("Ready");
  function remind() {
    const result = notifications.send({
      title: "Stretch break",
      body: "Stand up and stretch your shoulders.",
    });
    setStatus(result.ok ? "Reminder accepted" :
      result.code === "DENIED" ? "Access denied" : result.code);
  }
  return (
    <column width="full" height="full" padding={20} gap={12}
      background={themes.dark.background} color={themes.dark.foreground}>
      <Card theme="dark" title="Stretch break" description="Take a moment to move.">
        <Button id="send-reminder" theme="dark" label="Send reminder" onClick={remind} />
        <Label id="reminder-status">{status()}</Label>
      </Card>
    </column>
  );
}

mount(StretchBreak);
~~~

`notifications.send` 同步提交纯文本。标题必填且不能全为空白，标题和可选正文的 UTF-8 上限分别是 256 和 4096 字节。系统服务接受时返回 `{ ok: true, id }`。桌面可能根据免打扰设置隐藏通知，也可能在锁屏上显示文字，请勿包含敏感信息。每个应用网关每秒最多尝试一次。

失败时读取 `code`。参数非法返回 `INVALID_ARGUMENT`，权限不足或尚处首次试运行时返回 `DENIED`，服务缺失返回 `UNSUPPORTED_CAPABILITY`，频率过高返回 `RATE_LIMITED`。`UNCONFIRMED` 表示未收到确认，通知可能已经送达，请勿自动重试。开发工程、Web Preview 和其他端尚不支持发送。运行时控制权限不会授予应用通知权限。

## 产物边界

- 调试构建写入 dist/app.debug.js、同名 .map 与 .manifest.json。源码映射包含源码，供本地调试使用。
- 默认发布构建执行类型检查，生成 dist/app.js 与 dist/app.js.manifest.json。清单带应用 ID、版本、名称、声明权限、内容摘要和模块信息。此时尚未签名。后续发布工具只应接收发布文件和对应清单。
- SDK 压缩包是开发依赖。应用分发包需另行通过发布工具签名并由安装端验证。切勿对外分享调试包、整个项目目录或 .cavetto 下的运行信息。

写入构建产物失败时，编译器会尝试恢复上一次构建的文件。若系统仍拒绝恢复，终端将提示恢复目录。先关闭占用文件的程序，检查磁盘空间和权限，保留目录内以 `before-` 开头的旧文件，重新构建并校验清单。切勿发布残缺的目录。

## 签名与安装独立应用

这里的 `package` 和 `registry` 命令适用于从 SDK 工程单独发布的应用。它们与 Foundation 整组应用的签名方式、授权边界和安装目录彼此独立。

以下步骤是一套 Linux 本机一次性测试。测试固定使用同一项目的版本 1，需要配套版本的 CLI、另行安装的 `cavetto` 桌面命令、Python 3 与 GNU/Linux 常用工具。按 SDK 快速开始执行 `init` 创建应用，可使用自己的应用 ID，以下沿用笔记示例和版本 1。在应用项目目录完成 `npm install`，再把 `CAVETTO_DEV_HOME` 设置为解压后的开发工具目录。所有命令都在同一终端执行，任一步失败即停止。测试使用一次性密钥，发布者、分发服务与使用者的文件分别放在私有临时目录。签名前先正常结束正在使用的开发宿主，以免并发写入。全部验证完成后，再正常结束本机服务。

~~~sh
umask 077
cli="$CAVETTO_DEV_HOME/bin/cavetto-dev"
lab="$(mktemp -d)"
mkdir "$lab/publisher" "$lab/operator" "$lab/reader"
secret="$lab/publisher/notes.pk8"
pub="$lab/publisher/notes.pub"
id="$(node -p 'require("./cavetto.json").id')"
npm run typecheck
npm run build
"$cli" package keygen --secret "$secret" --public "$pub"
"$cli" package pack --dist dist --secret "$secret" --out "$lab/publisher/v1.cavetto"
"$cli" package verify --package "$lab/publisher/v1.cavetto" --public "$pub"
~~~

`package pack` 只读取 release 构建的 `app.js` 和 `app.js.manifest.json`。签名覆盖应用身份、声明、原始清单和 JS。校验、打包和安装都不会执行应用。私钥只用于发布者本地签名，请保留同一密钥以便更新，勿提交、上传或放在应用工程内。生成密钥和写包都会拒绝覆盖已有文件。

使用者和服务管理员都应独立取得 32 字节 Ed25519 公钥，并通过可信渠道核对指纹。以下本机实验通过独立文件传递公钥，`sha256sum` 的两项结果都应与 `keygen` 输出的 `publisher` 相同。不一致时停止，不要安装。

~~~sh
install -m 600 "$pub" "$lab/operator/trusted.pub"
install -m 600 "$pub" "$lab/reader/trusted.pub"
trusted="$lab/reader/trusted.pub"
sha256sum "$lab/operator/trusted.pub" "$trusted"
"$cli" package install --package "$lab/publisher/v1.cavetto" --public "$trusted" --data-dir "$lab/local"
"$cli" package status --id "$id" --data-dir "$lab/local"
~~~

离线安装到此即可。首次安装或更换版本后，`needs_confirmation` 为 `true`，表示已选版，仍需宿主启动并确认首帧。后续示例使用另一个用户目录演练分发。省略 `--data-dir` 时，Linux 使用绝对路径 `$XDG_DATA_HOME/cavetto`，未设置或使用相对路径时回到 `$HOME/.local/share/cavetto`。开发项目的调试数据独立保存。

### 在正式 Web 站点回退已更新的应用

例如，已安装的第 1 版成功更新到第 2 版后，要换回第 1 版，请使用原来的站点和浏览器配置。

1. 关闭这个应用，进入 **Apps → Manage packages**。在对应应用行选择 **Return to v1**。只有已启用、已保存上次确认版本的应用才有这个入口。旧安装记录如果没有保存该版本，站点不会从闲置的安装包猜测。
2. 核对应用 ID、发布者指纹、当前版本、目标版本、目标包摘要和权限清单。选择 **Cancel** 可保留现状。再次选择 **Return to v1** 才切换版本。
3. 核对应用列表中的版本。站点保留第 2 版最后保存的私有数据，旧版应用可能无法识别新格式。回退后所有权限关闭。确认数据兼容后，可在 **Settings → Privacy & security** 中分别检查 **Private storage** 和 **Feed requests**，按需重新授权。

每次成功升级只保留上一个确认版本。回退一次后，想再用第 2 版，需要重新选择原签名包和独立取得的公钥。站点保留历史最高选中版本，即使一次试运行失败，也不能用更低版本的安装包绕过版本检查。

如果站点无法核实两个版本，请重新打开管理器检查当前版本。提示无法确认回退时，先核对实际安装版本和浏览器可用存储空间。若试运行中断，重新打开站点会恢复最近确认的版本。无需为此卸载应用或清除站点数据。

## 本机受控分发服务

`registry` 只面向本机测试。服务仅接受数字回环地址上的 HTTP/1.1，不提供公网 TLS，请勿通过端口转发或隧道对外暴露。发布令牌只允许上传，读取令牌只允许列举和下载。两者必须不同，Unix 下令牌文件应只授予所有者读写权限。每个允许的应用都要提供一个 `--trust 应用ID=公钥路径`。一个服务可重复指定多个不同 ID。

~~~sh
writer="$lab/publisher/upload.token"
reader="$lab/reader/read.token"
"$cli" registry token --out "$writer"
"$cli" registry token --out "$reader"
"$cli" registry serve --listen 127.0.0.1:0 --root "$lab/operator/releases" \
  --trust "$id=$lab/operator/trusted.pub" --publish-token-file "$writer" \
  --read-token-file "$reader" --ready-file "$lab/ready.json" &
server_pid=$!
~~~

等终端显示 `registry listening` 再继续。随机端口记录在 `ready.json` 中，该文件不含令牌。服务默认前台运行，示例中的 `&` 允许继续使用同一终端。

~~~sh
url="$(python3 -c 'import json,sys; print(json.load(sys.stdin)["url"])' < "$lab/ready.json")"
profile="$lab/reader/profile"
"$cli" registry publish --url "$url" --token-file "$writer" \
  --package "$lab/publisher/v1.cavetto" --public "$pub"
"$cli" registry list --url "$url" --token-file "$reader"
"$cli" registry download --url "$url" --token-file "$reader" \
  --id "$id" --version 1 --public "$trusted" --out "$lab/reader/v1.cavetto"
"$cli" registry install --url "$url" --token-file "$reader" \
  --id "$id" --version 1 --public "$trusted" --data-dir "$profile"
"$cli" package list --data-dir "$profile"
kill -TERM "$server_pid"
wait "$server_pid"
~~~

`registry list` 中的 `verified: false` 表示客户端仅收到了目录信息。下载与安装各自独立获取并验证指定应用和版本，安装无需先执行下载命令。客户端禁用代理与重定向。下载不会覆盖旧文件，网络或校验失败时不会打开用户的安装状态。安装成功后可停止服务，后续启动使用本机固定的公钥重新验签。

响应中断时，命令以状态码 1 退出，标准输出为空。自动化工具可读取标准错误中 `cavetto-dev error: ` 后的代码。以下情形都需要显式重试。

| 诊断代码 | 操作 |
|---|---|
| `REGISTRY_CATALOG_INTERRUPTED` | 重新执行 `registry list`，确认完整目录中的应用和版本。 |
| `REGISTRY_DOWNLOAD_INTERRUPTED` | `download` 或 `install` 未取得完整包。保留独立公钥，用原应用 ID 和版本重试。此次操作没有写入目标文件或打开安装目录。 |
| `REGISTRY_PUBLISH_UNCONFIRMED` | 服务可能已经保存该版本。用同一份已签名文件重新发布，核对返回的 `digest`。已有版本只接受内容相同的重试。 |

连接失败、服务明确拒绝、格式错误和验签失败另有诊断。先核对服务地址、访问权限或签名，避免盲目重试。

在装有 Cavetto 桌面程序的 Linux 上运行 `cavetto --app "$id" --data-dir "$profile"`。输入笔记，点击 Save，待提示已保存后正常关窗。用同一命令重新打开，已安装的第 1 版应显示上次内容。请在更新前完成这次保存、关窗、重开和数据核对，显示正常后再继续后面的更新步骤。关窗后运行 `"$cli" package status --id "$id" --data-dir "$profile"`，首帧确认成功时 `needs_confirmation` 为 `false`。使用默认目录时，安装和启动两边都省略 `--data-dir`。

### 在 Linux 窗口里发现应用和更新

本节是可选的 Linux 桌面窗口入口，与上文的命令行流程分开。为同一台电脑上的受控测试提供临时只读入口。先按上面的步骤发布第 1 版并正常停止服务，保留原来的服务目录、公钥与操作令牌。服务管理员在有权限的终端执行以下命令。

~~~sh
access="$lab/reader/desktop.access"
"$cli" registry serve --listen 127.0.0.1:0 --root "$lab/operator/releases" \
  --trust "$id=$lab/operator/trusted.pub" --publish-token-file "$writer" \
  --read-token-file "$reader" --ready-file "$lab/ready.json" \
  --desktop-access "$access"
~~~

`--desktop-access` 可选。请指定服务数据目录之外、尚不存在的路径。文件包含本次进程的回环地址和独立的临时只读凭据。持有者在本次服务结束前可以列举和下载所有已发布版本，不能上传。请只交给获准使用该服务的同机账户，使用受控方式保存为接收者拥有的普通私有文件，Unix 权限为 `0600`，不得链接。不要把访问文件放进 SDK 项目、公开目录、日志、截图或版本控制。公开的 `ready.json` 只用于就绪通知。

普通用户从桌面程序进入 **Apps → Manage packages → Browse registry**。选择访问文件后先和管理员核对窗口显示的数字回环地址，按 **Connect** 才读取目录。选择版本，另行取得并选择发布者公钥。**Download and verify** 在本机核查签名、应用 ID、版本、摘要、名称、发布者和能力声明。下载成功后仍需独立核对完整公钥指纹，再确认安装或更新。已安装应用的更新和回退遵循相同的发布者、版本与权限限制。更新前请关闭该应用。

完成验证后按 Ctrl+C 停止服务，避免前台进程继续运行，进程退出后访问凭据失效。正常退出只清理本次发布且目录、文件身份和内容都保持不变的就绪文件与访问文件。即使内容相同，其他进程换入的文件也会保留。服务重启后需重新取得访问文件。若遇中断或地址变更，返回应用列表，重新选择文件、核对地址和版本。桌面不会保存该凭据，也不会自动连接或更新。

### 恢复损坏的已安装包

如果已经正常启动过的应用提示安装包损坏或丢失，请关闭这个应用，取回当前选中版本的原始签名包，并独立核对发布者公钥。以下命令适用于仍选中上文第 1 版的读者配置。

~~~sh
"$cli" package repair --package "$lab/reader/v1.cavetto" --public "$trusted" --data-dir "$profile"
"$cli" package status --id "$id" --data-dir "$profile"
~~~

修复只恢复与已选摘要完全相同的文件，保留用户数据、停用状态、回退选择和最高版本记录。修复不接受其他版本、重新构建的不同内容或不同的发布者。安装记录缺失、损坏或有重定向时请保留原目录，从可信备份恢复。不要手动改写安装记录。

## 更新与卸载

请使用配套版本的桌面程序和 CLI。同一用户目录下的不同独立应用可同时运行。更改某个应用前，先关闭该应用的窗口。选版和首次启动确认期间，若提示安装目录占用，等当前操作完成再重试。

下列升级沿用上文第 1 版的发布者密钥、服务目录和读者配置。先正常关窗，再手动把应用项目 `cavetto.json` 的 `version` 改为 2，随后重新构建，用原私钥出包，并用原公钥校验新包。

~~~sh
npm run build
"$cli" package pack --dist dist --secret "$secret" --out "$lab/publisher/v2.cavetto"
"$cli" package verify --package "$lab/publisher/v2.cavetto" --public "$pub"
~~~

确认第 1 版的服务已经停止，再用原服务目录、独立公钥、令牌和就绪文件路径重启服务。

~~~sh
"$cli" registry serve --listen 127.0.0.1:0 --root "$lab/operator/releases" \
  --trust "$id=$lab/operator/trusted.pub" --publish-token-file "$writer" \
  --read-token-file "$reader" --ready-file "$lab/ready.json" &
server_pid=$!
~~~

等待终端显示 `registry listening` 后再继续。重启后端口可能变化，请读取新地址后发布并安装。

~~~sh
url="$(python3 -c 'import json,sys; print(json.load(sys.stdin)["url"])' < "$lab/ready.json")"
"$cli" registry publish --url "$url" --token-file "$writer" \
  --package "$lab/publisher/v2.cavetto" --public "$pub"
"$cli" registry install --url "$url" --token-file "$reader" \
  --id "$id" --version 2 --public "$trusted" --data-dir "$profile"
kill -TERM "$server_pid"
wait "$server_pid"
~~~

使用方保留同一 `--data-dir "$profile"`。安装后用 `cavetto --app "$id" --data-dir "$profile"` 打开，内容应仍是第 1 版保存的笔记。正常关窗后查询状态如下，首帧确认成功时 `needs_confirmation` 为 `false`。

~~~sh
"$cli" package status --id "$id" --data-dir "$profile"
~~~

下列独立操作都要附加 `--id "$id" --data-dir "$profile"`。

| 命令 | 行为 |
| --- | --- |
| `package status` | 查询当前版本、历史最高版本、可回退版本和确认状态 |
| `package disable` / `package enable` | 禁止或允许后续启动，保留数据 |
| `package rollback` | 恢复上一个兼容版本，保留最近已确认的数据 |
| `package uninstall --level retain` | 卸载并保留可供同发布者重装的数据，省略级别时采用此行为 |
| `package uninstall --level delete-app-data` | 卸载并永久删除该应用的私有数据，保留 Cavetto Home |
| `package purge` | 永久清除先前卸载时保留的数据，无需重装或找回公钥文件，仅适用于已卸载且保留数据的应用 |

卸载后仍保留发布者和历史最高版本记录，防止更换签名者接管数据或降级安装。相同版本必须使用原始签名包。

先关闭应用窗口，再对已选中的第 2 版执行保留卸载并查询状态。卸载后 `package status` 应显示 `installed` 为 `false`，`sandbox_retained` 为 `true`，以实际输出为准。

~~~sh
"$cli" package uninstall --level retain --id "$id" --data-dir "$profile"
"$cli" package status --id "$id" --data-dir "$profile"
"$cli" package install --package "$lab/publisher/v2.cavetto" --public "$trusted" --data-dir "$profile"
cavetto --app "$id" --data-dir "$profile"
~~~

重装使用同一份已签名包，随后打开应用查看首帧。窗口内应显示更新前保存的笔记内容，据此确认私有数据仍被保留。再次关窗后重复保留卸载，数据继续保留。

~~~sh
"$cli" package uninstall --level retain --id "$id" --data-dir "$profile"
~~~

不需要保留数据时，才可选地改用 `package uninstall --level delete-app-data`，该操作永久删除私有数据，无法撤销。

## 从 Cavetto 仓库生成 SDK

仅维护者需要以下步骤。在已检出的仓库根目录执行，将生成 cavetto-sdk-0.1.0.tgz。npm run test:app-sdk 会在临时目录重新打包、安装、编译并检查生成应用的 Scene 事件与模拟存储。真实原生窗口、浏览器和安装验证需要单独执行。

~~~sh
npm ci
npm pack --workspace=@cavetto/sdk
npm run test:app-sdk
~~~

### Linux 外部应用验收

在仓库根目录运行以下命令。需要已解压的 Linux 开发工具、Python 3 与 Pillow、Xvfb、xvfb-run、xauth、xfwm4、dbus-run-session、xdotool、xclip、xprop、ImageMagick 的 import 命令和中文字体。加上 --ime 时还需要带 XIM 和拼音的 Fcitx5，以及 fcitx5-remote。

~~~sh
python3 tools/e2e/run-native-project.py \
  --sdk "$PWD/cavetto-sdk-0.1.0.tgz" --dev-home "$CAVETTO_DEV_HOME" \
  --out "$(mktemp -d)/native" --ime
~~~

验收程序从压缩包创建临时应用，在隔离的 X11 桌面打开 Rune 窗口。它通过 XTEST 驱动键鼠，使用 CLI 观察实际状态。先验证剪贴板、中文组合输入、保存、错误构建、重新加载和源码定位，再滚动多行笔记，选中并复制首尾两行，在 1.5 倍缩放下重启、调整窗口并重新保存。随后从本说明直接提取草稿示例，检查只读复制、菜单键盘选择、模态焦点和显式确认。程序将事件摘要和窗口截图留在指定的新目录中。

省略 --ime 会跳过输入法检查。程序还会采样笔记框的占位文字和正文像素，记录与背景的对比度。单处采样无法代表全部主题和控件。虚拟显示与软件渲染的验证范围不含物理显示器、硬件 GPU 或 Wayland。

### 同一应用在 Linux 和 Web Preview 的验收

安装 Python 的 Playwright 包和 Chromium。在仓库根目录运行以下命令。程序从压缩包读取示例代码，先用 XTEST 操作独立的 X11 桌面，再在独立的 Chromium 上下文操作同一份应用。摘录检查会在临时浏览器里对本地预览站点授予剪贴板权限，写入测试文本并核对实际的复制粘贴结果。应用本身只处理文本输入。

~~~sh
(
  set -eu
  for example in sources calendar excerpts context
  do
    python3 "tools/e2e/run-project-$example.py" \
      --sdk "$PWD/cavetto-sdk-0.1.0.tgz" --dev-home "$CAVETTO_DEV_HOME" \
      --executable "$(command -v chromium)" --out "$(mktemp -d)/$example"
  done
)
~~~

核对每个输出目录的 summary.json 和对应截图。每项通过时应有 same-project-passed 事件，记录源码和调试包的 SHA-256。四个场景分别检查阅读偏好的组件定位与重新挂载、日期选择和柱形图像素、摘录翻页和焦点恢复、主操作与菜单请求的隔离。
