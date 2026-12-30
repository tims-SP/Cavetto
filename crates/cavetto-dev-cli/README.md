# cavetto-dev-cli

> 架构定位：`L5` · `DOM-IFC` · `CMP-CLI-MCP-SDK` · **cavetto-dev 开发者与 Agent 命令行控制端**

本文件是该单元的就近说明；全局分层、依赖方向与合规状态以 [../../docs/ARCHITECTURE_MAP.zh-CN.md](../../docs/ARCHITECTURE_MAP.zh-CN.md) 和 [../../docs/architecture-policy.json](../../docs/architecture-policy.json) 为准，行为契约与功能状态以产品目录/所属契约为准，项目方向见 [AGENTS.md](../../AGENTS.md)。

## 职责
- 使用 Core 的签名包和安装接口管理独立 SDK 应用，用仅限回环的服务进行受控分发。
- 提供 `cavetto-dev` 命令行：通过统一 Runtime 协议（`/runtime/v1/rpc`）执行会话、检查、调试、录制回放与证据查询等开发者/Agent 操作。

## 非职责与边界
- 不包含第二套调试或控制引擎；不实现业务应用。
- 遵守分层单向依赖与 I1–I7；任何新增越界必须先登记、关联清理 Issue 并受校验器约束，不得静默放宽。

## 内部组成
- `src/`：CLI 参数解析、协议客户端与子命令。

## 选择与诊断目标

在工程目录运行 `cavetto-dev targets`，用 `cavetto-dev --target <pid> doctor` 核对 `target.backend`、`execution_mode`、脚本引擎、会话和浏览器连接。选择失败或断开时查 `connection_error`。本地 `display` 与 `wayland_display` 只反映命令行进程的环境。检查实际绘制路径用 `cavetto-dev --target <pid> render stats`，图形验收仍需核对窗口或浏览器画面。

普通命令输出一份结果，执行成功返回 0，客户端或写入错误返回 1，收到明确失败回执返回 2。管道下游提前关闭时保留操作的退出码。使用 `mcp-stdio` 时，客户端关闭结果管道后中继在发现写入中断时停止读取请求。

## 等待 SDK 工程保存结果

`watch` 用只读权限查询当前会话的 `app.status`，无需控制租约。先读当前结果并保存 `data.cursor`，再编辑源码。用同一目标的游标等待更新。

```sh
cursor=$(cavetto-dev --ready-file "$ready" watch | jq -er '.data.cursor')
# 在这里保存工程变更
cavetto-dev --ready-file "$ready" watch --after "$cursor" --timeout-ms 30000
```

直接读取成功时退出码为 0，即使上次保存失败。传入 `--after` 时只报告该会话中较新的最新结果，可能跳过中间保存。重载成功返回 0。新结果为 `WATCH_BUILD_FAILED` 或 `WATCH_RELOAD_FAILED` 时返回 2，仍从标准输出的 JSON 读取 `data.cursor` 和 `data.active_code_revision`。检查 SDK 终端诊断，修复后用新游标继续等待。并发编辑时须核对实际版本与控件状态。

用 [Linux 调试窗口和 Web Preview 的版本检查](../../packages/cavetto-sdk/README.md#连接本地开发工具)时，`watch --after "$cursor" --expect-revision "$revision"` 还会核对当前画面。版本不符或画面未确认时，命令以退出码 2 返回 `WATCH_REVISION_MISMATCH` 或 `WATCH_FRAME_UNCONFIRMED`。Web Preview 未连接浏览器时返回 `WATCH_BROWSER_UNAVAILABLE`。Linux 须使用能报告 `telemetry.project_frame.source` 为 `linux` 的 SDK 调试宿主。可先用 `app status` 检查，无需重复保存。

超时默认 30000 毫秒，允许 1 至 120000 毫秒。`WATCH_TIMEOUT` 可用原游标重试。`WATCH_STALE_CURSOR` 表示目标会话已变或序号回退，需重新确认目标并读取游标。`WATCH_UNAVAILABLE` 和 `WATCH_DISCONNECTED` 分别表示反馈不可用和监听器断开，检查 SDK 启动参数和进程状态。

### 核对操作结果

在 [SDK 的 Linux 调试窗口或 Web Preview](../../packages/cavetto-sdk/README.md#连接本地开发工具) 中给 `act <目标 ID>` 同时传入 `--expect-revision`、`--expect-id`、`--expect-text`，可核对同一会话、构建和代次里的操作结果。结果控件可以在操作后才出现。CLI 检查新场景、新帧和唯一控件的完整名称或字符串值，并向 Evidence Store 查询对应的 `host.input.dispatched`。成功时 `data.verification` 含操作前后的画面和 `verified: true`。省略这三个参数时只请求一次 `host.input`。输入文字时，`act --action type` 和 `act --action input` 会原样传递 `--value`，包括 `42`、`true` 和 `null`。

- `ACT_FRAME_MISMATCH` 或 `ACT_ALREADY_MATCHED` 表示尚未派发。检查当前构建、画面或选择会改变的结果控件。
- `ACT_DISPATCH_UNCONFIRMED`、`ACT_RESULT_UNCONFIRMED` 或 `ACT_RESULT_MISMATCH` 保留 `data.receipt`，分别表示派发证据不符、等待未获确认或最终画面与预期不符。用 `trace --op`、`query` 和 `app status` 查证。
- `ACT_RECEIPT_MISSING` 或 `ACT_RESULT_UNKNOWN` 表示缺少回执或通信中断。若输入请求发出后连接中断，用顶层 `operationId` 执行 `trace --op "$operationId" --event host.input.dispatched`。没有查到记录时仍需检查业务状态，避免重复执行。前后检查是独立读取，不能阻止并发编辑。

## 结束一次测试尝试

从 `test start` 的 JSON 回执保存 `data.run.run_id` 和 `data.attempt.attempt_id`。执行 `test attempt <run-id>` 重试时，保存新回执的 `data.attempt.attempt_id`，并把该 ID 一直传给本次尝试的 `step-begin`、`finish` 和 `abort`。迟到的工作应使用它原有的 ID。

```sh
cavetto-dev --ready-file "$ready" test finish "$run_id" "$attempt_id" --status passed
```

报告失败时使用 `--status failed`。CLI 将给定 ID 作为 `attemptId` 发送，省略时不发送该字段。配套 Runtime 会拒绝旧 ID，并在中止后重试时拒绝没有 ID 的结束请求。遇到拒绝时，保留 JSON 回执和退出码 2。用 `test inspect` 检查当前尝试，避免把旧结果提交给新尝试。

中止尝试时执行 `cavetto-dev --ready-file "$ready" test abort "$run_id" "$attempt_id"`。仅首次尝试可以省略 ID，此时 CLI 先读取并固定首轮 ID。重试后省略 ID 会报 `TEST_ATTEMPT_REQUIRED` 并以退出码 1 结束，旧 ID 则由 Runtime 拒绝并返回退出码 2。

## 签名与安装独立应用

签名、打包与离线安装步骤见 [SDK 的签名与安装独立应用](../../packages/cavetto-sdk/README.md#签名与安装独立应用)。适用对象与授权边界见 [独立应用](../../docs/product/features/FTR-ECO-005-independent-apps.md)。随系统分组的 Shell、Reader 更新见 [Foundation 整组签名与试用](#foundation-整组签名与试用)。

### 查看、停用与恢复独立应用的权限

关闭要管理的应用，确认它已启用并完成首次启动。使用与桌面一致的用户数据目录。先读取指定安装的状态，核对 `data.review.app` 中的 ID、发布者、版本和声明，再看 `data.review.state` 和可选操作 `data.review.change`。取消时直接退出。

```sh
cavetto-dev package access --id org.example.notes --capability storage.app
cavetto-dev package access --id org.example.notes --capability storage.app --block "$review_id"
cavetto-dev package access --id org.example.notes --capability storage.app --restore "$blocked_review_id"
```

阻止前将第一次返回的 `data.review.review_id` 作为 `review_id`。恢复前核对阻止后的最新状态，用新返回的标识作为 `blocked_review_id`。应用或决定已更改时重新查看。自定义目录时每条命令都追加相同的 `--data-dir`。

`storage.app` 控制该应用私有存储的读写，阻止后保留原数据。对声明了 `file.picker` 的应用可按同样步骤管理订阅文件请求。恢复为 `not_requested` 后仍须在每次操作时手动选文件。该状态不保证系统对话框可用。未接入提供方时 `change` 为空。此处的 `permission_target` 是 `installed_app`，不会修改开发会话或其他应用的权限。

使用 `cavetto-dev package access --id org.example.notes --capability storage.app --history` 查询[本次安装的权限记录](../../docs/specs/evidence-replay-and-testing.md#安装级权限记录)。只有请求、没有结果时重新读取当前状态。若历史记录不可用，恢复操作会在写入授权前停止。阻止操作仍会尝试生效，并报告缺失的记录。遇到错误时先查看最新状态，避免重复提交。

## 本机受控分发服务

令牌、发布、下载与服务生命周期步骤见 [SDK 的本机受控分发服务](../../packages/cavetto-sdk/README.md#本机受控分发服务)。

### 在 Linux 窗口里发现应用和更新

操作见 [在 Linux 窗口里发现应用和更新](../../packages/cavetto-sdk/README.md#在-linux-窗口里发现应用和更新)。

### 恢复损坏的已安装包

操作见 [恢复损坏的已安装包](../../packages/cavetto-sdk/README.md#恢复损坏的已安装包)。

### 服务接口和维护

| 请求 | 令牌 | 成功响应 |
| --- | --- | --- |
| `GET /v1/apps` | 读取 | JSON 的 `applications` 数组列出各版本 |
| `GET /v1/apps/{id}/{version}` | 读取 | 已重新验签的完整二进制包 |
| `POST /v1/apps/{id}/{version}` | 发布 | 201 和签名包的 SHA-256 `digest`，相同内容重试返回 200 |

使用 `Authorization: Bearer <token>` 请求头，上传体为 `application/octet-stream`，必须提供准确的 `Content-Length`。服务端验证签名、应用 ID 和版本后原子发布。相同版本的不同内容返回 409，签名或身份错误返回 422，未登记的发布目标返回 403。上限为每个包 32 MiB 加 64 字节签名、全部包 512 MiB、256 个版本、4 个并发连接、每次请求 30 秒。上传响应丢失后，用原包重试即可。

同一服务目录只允许一个进程使用。停止前台服务用 Ctrl+C，后台服务可用 SIGTERM。正常退出会清理本次就绪文件。重新启动需保留服务目录和各应用独立公钥，重新执行 `registry serve` 并读取新的 URL。服务启动时会重验全部已发布文件。损坏、缺少公钥或公钥不符时启动失败，请从可信备份恢复对应原始签名包和公钥。异常退出或清理期间出现并发写入时，可能留下就绪文件、访问文件或同目录下的 `.cavetto-retire-` 临时目录。请保持这些文件私有，核实原服务已经停止后，用新文件名重新启动。确定文件归属之前不要覆盖或删除。服务不提供公网 TLS、多租户账户、令牌在线轮换或远程部署能力，请勿通过端口转发对外开放。

## 更新与卸载

更新、回退与卸载步骤见 [SDK 的更新与卸载](../../packages/cavetto-sdk/README.md#更新与卸载)。安装后的试用、失败恢复和显式回退规则见 [Core 的签名应用契约](../cavetto-core/README.md#signed-sdk-applications)。

## Foundation 整组签名与试用

`cavetto-dev release` 供本地维护者在开发宿主中验证 [Foundation 签名更新](../../docs/product/features/FTR-ECO-004-signed-install.md)。一套发布包包含 `shell`、`feed-reader`、`staging-board`、`file-manager`、`home`、`images`、`books`、`video`，也可包含 `shell-deck` 皮肤。它使用共同版本和一次首帧确认。独立应用走[单独签名与安装流程](#签名与安装独立应用)。

在仓库根目录完成 `npm run build -- --all` 并准备好开发工具后，用下列命令生成一次性测试密钥、构建包并在隔离目录中暂存。实际接收方应独立取得公钥并确认其指纹。

~~~sh
umask 077
cli="$CAVETTO_DEV_HOME/bin/cavetto-dev"
group="$(mktemp -d)"
"$cli" release keygen --public "$group/foundation.pub" --secret "$group/foundation.pk8"
"$cli" release pack --dist dist --version 1 --secret "$group/foundation.pk8" --out "$group/foundation.cavetto"
"$cli" release stage --installation "$group/store" --package "$group/foundation.cavetto" --public "$group/foundation.pub"
"$cli" release status --installation "$group/store"
~~~

此时应有 `pending` 记录，尚无 `active`。运行 `"$CAVETTO_DEV_HOME/bin/cavetto-dev-host" --framework foundation --profile release --feed apps/foundation/welcome.xml --installation "$group/store" --publisher-key "$group/foundation.pub"`。Reader 正常绘制后再次查询，已确认版本应显示在 `active` 中。升级使用同一签名密钥并提高版本。关闭窗口后运行 `"$cli" release rollback --installation "$group/store" --public "$group/foundation.pub"` 可暂存上一个已确认版本，再次启动和确认后生效。

关闭宿主后用 `"$cli" release uninstall --installation "$group/store" --public "$group/foundation.pub" --level retain` 卸载并保留数据。显式指定 `--level delete-app-data` 将清除宿主管理的应用数据，保留 Cavetto Home。浏览器的本地站点数据由浏览器另行管理。

## 测试与验证入口
- 在 Linux 仓库根运行 `python3 tools/e2e/run-registry.py --dev-home "$CAVETTO_DEV_HOME" --desktop "$(command -v cavetto)" --sdk "$SDK_TGZ" --out "$RESULTS"`，其中 `SDK_TGZ` 指向 SDK 压缩包，`RESULTS` 指向尚未创建的证据目录。该流程通过本机服务发布独立应用，在 Xvfb 上用真实鼠标键盘事件验证保存、重启、失败恢复、回退和卸载。需安装 Node、npm、Python Pillow、Xvfb、xfwm4、xprop、xdotool、ImageMagick、D-Bus 和 Tesseract 英文语言包。npm 缓存完整时可以追加 `--offline`。
- `cargo test -p cavetto-dev-cli`；端到端验证通过宿主（`cavetto-dev-host`）运行（需 Rust 工具链）。
- 文档/架构校验（仓库根）：`python3 tools/docs_catalog.py --check`；架构负向测试：`python3 -m unittest discover -s tools/tests`。

## 使用原生作用域调试器

用开发构建启动原生窗口。先按[本地凭据说明](../../docs/specs/dev-runtime-control-plane.md)设置会话环境，使用就绪文件中的 RPC 地址作为 `--endpoint`。运行 `cavetto-dev --endpoint "$endpoint" acquire --role controller`，将返回的 `data.lease_epoch` 作为下列命令的 `epoch`。每条命令的完整前缀是 `cavetto-dev --endpoint "$endpoint" --lease-epoch "$epoch"`。

1. `debug targets` 确认目标支持作用域调试。用 `debug pause` 请求暂停。如状态是 `accepted_pending`，等一会再查。得到 `paused` 后记录 `data.pause.pause_id`。
2. 用 `debug stack "$pause_id"` 查看调用栈。`debug snapshot` 给出暂停原因、变量、脚本和断点。设置断点可用 `debug breakpoint "$script_url" "$line"`，参数取自实际编译脚本的 URL 和从 1 开始的行号。
3. `debug eval-frame "$pause_id" 0 'value'` 读取顶层帧的 `value`。只有该作用域确有可写变量时才用 `debug set-variable "$pause_id" value 3`。可用 `--revision "$revision"` 绑定当前代码修订。求值可能执行应用代码或改变应用状态。
4. `debug step-over "$pause_id"` 执行一步。如返回新的 `data.pause`，使用其中的新标识执行 `debug continue "$next_id"`。旧标识无法重用。
5. `debug detach` 清除断点并解除当前暂停，应用继续运行。关闭单次 CLI 进程仍会保留暂停，直至显式恢复、租约到期或触达[暂停上限](../../docs/specs/dev-runtime-control-plane.md#41-控制者和暂停标识)。
