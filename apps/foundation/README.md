# Foundation 工作台与内置应用

这里是 [CMP-FOUNDATION-APPS](../../docs/product/features/FTR-ECO-002-foundation-workspace.md) 的应用层。八个 Solid 应用分别运行，Host 负责挂载 Surface 并确认其身份。Rust 包 `cavetto-foundation` 保留 Reading desk 的组合测试，使用 Feed Reader、Staging Board 和 File Manager 三个受信应用。正式界面源码在本目录的 TSX 文件中。

## 使用工作台

点击窗口下方的 **Find**，输入工作台页面或可用内置应用的名称。Linux 和 Windows 工作台的快捷键为 Ctrl+K，macOS 为 ⌘K。浏览器保留自己的快捷键，请使用 Find 按钮。编辑文字、输入法组字、展开菜单或确认权限时，工作台快捷键不会打开查找。也可以用 Tab 移动焦点，按 Enter 打开结果或按 Esc 取消。搜索期间选中的应用暂停运行时，回车不会打开另一个结果。用方向键重新选择，或者更改关键词。关闭后搜索框会清空。支持安装管理的桌面还可以输入附加应用的名称、ID 或清单中的能力标识，选择 **Search installed apps**，在 **Apps** 核对匹配的版本和发布者，再点 **Open**。例如，搜索 `file.picker` 后，打开 **Details** 可了解当前版本能请求哪些文件。匹配清单不代表已经授权，应用每次读取都需要你在系统对话框选择文件。选择 **Show all apps** 或离开该页面可清除筛选。

- **Home** 可以启动 Reader、Board、Files、Images、Books 和 Video。选择 **Edit canvas** 可添加、调整大小、排序、隐藏或移除组件。重排组件时，编辑操作仍针对原来选中的组件。重置布局需要二次确认。Board 以独立 Surface 显示收藏，首页布局文件只保存位置和呈现选项。窗口较窄时，沿首页向下滚动可依次访问组件、暂存板和 **Current session**。会话卡可打开应用列表和运行时检查页。**Recently opened** 显示本次会话主动打开的最多三个可用内置应用，重启后清空。
- **Apps** 显示内置应用和当前宿主提供的安装清单。可选内置应用被停用、卸载或加载失败时，分别提供启用、重新安装或重试入口。附加应用的查找按名称、应用 ID 或声明的能力标识匹配。**Details** 展示经宿主确认的发布者公钥指纹、签名包摘要和应用声明的能力。权限声明不代表已经授权。内置应用详情还可查看运行状态和关联的授权。首次扫描期间显示检查状态。**Running in this workspace** 仅表示当前工作台启动的独立窗口还在运行，关闭窗口后可再次打开。若提示部分安装记录无法读取或验签，先检查本机配置目录的访问权限，重新进入 **Apps**。仍然缺失时，使用受信安装管理器核查应用包和发布者。桌面安装管理器需要宿主支持。
- **Activity** 显示最近保存结果和宿主提供的任务记录。每页显示 8 项，选 **Show issues** 查看失败、重名或结果不明的记录。已经完成的记录不保证文件当前仍然可读。进入 **Files** 查看最近回执，任务仍可取消时可在此取消。Files 不可用时，先到 **Apps** 查看其状态。
- **Control** 显示本次会话的引擎、场景版本和运行中的应用。控制服务可用性由宿主报告，页面不暴露令牌。点击 **Open Reader** 等按钮可回到运行中的内置应用。**Apps → Details** 和 **Control** 采用同一种标识。Linux 显示当前应用实例的代次前缀，Web Preview 显示应用清单的代码修订号。重新加载相同代码时，修订号可以保持不变。
- **Settings** 的 **Appearance** 可选择深色或浅色，**General** 可切换标签页、侧栏和分屏布局。通过 **Storage & data** 打开文件或查看保存历史。向下滚动可从 **Privacy & security** 进入应用权限详情，在 **Runtime & resources** 查看当前平台、引擎与内置应用数量，在 **Services & connections** 核对开发控制和安装管理器是否可用，或从 **About & recovery** 查看 Shell 版本并核查中断后的保存与安装状态。点击 **Back to settings** 返回分类列表。打开设置不会授予应用权限。移动端使用底部导航。

### 管理桌面上的应用连接

在桌面窗口的 **Apps → App connections** 可检查两条内置连接。**Reader to Board** 允许 Board 读取用户收藏文章的标题和正文。**Board to Files** 允许将所选文章交给 Files 保存。新建配置首次安装这三个内置应用时预设这两条连接。它们不会授予第三方应用数据访问权。

选 **Revoke** 立即断开连接，已经保存到 Cavetto Home 的文件仍保留。升级、回退或保留数据重新安装后，旧授权不会自动恢复。要恢复访问，请在应用窗口选择 **Review access**，核对接收方和数据，按 **Allow sharing** 或 **Allow saving** 确认。Dev CLI 不能代为批准。Web 和移动端的授权支持须按对应宿主独立验证。

### 选择自己的文章

在 Linux 桌面启动 Cavetto 后，选择 **Home → Reader → Source → Open feed**，再在系统对话框中选择一个 UTF-8 编码的 RSS 或 Atom 文件。可选扩展名为 `.xml`、`.rss` 或 `.atom`。文件不超过 2 MiB，包含 1 至 64 篇有正文的文章。频道和文章标题各最多 1024 个 Unicode 标量，每篇导出文本最多 256 KiB。Reader 不会跟踪文件变化，也不会访问文中的链接。再次选择文件即可刷新。

iOS 正式包的 Reader 入口待 Apple 真机验证。使用默认来源时，若 **Home → Reader → Source** 显示 **Open feed**，点按后在系统选择器中确认一个文件。取消后原阅读列表不变，等选择器关闭即可再次点按 **Open feed**。若没有此按钮，可继续阅读当前内容。指定来源的会话不会替换已保存的列表。此入口不提供 Files、OPML 或目录访问。

如果只看到 **Enable local feeds**，请先查看更新说明。**Cancel** 可继续使用旧版。选择 **Update Reader** 会保留阅读位置和收藏，关闭旧版向 Board 分享文章的权限。需要再次收藏时，在 **Apps → App connections → Reader to Board** 中选择 **Review access → Allow sharing**。每次读取仍需在系统对话框中确认文件。

Reader 在自己的存储空间保存所选文件的副本。原文件被移动或删除后，重启仍可阅读。在系统对话框中取消选择，或打开无效文件，都会保留上次的内容。返回 Reader 后先核对当前文章和页码；需要继续查找时，点 **Find text**，再点 **Search article text** 输入。更换文件后，Board 中缺少对应原文的收藏将暂时显示 **Article unavailable**。重新打开含相同文章的文件即可恢复，已导出的文件不受影响。

重新正常启动并打开 Reader 后，若出现 **Continue reading**，点击它并核对恢复的文章和页码。用 `cavetto --feed /path/to/feed.xml` 启动会采用指定的临时源，不替换保存的普通源；下次正常启动仍打开原来的阅读列表。原生宿主为普通源和临时源分别记录阅读位置，重开相同临时源时只提供仍有效的文章和页码。Web 临时源只保留当前会话的位置，不读取或覆写普通源的进度；关闭并重新启动 Web 临时源会话后从头阅读。

本机 Web Preview 以开发模式运行时，可从回环地址打开预览。在未加载签名安装包、没有指定 `--feed` 且浏览器支持文件选择时，也可通过 **Source** 选取文件。预览服务在本机解析，浏览器按当前来源和配置保存文章副本。清除站点数据可能移除副本。Web Preview 和桌面使用独立存储。

### 收集、保存和导入

Reader 有多篇文章时，可用 **Titles** 找标题。查找正文时，点 **Find text**，再点 **Search article text** 输入搜索词。**Matches** 按页计数，跨页短语计入起始页；输入或清空搜索词会保留阅读位置。用 **Next match** 或 **Previous match** 跳到匹配页，核对当前文章标题和正文，再点 **Add to board** 收藏整篇文章。点 **Close search** 关闭正文查找。

在 Board 先核对当前文章；若显示 **Titles**，可打开它选择要保存的文章。同名文章可用标题前的短标识区分；需要核对原文时，使用可用的 **Open in Reader**。确认目标后，在 Board 点 **Save as…**，在 Files 核对保存标题及同名标识，再选 **Documents** 或 **Archive**。保存成功后展开 **Show receipt**，核对相对文件名和 SHA-256。

导出文件名根据内容摘要生成。同标题、不同正文的文章可以保存为不同文件；相同内容再次保存到同一文件夹时会提示文件已存在，并保留原文件。可在 Files 查看已有副本，或重新发起保存并选择另一个提供的文件夹。

在 Files 尚未确认目标文件夹时，点 **Cancel** 可取消本次选择，不写入该文件。要重试，回到 Board 重新选择文章并点 **Save as…**。取消后要继续输入，先点击所需输入框，或用 Tab 定位到该控件后再操作。更多细节见[文章保存契约](../../docs/product/features/FTR-ECO-003-article-save.md)。

支持系统文件选择器的环境可在 **Files** 选择 **Import a file…**，将单个受支持的图片、文本类图书或视频复制到 Cavetto Home 的 `Imports/`。上限为 32 MiB，Linux 本地字幕文件上限为 512 KiB。拒绝隐藏名、空文件和已有目标。**Open folder** 仅在宿主支持打开 Cavetto Home 时出现。

复制成功后打开 **Images**、**Books** 或 **Video**。如果应用能列出这个文件且尚未收录，**Latest from Files** 会标出刚复制的候选文件。已手动选择其他文件时，点 **Use latest** 切回最新文件。核对完整相对路径后，点 **Import image**、**Import book** 或 **Add video** 确认。再次选文件或重启工作台会清除上次提示。

文章保存后，选择 **Show receipt → Find in Home** 可按回执中的相对路径查找文件。已移走的文件不会出现在当前列表。打开 **Books → Saved articles & excerpts**，核对路径后选择 **Import book**，即可在书架上阅读这份副本。已导入的副本可直接按文件名在书架查找。独立 Web 中经 Board 保存的摘录也可在 Files 按回执中的完整相对路径定位。在 Books 的 **Saved articles & excerpts** 中选择同一路径即可重新导入 TXT 副本。副本和原书各自保留阅读位置。

在支持文件预览的独立 Web 站点，选择 **Preview** 并确认读取，再点 **Share to Board…**。确认 **Share once** 后，Board 保存一份独立的文本副本。点 **Open shared text on Board** 可直接查看这份副本。没有快捷入口时，按回执中的编号到 Board 的 **Text shared from Files** 打开对应文本。重新选择文件或更改共享权限会关闭该快捷入口。阻止后续分享不会删除已保存的文本。共享区最多保存 32 条，含记录信息在内共 256 KiB，达到限制时保留已有副本。

Books 还支持按书名或作者搜索书架。多条摘录可按正文、章节或标题搜索。若所选摘录来自书架上的另一本书，选择 **Open source book** 恢复该书的阅读进度，再用 **Go to passage** 回到摘录位置。移除原书之后，仍可选择 **Export excerpt** 保存摘录。

Images 可在当前分组内按文件名或标签筛选。选择 **Edit tags**，输入新标签并按 **Add tag**，也可移除已有标签。每张图片最多 16 个标签，每个标签不超过 32 个 UTF-8 字节。选择 **Export PNG** 后可在 **Exported images** 中找到副本，核对路径再按 **Import image**。Video 可在 **Load subtitles** 前搜索字幕文件名。
Files 支持 All、Imports、Documents、Archive 筛选并与现有文本筛选组合，Clear 会重置两者。

## 实现与权限

`shell.tsx` 和 `shell-deck.tsx` 共用 `workspace.tsx` 与 `workspace-sections.tsx`。共享外观与控件位于 `app.tsx`。Provider 分别位于 `home.tsx`、`feed-reader.tsx`、`staging-board.tsx`、`file-manager.tsx`、`images.tsx`、`books.tsx` 和 `video.tsx`。

应用通过公开的 Scene、SDK 和 UI Kit 交互，系统能力由 Core 和 Capability Gateway 检查。前端不能选择任意文件系统目录、安装应用、审批权限或直接调用渲染引擎。参见[宿主说明](../../crates/cavetto-foundation-host/README.md)与[架构规则](../../docs/architecture-policy.json)。

## 从仓库根目录验证

安装根工作区的 Node 依赖后，执行以下命令。JS 回归读取 `dist`，源码变化后需要重新构建。

```sh
npm run typecheck
node tools/build.mjs --all --profile=debug
node tools/run-ts.mjs tests/ts/run-foundation-shell.ts
node tools/run-ts.mjs tests/ts/run-foundation-media.ts
cargo test --locked -p cavetto-foundation
```

这些命令验证组件行为和 Rust 组合。窗口、平台输入和签名安装需要单独验收。当前状态以[产品目录](../../docs/product/feature-catalog.md)为准。

### Linux 工作台真实交互验收

安装 Linux 宿主依赖、Noto CJK 字体、Python 与 Pillow、Xvfb、xauth、xfwm4、D-Bus、xprop、xdotool 和 ImageMagick。从仓库根目录执行以下命令。每个测试独立创建虚拟 X11 桌面，使用 XTEST 发送鼠标和键盘输入，记录实际客户区尺寸、程序与应用摘要、操作和窗口原图。这里的 `release` 指应用 JS 构建，默认宿主和 CLI 来自 `target/debug`。

```sh
node tools/build.mjs --all --profile=release
cargo build --locked -p cavetto-dev-host -p cavetto-dev-cli --bins
reports=$(mktemp -d)
python3 tools/e2e/run-linux-reading.py --out "$reports/reading"
python3 tools/e2e/run-linux-foundation-retrieve.py --out "$reports/retrieve"
python3 tools/e2e/run-linux-workspace.py --width 320 --height 568 \
  --feed tests/fixtures/foundation.xml --out "$reports/narrow"
python3 tools/e2e/run-linux-workspace.py --width 960 --height 680 --scale 1.5 \
  --feed tests/fixtures/foundation.xml --out "$reports/scaled"
python3 tools/e2e/run-linux-connections.py --out "$reports/connections"
```

跨应用找回测试在同一个临时配置中启动四次。先取消目录选择，再让保存任务等待写入，切换应用后取消并重试。核对文章和书摘的实际字节、回执和重启后的文件列表，再从 Markdown 副本切回原书，检查书签和摘录的位置。图片用例从临时配置的 `Imports/` 导入测试图，输入标签、旋转、转为灰度并调亮。逐像素检查导出的 PNG，重启后重新导入副本，在原图移除标签并确认两份文件都未改变。

阅读测试使用默认欢迎文章，检查[分屏标题、翻页、搜索与暂存操作](../../docs/evidence/rune-linux-2026-12-19/workspace/reading/report.json)。工作台测试使用中英文夹具，检查五个主入口、设置详情、键盘搜索、最近打开、两种主题和重启恢复。进入设置底部的 **Review apps** 后，应能直接看到应用连接，与从顶部导航进入时相同。参见[窄窗操作记录](../../docs/evidence/rune-linux-2026-12-19/workspace/narrow-current/report.json)、[切页后的原图](../../docs/evidence/rune-linux-2026-12-19/workspace/narrow-current/review-apps.png)和[1.5 倍缩放记录](../../docs/evidence/rune-linux-2026-12-19/workspace/scaled-current/report.json)。窗口测试不覆盖分发安装或长期运行。

连接测试在同一临时配置中启动三次。先在 Reader 收藏欢迎文章，撤销共享后检查[标题隐藏和保存禁用](../../docs/evidence/rune-linux-2026-12-19/workspace/connections/hidden.png)。再撤销保存、取消授权审核并重启。测试在窗口中分别确认两条连接，核对只恢复共享时仍无法保存。第二条授权恢复后，读取 Documents 中实际写入的 193 字节并校验[完整回执](../../docs/evidence/rune-linux-2026-12-19/workspace/connections/saved.png)。再次重启并撤销保存后，检查原文件和回执未变。[操作记录](../../docs/evidence/rune-linux-2026-12-19/workspace/connections/report.json)包含 26 次 XTEST 点击、两条连接的状态和 14 张截图摘要。

同一用例也会检查[开发窗口的安装提示](../../docs/evidence/rune-linux-2026-12-19/workspace/connections-current/initial.png)。开发宿主无法读取桌面安装目录，Apps 应引导用户打开桌面版核实。导出后，Files 的[存储统计](../../docs/evidence/rune-linux-2026-12-19/workspace/connections-current/saved.png)应和实际文件、回执一致。参见[复验记录](../../docs/evidence/rune-linux-2026-12-19/workspace/connections-current/report.json)与[构建信息和相同截图索引](../../docs/evidence/rune-linux-2026-12-19/workspace/connections-current/inputs.json)。

[Linux 窄窗复验](../../docs/evidence/rune-linux-2026-12-19/workspace/shortcut/workspace/report.json)使用真实键盘事件。Tab 聚焦首页后按 Ctrl+K，在编辑中再次按 Ctrl+K，输入仍组成 [settings](../../docs/evidence/rune-linux-2026-12-19/workspace/shortcut/workspace/shortcut.png)。按 Esc 后[焦点回到首页](../../docs/evidence/rune-linux-2026-12-19/workspace/shortcut/workspace/shortcut-return.png)。重新搜索后可以用 Tab 和 Enter 进入设置和首页。[授权确认复验](../../docs/evidence/rune-linux-2026-12-19/workspace/shortcut/connections/report.json)还检查了确认期间 Ctrl+K 不会离开当前操作，用户可取消确认。两次复验都在开发宿主上使用发布模式 JS，原图位置见各目录的 `inputs.json`。

### 验证工作台自身的签名升级

使用上节构建的开发宿主、CLI 与 release JS。临时安装目录和测试签名密钥由脚本创建。运行过程中保持 Xvfb 和 xdotool 可用。

```sh
reports=${reports:-$(mktemp -d)}
python3 tools/e2e/run-foundation-cli.py --signed --task --motion --profile release \
  --feed tests/fixtures/foundation.xml --out "$reports/signed-native"
```

此流程先保存文章，随后模拟中断、外部修改和重名。它拒绝被改动的包，检查启动失败后的恢复，再升级、回退、卸载并保留数据重装。连接失效后，远程控制不能批准访问。测试在原生窗口中用 XTEST 分别审核和确认两条连接。最后卸载并删除应用数据，核对用户导出的文件仍在。

[签名报告](../../docs/evidence/rune-linux-2026-12-19/workspace/signed-native/report.json)记录了 5 次有效启动、54 次 Dev CLI 操作和 4 次独立的 XTEST 点击。[输入摘要和取证范围](../../docs/evidence/rune-linux-2026-12-19/workspace/signed-native/inputs.json)注明原始 PNG 与每张图的精简元数据。这里使用中英文测试源，首次保存回执为 79 字节。另一个紧凑窗口用例使用欢迎文章，首次保存为 193 字节。

### Linux 桌面与签名应用的联动验收

使用同一版本的桌面程序、含 `bin/cavetto-dev` 的开发工具目录和正式 SDK tarball。需要 Node、npm、Python 与 Pillow、Xvfb、xauth、xfwm4、D-Bus、xdotool、ImageMagick 和 Tesseract 英文数据。从仓库根目录执行下列命令，输出路径应为新目录。

```sh
python3 tools/e2e/run-linux-shell-apps.py \
  --desktop "$CAVETTO_DESKTOP" --dev-home "$CAVETTO_DEV_HOME" \
  --sdk "$CAVETTO_SDK" --out "$CAVETTO_REPORT"
```

正式桌面程序可在 **Apps → Manage packages** 打开原生安装管理器。宿主需要验证本机用户手势，开发宿主的独立安装配置不会提供此入口。

测试在独立的虚拟 X11 桌面与临时用户目录运行，用两个临时发布者创建同名应用。它核对 **Apps → Details** 的完整发布者和包摘要，点击 **Open** 保存笔记，切换版本并确认另一应用看不到笔记。运行中会检查应用锁，退出后再次启动。最后在临时目录损坏一个已确认版本，检查其余应用能继续工作，通过正式 CLI 用原包和公钥修复，再卸载两个应用。只有测试夹具会被注入故障，不会改写安装记录。输出目录保留 `summary.json`、各阶段的原始窗口截图和第二个发布者的构建报告。

若要保留测试应用供本地复验，可加 `--keep-published`。输出目录的 `published/<应用 ID>/` 仅保留两个已签名版本和发布者公钥。签名私钥随临时发布目录清理。已有完整 Node 依赖缓存时可加 `--offline`。参考本轮[签名与桌面操作记录](../../docs/evidence/rune-linux-2026-12-19/workspace/shell-apps/summary.json)、[另一发布者的签名记录](../../docs/evidence/rune-linux-2026-12-19/workspace/shell-apps/secondary/summary.json)及[批次与工具摘要](../../docs/evidence/rune-linux-2026-12-19/workspace/shell-apps/inputs.json)。同名应用分别使用不同的 ID 和公钥。此测试使用本机文件传递公开包，远程上传与分发需独立验收。
