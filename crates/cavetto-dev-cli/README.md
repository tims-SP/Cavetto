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

超时默认 30000 毫秒，允许 1 至 120000 毫秒。`WATCH_TIMEOUT` 可用原游标重试。`WATCH_STALE_CURSOR` 表示目标会话已变或序号回退，需重新确认目标并读取游标。`WATCH_UNAVAILABLE` 和 `WATCH_DISCONNECTED` 分别表示反馈不可用和监听器断开，检查 SDK 启动参数和进程状态。

## 签名与安装独立应用

这里的 `package` 和 `registry` 命令适用于[从 SDK 工程单独发布的应用](../../docs/product/features/FTR-ECO-005-independent-apps.md)。更新随系统分组交付的 Shell、Reader 等应用时，请查看 [Foundation 整组签名与试用](#foundation-整组签名与试用)。两种格式、授权边界和安装目录彼此独立。

从 [SDK 快速开始](../../packages/cavetto-sdk/README.md) 创建 `org.example.notes`，在应用项目目录完成 `npm install`。设置 `CAVETTO_DEV_HOME` 指向解压后的开发工具目录。下例在 Linux 上使用一次性测试密钥，把发布者、分发服务和使用者的文件放在项目之外。所有命令在同一终端执行。

~~~sh
umask 077
cli="$CAVETTO_DEV_HOME/bin/cavetto-dev"
lab="$(mktemp -d)"
mkdir "$lab/publisher" "$lab/operator" "$lab/reader"
secret="$lab/publisher/notes.pk8"
pub="$lab/publisher/notes.pub"
id=org.example.notes
npm run typecheck
npm run build
"$cli" package keygen --secret "$secret" --public "$pub"
"$cli" package pack --dist dist --secret "$secret" --out "$lab/publisher/v1.cavetto"
"$cli" package verify --package "$lab/publisher/v1.cavetto" --public "$pub"
~~~

`package pack` 只读取 release 构建的 `app.js` 和 `app.js.manifest.json`。签名覆盖应用身份、声明、原始清单和 JS。校验、打包和安装都不会执行应用。私钥只用于发布者本地签名，请保留同一密钥以便更新，勿提交、上传或放在应用工程内。生成密钥和写包都会拒绝覆盖已有文件。

使用者和服务管理员都应独立取得 32 字节 Ed25519 公钥，并通过可信渠道核对指纹。以下本机实验通过独立文件传递公钥，`sha256sum` 的两项结果都应与 `keygen` 输出的 `publisher` 相同。

~~~sh
install -m 600 "$pub" "$lab/operator/trusted.pub"
install -m 600 "$pub" "$lab/reader/trusted.pub"
trusted="$lab/reader/trusted.pub"
sha256sum "$lab/operator/trusted.pub" "$trusted"
"$cli" package install --package "$lab/publisher/v1.cavetto" --public "$trusted" --data-dir "$lab/local"
"$cli" package status --id "$id" --data-dir "$lab/local"
~~~

离线安装到此即可。首次安装或更换版本后，`needs_confirmation` 为 `true`，表示已选版，仍需宿主启动并确认首帧。后续示例使用另一个用户目录演练分发。省略 `--data-dir` 时，Linux 使用绝对路径 `$XDG_DATA_HOME/cavetto`，未设置或使用相对路径时回到 `$HOME/.local/share/cavetto`。开发项目的调试数据独立保存。

## 本机受控分发服务

`registry` 只面向本机测试。服务仅接受数字回环地址上的 HTTP/1.1。发布令牌只允许上传，读取令牌只允许列举和下载。两者必须不同，Unix 下令牌文件应只授予所有者读写权限。每个允许的应用都要提供一个 `--trust 应用ID=公钥路径`。一个服务可重复指定多个不同 ID。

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

在装有 Cavetto 桌面程序的 Linux 上运行 `cavetto --app "$id" --data-dir "$profile"`。输入笔记，点击 Save，待提示已保存后正常关窗。用同一命令重新打开，应显示上次内容。关窗后运行 `"$cli" package status --id "$id" --data-dir "$profile"`，首帧确认成功时 `needs_confirmation` 为 `false`。使用默认目录时，安装和启动两边都省略 `--data-dir`。

### 在 Linux 窗口里发现应用和更新

为同一台电脑上的受控测试提供临时只读入口。先按上面的步骤发布第 1 版并正常停止服务，保留原来的服务目录、公钥与操作令牌。服务管理员在有权限的终端执行以下命令。

~~~sh
access="$lab/reader/desktop.access"
"$cli" registry serve --listen 127.0.0.1:0 --root "$lab/operator/releases" \
  --trust "$id=$lab/operator/trusted.pub" --publish-token-file "$writer" \
  --read-token-file "$reader" --ready-file "$lab/ready.json" \
  --desktop-access "$access"
~~~

`--desktop-access` 可选。请指定服务数据目录之外、尚不存在的路径。文件包含本次进程的回环地址和独立的临时只读凭据。持有者在本次服务结束前可以列举和下载所有已发布版本，不能上传。请只交给获准使用该服务的同机账户，使用受控方式保存为接收者拥有的普通私有文件，Unix 权限为 `0600`，不得链接。不要把访问文件放进 SDK 项目、公开目录、日志、截图或版本控制。公开的 `ready.json` 只用于就绪通知。

普通用户按 [Linux 指南](../../platforms/linux/README.txt) 进入 **Apps → Manage packages → Browse registry**。选择访问文件后先和管理员核对窗口显示的数字回环地址，按 **Connect** 才读取目录。选择版本，另行取得并选择发布者公钥。**Download and verify** 在本机核查签名、应用 ID、版本、摘要、名称、发布者和能力声明。下载成功后仍需独立核对完整公钥指纹，再确认安装或更新。已安装应用的更新和回退遵循相同的发布者、版本与权限限制。更新前请关闭该应用。

按 Ctrl+C 停止服务，进程退出后访问凭据失效。正常退出只清理本次发布且目录、文件身份和内容都保持不变的就绪文件与访问文件。即使内容相同，其他进程换入的文件也会保留。服务重启后需重新取得访问文件。若遇中断或地址变更，返回应用列表，重新选择文件、核对地址和版本。桌面不会保存该凭据，也不会自动连接或更新。

### 恢复损坏的已安装包

如果已经正常启动过的应用提示安装包损坏或丢失，请关闭这个应用，取回当前选中版本的原始签名包，并独立核对发布者公钥。以下命令适用于仍选中上文第 1 版的读者配置。

~~~sh
"$cli" package repair --package "$lab/reader/v1.cavetto" --public "$trusted" --data-dir "$profile"
"$cli" package status --id "$id" --data-dir "$profile"
~~~

修复只恢复与已选摘要完全相同的文件，保留用户数据、停用状态、回退选择和最高版本记录。修复不接受其他版本、重新构建的不同内容或不同的发布者。安装记录缺失、损坏或有重定向时请保留原目录，从可信备份恢复。不要手动改写安装记录。

### 服务接口和维护

| 请求 | 令牌 | 成功响应 |
| --- | --- | --- |
| `GET /v1/apps` | 读取 | JSON 的 `applications` 数组列出各版本 |
| `GET /v1/apps/{id}/{version}` | 读取 | 已重新验签的完整二进制包 |
| `POST /v1/apps/{id}/{version}` | 发布 | 201 和签名包的 SHA-256 `digest`，相同内容重试返回 200 |

使用 `Authorization: Bearer <token>` 请求头，上传体为 `application/octet-stream`，必须提供准确的 `Content-Length`。服务端验证签名、应用 ID 和版本后原子发布。相同版本的不同内容返回 409，签名或身份错误返回 422，未登记的发布目标返回 403。上限为每个包 32 MiB 加 64 字节签名、全部包 512 MiB、256 个版本、4 个并发连接、每次请求 30 秒。上传响应丢失后，用原包重试即可。

同一服务目录只允许一个进程使用。停止前台服务用 Ctrl+C，后台服务可用 SIGTERM。正常退出会清理本次就绪文件。重新启动需保留服务目录和各应用独立公钥，重新执行 `registry serve` 并读取新的 URL。服务启动时会重验全部已发布文件。损坏、缺少公钥或公钥不符时启动失败，请从可信备份恢复对应原始签名包和公钥。异常退出或清理期间出现并发写入时，可能留下就绪文件、访问文件或同目录下的 `.cavetto-retire-` 临时目录。请保持这些文件私有，核实原服务已经停止后，用新文件名重新启动。确定文件归属之前不要覆盖或删除。服务不提供公网 TLS、多租户账户、令牌在线轮换或远程部署能力，请勿通过端口转发对外开放。

## 更新与卸载

请使用配套版本的桌面程序和 CLI。同一用户目录下的不同独立应用可同时运行。更改某个应用前，先关闭该应用的窗口。选版和首次启动确认期间，若提示安装目录占用，等当前操作完成再重试。

将 `cavetto.json` 的 `version` 提高到 2，重建，用原私钥签名生成新的 `v2.cavetto`。用原服务目录和信任配置重启服务，更新 `url` 后重新发布。使用方将 `registry install` 的 `--version` 改为 2，保留同一 `--data-dir`。安装后的试用、失败恢复和显式回退规则见 [Core 的签名应用契约](../cavetto-core/README.md#signed-sdk-applications)。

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
