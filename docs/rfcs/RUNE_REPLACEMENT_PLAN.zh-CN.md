# Cavetto 从 GPUI 切换到 Rune 的五批计划

仅供规划，尚未执行。盘点基线为 Cavetto `847e412`，已在 `475bfca` 核对历史目录和现行约束。候选依赖为 [anomalyco/rune 的固定提交](https://github.com/anomalyco/rune/tree/dbc123fea7ed079d32b496bfdcfea5623bf8735a)，接入时记录实际通过验证的完整提交号。

**第一批就删除 GPUI。** 用一条迁移分支承接五批提交，全部验收后合入主线。迁移中允许部分目标暂时不可用，持续报告缺口。不给用户留下后端选择开关、旧接口别名、旧格式读取器或 GPUI 回退路径。生产、开发、基准和测试共用同一条 Rune 渲染路径。

## 删除和保留边界

| 范围 | 处理方式 |
| --- | --- |
| 当前代码和构建 | 删除三个 GPUI crate、移动端旧副本、Zed 源码准备和补丁、旧依赖、旧入口及其专属测试。行为测试改为驱动 Rune。 |
| 当前文档和示例 | 更新上手说明、规范、架构图、产品目录、示例和开发命令。清理 `docs/references/rendering/` 下三个旧框架参考副本及索引。仍随产品分发的第三方资产保留必要许可。 |
| Git、PR 和提交追溯 | 只追加提交，保留原提交、作者、PR 及合并关系。以实施前的 `docs/product/catalog.json` 的 `/history` 为准逐条核验。盘点时为 139 条 PR 和 7 条 commit，仅是目录条数。原题名、路径、链接和关联 ID 可追溯到旧版本，允许追加新记录。 |
| 已产生的证据 | 历史截图、基准原始结果、归档和证据快照按原版本保留，另存 Rune 的结果。历史数据不作为 Rune 的验收结果。旧格式的读取与回放使用对应历史提交。 |
| 产品与用户数据 | 保留 Solid、TS SDK、Scene、Motion、SpiderMonkey、Core、权限和存储体系。只改涉及后端的契约。删除范围不包括用户文件、应用数据、已有会话或本地未提交的工作。 |

## 五批提交

### 1. 删除 GPUI，接通第一扇 Rune 窗口

- 开始时记录分支起点、历史目录和已有基准。删除 `cavetto-gpui-host-renderer`、`cavetto-gpui-android-backend`、`cavetto-gpui-web-host` 和 `platforms/mobile/vendor/gpui-pre-wgpu-0.3.6`。同步清理工作区成员、排除项、锁文件、宿主和基准依赖。
- 删除 `tools/prepare_gpui_source.py`、五个 `tools/patch_zed_*.py`、`tools/upstream/gpui.toml` 和旧准备步骤。同步变更架构策略、校验器及测试，撤销 `EX-GPUI-UPSTREAM`，继续检查应用层禁止直接引用具体 UI 引擎。移除旧 CI 下载、缓存、打包和启动命令。
- 用 Rune 公开 API 实现 [UiBackendHost 与 UiEventSink](../../crates/cavetto-scene-mutation/src/ui_backend.rs)，先让 Linux 开发宿主绘制来自现有 Solid 应用的文本和按钮，点击触发 JS 更新并重绘。同步移除其他端的旧接线，未接通的目标明确报告不可用。
- **验收**　在未准备 Zed 源码的干净检出上运行 `cargo metadata --locked --format-version 1`、`cargo tree --workspace --target all --locked` 和 Linux 宿主测试。依赖图无 GPUI。留下首帧、点击、Scene 更新和新帧证据。空窗、静态示例和模拟输入不能单独通过。

### 2. 恢复应用交互与动画

- 将 Scene 节点映射到 Rune 元素，以应用代次和节点 ID 保持身份。覆盖文本、图片、布局、列表、弹层、焦点、键鼠、触摸、中文输入法、选择和滚动。热重载后隔离旧节点和事件。
- 由 Cavetto Motion 继续控制时钟与采样，Rune 负责绘制。验证组合透明度、嵌套裁切、逆变换命中、内容模糊和背景模糊。清理 Showcase 和应用里的旧选项。
- **验收**　运行 `npm run test:protocol`、`npm run test:ts` 和真实宿主场景。验证阅读、保存到文件、切换应用、长列表、中文输入及动画中点击。用截图和命中结果对照，记录所有可见差异。

### 3. 接通开发工具、录制与回放

- 同批替换旧事件名 `gpui.input.dispatched`、证据 schema、写入端、查询端、CLI、MCP、回放与相关断言。使用宿主输入语义命名，具体后端作为观测信息。为新证据使用独立版本，保留旧文件原貌。
- 利用 [on_frame_drawn](https://github.com/anomalyco/rune/blob/dbc123fea7ed079d32b496bfdcfea5623bf8735a/crates/rune-host/src/app/observability.rs) 和 [visit_layout](https://github.com/anomalyco/rune/blob/dbc123fea7ed079d32b496bfdcfea5623bf8735a/crates/rune-runtime/src/runtime/api/elements.rs) 验证帧、节点与几何映射。区分事件分发、Scene 提交、已绘制和实际呈现。拿不到真实呈现时刻的平台保留空值。
- **验收**　用 Dev CLI 驱动真实窗口，完成元素查询、输入、截图、热更新、录制、重启和回放。核对代次、修订号、焦点和绘制坐标。未绘制或跳过的帧不能冒充新帧。

### 4. 六端接线和兼容性验证

- 补齐 Windows、macOS、Linux、Android、iOS、Web 的开发、产品和基准入口。验证移动端前后台、横竖屏、触摸与软键盘，保持 Web 的 Worker 与主线程分工。移除浏览器启动器中强制 WebGL 的参数。
- 从第一批开始检查平台风险。候选版本的 [webgl 和 gles 特性](https://github.com/anomalyco/rune/blob/dbc123fea7ed079d32b496bfdcfea5623bf8735a/crates/rune/Cargo.toml) 已是空开关。分别测试有和没有 WebGPU 的浏览器、有和没有可用 Vulkan 的 Android 设备。仅采用实测有效的 Rune 公开路径，明确记录受影响设备、功能损失和降级表现。
- **验收**　按平台记录构建、安装、真实输入、绘制、截图及恢复结果。模拟器和真机分开列出。缺设备或能力未满足时列为未验证或不支持，保持相关检查可见。未确认的设备覆盖缩减列为合入阻塞项。

### 5. 清理残留、核对历史并合入

- 将六端 CI、打包、开发命令、基准收集器、视觉基线和现行文档统一到 Rune。每批跟随实现更新相应规范和目录，本批统一核查。检查旧依赖名、补丁、环境变量、缓存、测试默认值和参考资料。按用途核对每个残留命中，历史证据、迁移记录与防回归断言可保留原名。
- 执行 `python3 tools/docs_catalog.py --generate`、`python3 tools/docs_catalog.py --check`、`python3 -m unittest discover -s tools/tests -v`、`npm run ci` 及六端运行工作流。在相同硬件和负载上比较启动、内存、长列表、动画、输入到绘制耗时与包体。无可比数据时注明缺口。
- **验收**　干净检出无需 Zed 即可构建，现行入口只启动 Rune。用 `git merge-base --is-ancestor` 核验迁移起点仍是新版本祖先，逐条比对原有历史目录及历史证据，复查六端报告。遇到阻塞时继续在迁移分支修复，主线保留原提交链。

## 架构取舍

- **归属**　L4 负责 Scene 到 Rune 的映射、输入与绘制，L6 组装各端宿主。L1–L3 与 L5 通过现有契约访问能力。
- **排除方案**　不维护双后端，不在 Rune 上模拟 GPUI，不引入第二套应用状态或动画时钟，不修改 Rune 私有实现。
- **维护成本**　新增 Rune 适配和版本验证，移除 Zed 补丁治理与旧平台实现。净收益取决于六端差异和合成能力的实测结果。
