# cavetto-foundation-host

此包是 [CMP-FOUNDATION-APPS](../../docs/product/features/FTR-ECO-002-foundation-workspace.md) 的 L6 组装宿主。它经 `cavetto_core::Core` 连接八个独立应用的身份、三空间存储、应用间交换、任务、Shell 和 Surface。用户界面位于 [apps/foundation](../../apps/foundation/README.md)，渲染器和 JS 引擎实现由各自的宿主层提供。

## 运行和权限边界

- `Workspace::native_spaces` 解析桌面配置。向 `Runtime::new_with_spaces` 与 `Workspace::start_with_spaces` 传入同一组根目录。Cavetto Home、系统状态和应用沙箱必须相互独立。
- `generation.rs` 在切换前准备 Worker 和入口。新 Shell 需要 Home 的启动项和 Board 的附加槽。已经选中的旧签名应用包可沿用原 Reader 入口。不可读取的可选应用索引被隔离，用户停用或卸载的应用不会在启动时自动导入。
- `workspace.rs` 投影当前平台、应用和任务摘要。在 Apps、Activity、Control、Settings 中只路由 Shell 输入。返回 Home 时重建应用挂载列表。离开 Surface 会取消未确认的文件选择，并撤销隐藏根的焦点和捕获。后台保存任务由 Files 继续处理。
- 首页主视图收到的最近启动列表仅包含用户主动打开的内置应用角色，最多三项，按最近使用去重。各项绑定当前会话的运行目标和存活的安装身份，应用身份失效、卸载、重新安装、会话重载或重启后不沿用旧项。该列表不写入布局文件、不向附加槽暴露。会话卡由 Shell 将已有应用状态投影为摘要。
- `Workspace::set_desktop_context` 接受宿主提供的应用名称、ID、版本、启用状态、能力声明、发布者指纹和签名包摘要。未核验指纹或摘要的条目不能从 Shell 启动。每次变更都会使未消费的请求失效。宿主应在一次真实本地用户输入后同步调用 `take_desktop_request`，检查最新安装记录、签名和发布者身份，再交给受信管理界面处理。JS 不能授权启动、安装、移除应用或传入本地路径。
- Apps 页按 `DesktopContext.catalog_incomplete` 区分没有安装记录和部分条目读取或验签失败。其他合法条目仍可查找并发起启动请求。首次读取时显示等待状态。活动标识只表示当前宿主持有对应直接子进程，未向脚本暴露进程号或路径。在其他页收到清单或退出更新时，不会替换正在操作的场景。Activity 页最多投影最近 50 条保存任务的短标识、进度、版本和阶段，以及最新回读结果摘要。路径、摘要值、完整任务句柄和内部诊断不会发给 Shell。
- `provider_access.rs` 将两条跨根连接绑定到调用方与提供方的安装身份、授权代次、已选发行版本和契约版本。仅 Reader、Board、Files 三者首次预装且没有现存策略时，可启用这两条已配置的内置连接。其他情况缺少策略时拒绝访问，损坏或无法读取时暂停授权并保留原件。升级或撤销会持久记录旧授权失效，回退和重装不继承旧授权。
- 桌面宿主启用 `DesktopContext.provider_access_available` 后，在 Apps 页用真实本地手势审核连接。宿主只能在当次可信命中后把 `DesktopRequest::ProviderAccess` 交给 `Workspace::apply_provider_access`。开启连接需要两次独立操作，撤销一次即可。Dev CLI、脚本和无此入口的宿主不能自动同意请求。Android 内置 Foundation 通过独立的 `android_connections_available` 入口仅审核 Reader → Board 和 Board → Files。保留应用数据升级后，若旧安装缺少连接策略，两条连接默认关闭。在 Apps → App connections 分别审阅并确认两项，再收藏、保存并重开核验。无需清除应用数据。此入口不开放应用管理、选源或其他授权。设备验收需使用同签旧 APK 保数据升级，合成旧档只覆盖宿主逻辑。
- `library.rs` 绑定 Files 点击和原生选择器。文件导入或打开目录必须由 Core 再次校验。应用切换、撤权和同名文件均不能绕过检查。
- `reading.rs` 处理文章进度和看板索引。损坏的集合在重试读取前保持只读。`save.rs` 和 `storage.rs` 处理写入锁、进度、回读校验和恢复。保存未得到确认时查看 Files 中的实际结果，再决定是否重试。
- `providers.rs` 与 `providers/` 维护 Home 布局及图片、图书、视频的私有状态。布局恢复不能授予读取其他应用数据的权限。

## 从仓库根目录验证

先安装 Rust、Node 和平台构建依赖及工作区 Node 依赖，再执行以下命令。

```sh
cargo test --locked -p cavetto-foundation-host
cargo test --locked -p cavetto-core --lib presentation::
node tools/build.mjs --all --profile=release
cargo run --locked -p cavetto-foundation-host --example library -- dist
```

最后一条命令在临时隔离配置中加载真实 Release 脚本，使用无窗 Host 事件检查工作台、失效输入、保存、回读和新进程重启。它不测量原生窗口、物理输入或 GPU 呈现。窗口流程单独通过 `python3 tools/e2e/run-foundation-cli.py --help` 查看参数。签名发布、Web 和移动端各有独立的验证范围。

## 关联契约

参见[运行时与 Core](../../docs/specs/runtime-and-core.md)、[文章保存](../../docs/product/features/FTR-ECO-003-article-save.md)及[架构图](../../docs/ARCHITECTURE_MAP.zh-CN.md)。项目分层和允许的依赖方向由[架构策略](../../docs/architecture-policy.json)约束。

### Verified Native Save mounts

The opt-in [Save mount input](src/save_mounts.rs) accepts stopped, stable, preinstalled
signed Core releases. A trusted Native caller supplies the complete signed envelope
and its existing publisher pin for Board and for each receiver. The
signature covers the Core manifest and the executable UTF-8 JavaScript
payload. Board retains its bundled declarations except for the explicit
Save v1 alternatives and release version. The provided receivers must match
that set exactly, and each must declare Save v1 and file.picker. A digest
without a pinned publisher signature cannot enter this path.

`SaveMountInputs::activate` binds the verified releases to independent
subjects, sandboxes, workers and presentation mounts in a single Core and
Runtime. It returns Native-only surface handles and checks the selected
provider's declaration and live mount on each resolution. Discovery and
mounting issue no grants. Use the same exact subject for explicit invocation
approval, destination confirmation and receipt ownership. Its `access_links`
produces the Save rows for `workspace.access.links`. The choice correlates the
current mount and approval epoch; a retired mount or revoked-and-restored
grant cannot reuse the previous review. Close the mounts when their
composition ends.

The packaged desktop accepts an operator-selected policy. Its default
launch continues to use the bundled Board and Files. For an isolated
profile, provision each approved release through Core's existing
`import_from` with its independent publisher pin before launching.
The desktop checks the installed manifest and payload again. It never
installs missing releases or falls back to another receiver.

The following policy describes a Board that declares the default receiver
and one alternative. Supply a separate raw 32-byte public key for each
publisher from a trusted source. Each archive contains the exact bytes from
`Manifest::pack` followed by the 64-byte Ed25519 signature over those bytes.
Resolve paths relative to the trusted policy file. Keep this file and its
key references under operator control, outside downloaded packages.

```json
{
  "board": {"archive": "board.signed", "publisher": "cavetto", "public_key": "board.pub"},
  "receivers": [
    {"archive": "files.signed", "publisher": "cavetto", "public_key": "files.pub"},
    {"archive": "archive.signed", "publisher": "archive publisher", "public_key": "archive.pub"}
  ]
}
```

```sh
cavetto --check --trusted-save-mounts /trusted/save.json
cavetto --data-dir /profiles/mounted --trusted-save-mounts /trusted/save.json
```

The first command checks bundled resources, signatures and declarations
without opening a user profile. In the second, open Apps, choose the Save
receiver, review its identity and confirm. Approve Collect separately if
needed. Collect an article in Reader, open it in Board, choose Save As and
confirm the destination in Files. Activity can show the result. A registered
save requires the exact live launches at confirmation. After a restart,
rechecking that result requires the owning manager's evidence that both
previous launches exited. Without that evidence the outcome stays unknown,
and the host never repeats the write.

On Linux and macOS, add `--recover-after-crash` to the launch command to
keep an owner process for this session. It observes a single child, receives
the identity of the pair starting a registered save, and exits on normal
window close. If the child exits abnormally after registration, the owner
rechecks the operator policy and reopens the workspace once. It can confirm
the latest result only when both applications, the user's approval, the
committed task and the saved bytes still match. Check Activity and Files
before trying again. Closing both processes discards the in-memory proof.

After building the release JavaScript, run the following from the repository
root on Linux with the desktop test dependencies (Xvfb, xfwm4, xdotool,
ImageMagick, Python with Pillow, and Tesseract English). Each test uses
an isolated profile and signs only the local release artifacts.

```sh
cargo test --locked -p cavetto-dev-host --no-default-features --features bundled-desktop \
  --test registered_save -- --include-ignored --test-threads=1
```
