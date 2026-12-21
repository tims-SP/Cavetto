# Cavetto 项目功能树 · PR #167

本文记录 [PR #167](https://github.com/tims-SP/Cavetto/pull/167) 在 [提交 `5c4a8fb`](https://github.com/tims-SP/Cavetto/tree/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15) 时的完整项目范围。该次提交新增了 [Cavetto Core 交互原型](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/design-system/prototypes/cavetto-core-gui.html)。第 17 节按原型页面列出控件，其余章节还覆盖已有应用、底层服务、开发工具和工程流程。

> **当前字幕入口**　[视频播放 → 选择字幕](../design-system/prototypes/README.md#single-action)。第 3、5 节中的文件管理器或 WebDAV 向播放器发送字幕的描述仅保留作历史记录，不能据此增加反向入口。

| 查阅范围 | 快照规模 | 如何理解 |
| --- | ---: | --- |
| 正式产品目录 | 11 个领域、75 条记录 | 包含 9 条已弃用的历史记录，逐项状态见第 19 节 |
| 桌面应用 | 6 个 | 主要验证环境为 Linux，首页原型只展示其中 4 个入口 |
| 原型界面 | 5 个一级页面、7 类设置 | 控件及演示数据不能证明原生功能已完成 |
| UI Kit | 81 个组件 | 按注册表分成 8 组 |
| MCP | 38 组、144 个接口 | 具体可用性取决于目标宿主、权限与会话 |
| Node.js | 72 个参考模块 | 包含部分实现、未验证、未实现和明确不支持的模块 |

同一能力可同时出现在应用、界面、组件和接口中，数量不能相加。状态取自该版本的[产品目录](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/product/catalog.json)和专项台账。下文保留当时的记录，当前行为请查阅[全局功能地图](../FEATURE_MAP.zh-CN.md)与[现行规范](../README.md)。

### 目录

- [01 项目整体功能架构](#01-项目整体功能架构)
- [02 用户工作空间与桌面系统](#02-用户工作空间与桌面系统)
- [03 六大内置应用](#03-六大内置应用)
- [04 应用管理与应用生态](#04-应用管理与应用生态)
- [05 应用间协作与数据交换](#05-应用间协作与数据交换)
- [06 存储、权限与网络](#06-存储权限与网络)
- [07 活动中心与任务管理](#07-活动中心与任务管理)
- [08 系统设置全部功能](#08-系统设置全部功能)
- [09 控制中心与开发者工具](#09-控制中心与开发者工具)
- [10 核心运行时与渲染系统](#10-核心运行时与渲染系统)
- [11 动画与动效系统](#11-动画与动效系统)
- [12 全部 81 个 UI 组件](#12-全部-81-个-ui-组件)
- [13 测试、录制与证据系统](#13-测试录制与证据系统)
- [14 AI Agent 与 MCP 工具系统](#14-ai-agent-与-mcp-工具系统)
- [15 Node.js 兼容系统](#15-nodejs-兼容系统)
- [16 跨平台、构建与工程管理](#16-跨平台构建与工程管理)
- [17 PR #167 当前界面页面树](#17-pr-167-当前界面页面树)
- [18 规划中的扩展应用](#18-规划中的扩展应用)
- [19 整个项目的实际开发状态](#19-整个项目的实际开发状态)

## 01 项目整体功能架构

按使用场景和技术职责分为 28 个入口。第 19 节沿用仓库正式目录的 11 个领域，便于通过功能编号追溯。

~~~text
Cavetto
├── 01. 用户工作空间
├── 02. 桌面与外壳系统
├── 03. 内置应用生态
├── 04. 应用管理系统
├── 05. 应用间协作系统
├── 06. 存储与数据管理
├── 07. 权限与安全系统
├── 08. 网络服务系统
├── 09. 任务与活动中心
├── 10. 系统设置
├── 11. 系统控制中心
├── 12. Runtime 运行时
├── 13. UI 渲染引擎
├── 14. 动画与交互引擎
├── 15. 输入与事件系统
├── 16. UI Kit 组件系统
├── 17. 原生平台能力
├── 18. 开发者工具
├── 19. 调试与实时干预
├── 20. 自动化测试系统
├── 21. 录制与时间旅行回放
├── 22. 日志与可观测性
├── 23. AI Agent / MCP 接口
├── 24. Node.js 兼容系统
├── 25. 跨平台适配
├── 26. 性能与基准测试
├── 27. 构建、发布与持续集成
└── 28. 架构治理与功能追溯
~~~

## 02 用户工作空间与桌面系统

[Linux 桌面主页](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/crates/cavetto-desktop-host/HOME.md)允许用户组合应用面板。[Foundation 阅读桌](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/apps/foundation/README.md)将阅读器、暂存板和文件管理器放在同一工作区。

~~~text
Cavetto Workspace
├── 工作区
│   ├── 启动到指定应用
│   ├── 恢复上次视图
│   ├── 返回上个视图
│   ├── 切换应用
│   ├── 关闭应用
│   ├── 切换顶部标签与侧栏
│   ├── 固定或收起暂存板
│   ├── 键盘焦点导航
│   ├── 重置布局
│   ├── 安全恢复启动
│   └── 隔离异常安装记录与保存回执
├── 主页 · 面板管理
│   ├── 最近文件
│   ├── RSS 头条
│   ├── 打开来源应用
│   ├── 添加面板
│   ├── 复制面板
│   ├── 前移
│   ├── 后移
│   ├── 标准尺寸
│   ├── 宽版
│   ├── 紧凑版
│   ├── 隐藏
│   ├── 重新显示
│   ├── 移除
│   └── 恢复默认面板
├── 主页 · 布局与授权
│   ├── 预览草稿
│   ├── 返回编辑
│   ├── 丢弃草稿
│   ├── 保存布局
│   ├── 恢复上一版
│   ├── 按资料库和皮肤独立保存
│   ├── 导出 .home.json
│   ├── 导入并预览
│   ├── 单独授权文件计数
│   ├── 单独授权未读数
│   ├── 撤销计数共享
│   ├── 损坏布局回退
│   └── 重试启动面板
├── 阅读桌
│   ├── 切换阅读器、暂存板和文件管理器
│   ├── 顶部标签
│   ├── 侧栏
│   ├── 单窗格
│   ├── 双面板 Deck
│   ├── 上一篇与下一篇
│   ├── 文章分页
│   ├── 阅读进度动效
│   ├── 文章收集
│   ├── 轮换或删除收藏
│   ├── 请求另存
│   ├── 选择 Documents 或 Archive
│   ├── 取消选择
│   ├── 查看保存进度
│   ├── 中止保存
│   ├── 文件列表
│   ├── 保存回执
│   └── 存储统计与缓存清理
├── Shell 外壳系统
│   ├── 顶部标签导航
│   ├── 侧边栏导航
│   ├── 切换单窗口与双面板
│   ├── 切换或关闭应用
│   ├── 返回上一视图
│   ├── 恢复工作区
│   └── 安全启动
├── Skin 皮肤系统
│   ├── 切换皮肤
│   ├── 为不同资料库和皮肤分别保存布局
│   └── 恢复异常布局
├── 原型中的首页
│   ├── 应用启动入口
│   ├── 最近使用记录
│   ├── 运行状态
│   ├── 活跃和已安装应用数量
│   ├── JS 引擎与 UI 渲染后端
│   ├── 控制服务状态
│   └── 最近保存记录
├── 原型中的导航与皮肤
│   ├── 胶囊导航
│   ├── 移动端底部导航
│   ├── 默认胶囊皮肤
│   ├── Split Deck 双面板皮肤
│   └── TV Focus 电视焦点皮肤
├── 原型中的 Surface 独立功能面板
│   ├── 画布内嵌
│   ├── 浮动抽屉
│   ├── 底部弹出面板
│   ├── 独立迷你窗口
│   ├── 挂载与卸载
│   └── 固定与收起
└── 全局操作
    ├── 命令搜索面板
    ├── 键盘快捷键
    ├── 快速页面切换
    ├── 焦点导航
    ├── 操作通知
    ├── 任务状态提示
    └── 安全恢复模式
~~~

## 03 六大内置应用

[桌面工作区说明](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/product/features/FTR-ECO-002-desktop-workspace.md)覆盖以下六个应用。网络、音频、投屏和朗读等操作还受系统服务和设备条件限制。

### 3.1 [File Manager 文件管理器](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/crates/cavetto-desktop-host/FILES.md)

~~~text
File Manager 文件管理器
├── 文件管理器 · 本地
│   ├── 浏览目录
│   ├── 返回上层
│   ├── 递归搜索文件名
│   ├── 刷新
│   ├── 文本预览
│   ├── 二进制十六进制预览
│   ├── 新建目录
│   ├── 保存剪贴板文本
│   ├── 重命名
│   ├── 复制文件或文件夹
│   ├── 移动文件或文件夹
│   ├── 粘贴到当前位置
│   ├── 粘贴到指定目录
│   ├── 拒绝覆盖同名文件
│   ├── 确认删除文件或空目录
│   └── 发送文件到暂存板
├── 文件管理器 · WebDAV
│   ├── 连接远端集合
│   ├── 逐层浏览
│   ├── 限量预览
│   ├── 下载
│   ├── 上传并核对创建结果
│   ├── 按服务器能力新建目录
│   ├── 复制文件
│   ├── 移动文件
│   ├── 重命名文件
│   ├── 确认删除文件
│   ├── 检查版本标识和目标冲突
│   └── 将远端字幕发送到当前视频会话
└── 受控保存
    ├── 选择目标位置
    ├── Documents 文档
    ├── Archive 归档
    ├── 创建保存任务
    ├── 查看进度
    ├── 取消保存
    ├── 完整性校验
    └── 查看保存回执
~~~

### 3.2 [Feed Reader 订阅阅读器](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/crates/cavetto-desktop-host/FEEDS.md)

~~~text
Feed Reader 订阅阅读器
├── 订阅阅读器 · 订阅
│   ├── 本地文件订阅
│   ├── 公开 HTTPS 订阅
│   ├── RSS
│   ├── Atom
│   ├── JSON Feed 1 / 1.1
│   ├── 取消订阅
│   ├── 订阅分组
│   ├── 取消分组
│   ├── 按文件夹阅读
│   ├── 未读计数
│   ├── 查看刷新错误
│   ├── 单源刷新
│   ├── 分组刷新
│   ├── 全量刷新
│   ├── 失败重试
│   └── 恢复本地缓存
├── 订阅阅读器 · 文章
│   ├── 按来源浏览
│   ├── 全部文章
│   ├── 已保存文章
│   ├── 搜索标题和正文
│   ├── 仅显示未读
│   ├── 阅读并记住位置
│   ├── 标记已读
│   ├── 标记未读
│   ├── 当前筛选结果全部已读
│   ├── 保存离线快照
│   ├── 移除离线快照
│   └── 发送文章到暂存板
├── 订阅阅读器 · OPML
│   ├── 本地预览
│   ├── 跳过重复及无效来源
│   ├── 导入并抓取
│   ├── 取消导入
│   └── 导出公开订阅列表
└── 阅读桌中的文章导航
    ├── 上一篇与下一篇
    ├── 阅读分页
    └── 阅读进度
~~~

### 3.3 [Staging Board 暂存板](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/product/features/FTR-ECO-002-desktop-workspace.md#staging-board)

~~~text
Staging Board 暂存板
├── 暂存板 · 收集与整理
│   ├── 输入文本草稿
│   ├── 暂存文本
│   ├── 单次粘贴
│   ├── 主动开启剪贴板文本采集
│   ├── 隐藏或失焦即停止采集
│   ├── 接收文章与来源标识
│   ├── 接收文件引用
│   ├── 接收书摘
│   ├── 置顶防淘汰
│   ├── 取消置顶
│   ├── 移除条目
│   ├── 打开对应查看器
│   └── 验证文件是否变化
├── 暂存板 · 保存与交换
│   ├── 通过文件管理器另存副本
│   ├── 请求取消保存
│   ├── 重新查看保存回执
│   ├── 核对目标文件
│   ├── 导出置顶文本到 .board.json
│   └── 手动导入并合并置顶文本
└── 暂存内容与状态
    ├── 草稿保存
    ├── 图片和视频引用
    ├── 来源信息保存
    ├── 条目浏览与计数
    ├── 容量管理
    └── 跨应用资源传递
~~~

### 3.4 [Image Library 图片库](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/crates/cavetto-desktop-host/LIBRARIES.md)

~~~text
Image Library 图片库
├── 图片库 · 浏览与分类
│   ├── JPEG / PNG / GIF / WebP / BMP
│   ├── 缩略图分页
│   ├── 查看尺寸和大小
│   ├── 查看相机、镜头、曝光和拍摄日期
│   ├── 按方向显示
│   ├── 相册
│   ├── 集合
│   ├── 标签
│   ├── 收藏
│   ├── 按路径、标签及元数据检索
│   ├── 隐藏
│   ├── 查看隐藏图片
│   └── 恢复显示
└── 图片库 · 无损编辑
    ├── 旋转
    ├── 镜像
    ├── 居中方形裁剪
    ├── 黑白效果
    ├── 亮度调整
    ├── 重置编辑
    ├── 预览
    ├── 按原始分辨率导出 PNG
    ├── 保护原图和现有目标
    └── 将原图发往暂存板
~~~

### 3.5 [Video Player 视频播放器](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/crates/cavetto-desktop-host/VIDEO.md)

~~~text
Video Player 视频播放器
├── 视频播放器 · 播放
│   ├── 扫描与刷新本地视频
│   ├── 使用 mpv 播放
│   ├── 接收文件管理器选片
│   ├── 暂存视频引用
│   ├── 播放队列去重
│   ├── 上移
│   ├── 移出队列
│   ├── 开始队列
│   ├── 自动连播
│   ├── 暂停
│   ├── 继续
│   ├── 停止
│   ├── 拖动进度
│   ├── 快进或后退十秒
│   ├── 重新播放
│   ├── 全屏
│   ├── 0.5 至 2 倍速
│   ├── 断点续播
│   └── 文件变化后重置进度
├── 视频播放器 · 音轨与字幕
│   ├── 切换音轨
│   ├── 选择音频设备
│   ├── 查看实际输出后端
│   ├── 切换字幕轨
│   ├── 本地 SRT / WebVTT
│   ├── 从网址添加字幕
│   ├── 接收授权 WebDAV 字幕
│   └── 播放会话变更时使旧字幕请求失效
├── 视频播放器 · 联网与投屏
│   ├── 公开 HTTPS 单文件下载后播放
│   ├── 取消下载
│   ├── 清理会话临时文件
│   ├── 可选 Google Cast 设备发现
│   ├── 选择接收器
│   ├── 投放公开 HTTPS MP4
│   ├── 刷新状态
│   ├── 远程播放
│   ├── 暂停
│   ├── 快进十秒
│   └── 停止
└── 本地视频格式
    ├── MP4
    ├── M4V
    ├── MOV
    ├── MKV
    ├── WebM
    ├── AVI
    ├── OGV
    ├── MPEG
    └── MPG
~~~

### 3.6 [Books 电子书阅读器](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/crates/cavetto-desktop-host/LIBRARIES.md)

~~~text
Books 电子书阅读器
├── 电子书 · 阅读
│   ├── 本地书架
│   ├── 打开纯文本
│   ├── Markdown
│   ├── HTML
│   ├── 无加密 EPUB 文本
│   ├── 保存上次选择
│   ├── 目录导航
│   ├── 前后翻页及章节导航
│   ├── 段落定位
│   ├── 字号调整
│   ├── 衬线字体
│   ├── 纸张样式
│   └── 循环搜索正文和笔记
└── 电子书 · 批注与朗读
    ├── 添加或取消书签
    ├── 添加或取消高亮
    ├── 保存笔记
    ├── 删除笔记
    ├── 从批注跳回原文
    ├── 按内容版本保留阅读记录
    ├── 将带来源、章节、段落号的书摘发送到暂存板
    ├── 调用系统语音朗读当前段落
    └── 停止朗读
~~~

## 04 应用管理与应用生态

[Core 安装与恢复说明](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/crates/cavetto-core/README.md)描述了受信软件包的导入、验证和激活。安装包验证通过不会自动获得运行任意第三方代码的权限。

~~~text
Apps
├── 身份与运行
│   ├── 应用身份
│   ├── 安装身份
│   ├── 不可变发布版本
│   ├── 逻辑实例
│   ├── 执行代次
│   ├── 主体绑定
│   ├── 挂载标识
│   ├── 任务归属
│   ├── 每代串行工作队列
│   ├── 队列满时拒绝提交
│   ├── 超时处理
│   ├── 过期结果丢弃
│   └── 退役时释放租约与挂载
├── 安装与版本
│   ├── 清单打包
│   ├── 文件或内存导入
│   ├── 校验可信摘要
│   ├── 校验 Ed25519 签名
│   ├── 固定发布者
│   ├── 同版本内容冲突检查
│   ├── 契约版本匹配
│   ├── 安装期依赖
│   ├── 启动期依赖
│   ├── 按需依赖
│   ├── 可选与推荐依赖
│   ├── 提供方优先排序
│   ├── 循环检测
│   ├── 候选版本预备
│   ├── 试启动
│   ├── 原子切换
│   ├── 失败或中断回滚
│   ├── 显式回滚
│   ├── 数据迁移
│   ├── 撤销软件包
│   └── 重装并重置授权
├── 应用列表与详情（原型）
│   ├── 已安装
│   ├── 运行中
│   ├── 空闲
│   ├── 已挂起
│   ├── 版本与发布者
│   ├── 权限管理
│   └── 存储与资源
├── 身份对应关系
│   ├── Application 应用
│   ├── Installation 安装
│   ├── Release 版本
│   ├── Instance 实例
│   ├── Generation 执行代次
│   ├── Subject 权限主体
│   └── Publisher 发布者
├── 生命周期管理
│   ├── 启动
│   ├── 前台运行
│   ├── 后台运行
│   ├── 挂起
│   ├── 恢复
│   ├── 关闭
│   ├── 终止
│   ├── 资源释放
│   └── 过期实例清理
├── 更新管理
│   ├── 预备安装
│   ├── 兼容检查
│   ├── 试运行
│   ├── 原子激活
│   ├── 代次切换
│   ├── 模块热更新
│   ├── 完整重载
│   ├── 数据迁移
│   ├── 失败恢复
│   └── 版本回滚
├── 资源管理
│   ├── 独立任务队列
│   ├── 队列容量限制
│   ├── 执行超时
│   ├── 应用缓存清理
│   ├── CPU 使用量与配额展示（原型）
│   ├── 内存使用量与预算展示（原型）
│   └── 应用并发数量设置（原型）
└── 卸载管理
    ├── 保留应用数据
    ├── 删除应用数据
    ├── 保留个人文件
    ├── 权限回收
    ├── 租约失效
    ├── 软件包撤销
    └── 重新安装
~~~

## 05 应用间协作与数据交换

[Core 协作机制](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/runtime-and-core.md)分别管理操作、资源引用和访问租约。得到文件引用后，接收方仍需检查授权和资源版本。

~~~text
Application Ecosystem
├── 服务声明与解析
│   ├── 应用能力声明
│   ├── 服务提供方注册
│   ├── 提供方选择
│   ├── 契约版本匹配
│   ├── 安装时依赖
│   ├── 启动时依赖
│   ├── 按需依赖
│   ├── 可选依赖
│   └── 推荐依赖
├── 访问控制
│   ├── Operation 跨应用操作
│   ├── ResourceRef 资源引用
│   ├── Lease 访问租约
│   ├── 授权
│   ├── 使用
│   ├── 到期
│   ├── 撤销
│   └── 释放
├── 数据传递
│   ├── 小型内容直接传递
│   ├── 大型资源分块读取
│   ├── 不可变资源副本
│   ├── 资源版本检查
│   └── 取消传输
├── 跨应用交换
│   ├── 声明操作与契约
│   ├── 查找提供方
│   ├── 资源引用
│   ├── 授予或撤销租约
│   ├── 内联传递
│   ├── 不可变副本分块读取
│   ├── 检查有效期与版本
│   ├── 释放资源
│   ├── 委托一次性保存
│   ├── 受控目的地选择
│   ├── 任务取消
│   ├── 校验文件长度和摘要
│   └── 中断后核对
├── 应用界面组合
│   ├── 独立面板
│   ├── 嵌入式面板
│   ├── 双面板协作
│   └── 面板生命周期
└── 跨应用工作流
    ├── 阅读器 → 暂存板
    ├── 暂存板 → 文件管理器
    ├── 文件管理器 → 视频播放器
    ├── 文件管理器 → 暂存板
    ├── 图片库 → 暂存板
    ├── 电子书 → 暂存板
    └── WebDAV → 视频字幕
~~~

## 06 存储、权限与网络

[平台能力与网关规范](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/capability-and-platform.md)将应用授权和系统许可分开检查。硬件项列出可探测的能力，各设备可能返回不可用或不支持。

~~~text
Storage & Security
├── System 系统空间
│   ├── 系统元数据
│   ├── 安装记录
│   ├── 系统缓存
│   └── 系统配置
├── App Sandbox 应用私有空间
│   ├── 私有数据
│   ├── 独立缓存
│   ├── 应用状态
│   └── 隔离目录
├── Cavetto Home 用户个人空间
│   ├── 用户文件
│   ├── 文档
│   ├── 归档
│   ├── 文件导出
│   └── 卸载数据保护
├── 存储管理
│   ├── 数据迁移
│   ├── 数据完整性检查
│   ├── 异常数据隔离
│   ├── 启动恢复
│   ├── Web OPFS
│   └── IndexedDB 后备存储
├── 存储与恢复
│   ├── System 系统元数据
│   ├── App Sandbox 应用私有空间
│   ├── Cavetto Home 用户文件区
│   ├── 分区用量
│   ├── 清理可再生缓存
│   ├── 导出用户文件并校验
│   ├── 卸载保留应用数据
│   ├── 卸载删除应用数据
│   ├── 两种卸载都保留用户文件
│   ├── 启动时隔离损坏记录
│   └── 宿主目录同步〔六端均不支持〕
├── 平台与权限
│   ├── 能力注册
│   ├── 默认拒绝
│   ├── 权限请求
│   ├── 授权范围
│   ├── 持久化授权
│   ├── 拒绝
│   ├── 撤销
│   ├── 不支持状态
│   ├── 操作系统许可独立检查
│   ├── 后台释放资源
│   ├── 区分支持、可用、授权和观测状态
│   ├── 环境快照
│   ├── 窗口与显示
│   ├── 电源与生命周期
│   ├── 地区与语言
│   ├── 网络连接
│   └── 有界事件流
├── 系统服务和硬件探测〔按设备、平台和许可判断〕
│   ├── 应用存储
│   ├── 文件选择器
│   ├── 安全凭据
│   ├── 剪贴板
│   ├── 通知
│   ├── 系统健康状态
│   ├── 摄像头
│   ├── 音频
│   ├── 蓝牙
│   ├── 近场通信 NFC
│   ├── 传感器
│   └── 定位
├── 网络访问
│   ├── HTTP 与 HTTPS
│   ├── 校验协议、主机、端口、路径和方法
│   ├── 每次重定向重新授权
│   ├── 隔离本地及私网地址
│   ├── 限制跨源凭据转发
│   ├── 流式读写与容量限制
│   ├── 请求取消
│   └── 审计脱敏
├── 权限范围与审计
│   ├── 仅允许一次
│   ├── 当前会话授权
│   ├── 当前代次授权
│   ├── 权限范围限制
│   ├── 权限审计
│   ├── 操作系统权限检查
│   └── 不支持能力识别
└── 网络网关细项
    ├── 域名授权
    ├── 端口、路径和请求方法限制
    ├── 本地回环保护
    ├── 跨域凭据保护
    ├── 流式传输
    ├── 响应大小限制
    ├── 连接池复用
    └── 敏感信息脱敏
~~~

## 07 活动中心与任务管理

原型用 Activity 汇总任务和回执。取消请求与最终结果分开记录，中断后可通过目标文件和摘要核对结果。

~~~text
Activity
├── 当前任务
│   ├── 创建任务
│   ├── 等待
│   ├── 准备
│   ├── 提交
│   ├── 验证
│   ├── 完成
│   ├── 失败
│   ├── 取消
│   └── 中断恢复
├── 保存回执
│   ├── 回执列表
│   ├── 回执详情
│   ├── 任务 ID
│   ├── 归属应用
│   ├── 结果状态
│   ├── 保存位置
│   ├── 文件名称
│   ├── 文件大小
│   ├── SHA-256 摘要
│   └── 保存时间
├── 运行异常
│   ├── 异常记录
│   ├── 中断记录
│   ├── 恢复记录
│   └── 数据一致性检查
└── 权限审计
    ├── 权限请求记录
    ├── 授权记录
    ├── 拒绝记录
    ├── 撤销记录
    ├── 请求主体
    ├── 请求能力
    └── 操作时间
~~~

## 08 系统设置全部功能

以下七类设置来自 [HTML 原型](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/design-system/prototypes/cavetto-core-gui.html)。部分条目只显示当前值，切换控件的演示效果仅限于原型。

~~~text
Settings
├── Settings 1 · 通用
│   ├── 中文或英文
│   ├── 恢复上次工作区或总是打开首页
│   ├── 查看默认阅读器
│   ├── 查看默认文件管理器
│   └── 查看默认暂存板
├── Settings 2 · 外观与交互
│   ├── 主题切换
│   ├── 进入皮肤管理
│   ├── 紧凑、默认、大号字体
│   ├── 减弱动态效果
│   ├── 当前输入方式
│   └── 快捷键说明
├── Settings 3 · 运行时与资源
│   ├── 查看脚本引擎
│   ├── 查看渲染后端
│   ├── 总内存预算
│   ├── 处理器配额
│   └── 并发应用上限
├── Settings 4 · 隐私与安全
│   ├── 每次询问或仅本次会话
│   ├── 剪贴板可见性限制
│   ├── 默认阻断网络访问
│   └── 查看可信发布者
├── Settings 5 · 存储与数据
│   ├── 系统空间用量
│   ├── 应用私有空间用量
│   ├── 用户文件用量
│   ├── 查看存储后端
│   ├── 查看目录同步不支持提示
│   └── 清理系统和应用缓存
├── Settings 6 · 服务与连接
│   ├── 控制服务随宿主启动
│   ├── 本地或流式 HTTP 传输
│   ├── 默认远端角色
│   └── 查看允许来源
└── Settings 7 · 关于与恢复
    ├── 宿主环境
    ├── 脚本引擎
    ├── 图形后端
    ├── 进入安全恢复
    └── 恢复正常
~~~

主题可切换深色和浅色。隐私策略提供每次询问与会话授权。服务连接可选择本地 `stdio` 或 `stdio + Streamable HTTP`，远程角色下拉选项为 Observer 和 Owner。

## 09 控制中心与开发者工具

[开发运行时控制面](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/dev-runtime-control-plane.md)由命令行、MCP 和测试 SDK 共用。下列调试操作受租约角色、引擎和平台支持范围限制，WASI Worker 不提供原生暂停调试。

~~~text
Control
├── Server 服务管理
│   ├── 启动服务
│   ├── 停止服务
│   ├── 监听地址
│   ├── 端口信息
│   ├── 连接状态
│   ├── Token 认证
│   ├── Observer 观察者
│   ├── Controller 控制者
│   └── Owner 所有者
├── MCP 管理
│   ├── 启用与关闭
│   ├── 端点地址
│   ├── 本地 stdio
│   ├── 远程 HTTP
│   ├── 访问控制
│   └── 工具列表
├── Runtime Inspector 运行时检查
│   ├── 应用身份检查
│   ├── JS 对象树
│   ├── 对象懒加载
│   ├── 分页检查
│   ├── 循环引用处理
│   ├── 敏感字段脱敏
│   ├── 状态历史
│   ├── 状态差异
│   ├── Solid 组件检查
│   ├── 响应式状态检查
│   ├── Redux Store
│   ├── Redux Action
│   └── Redux 状态差异
├── UI Inspector 界面检查
│   ├── Scene 节点树
│   ├── 元素查询
│   ├── 节点定位
│   ├── 几何边界
│   ├── 布局信息
│   ├── 样式信息
│   ├── 节点状态
│   ├── 父子关系
│   ├── 焦点状态
│   ├── 命中测试
│   ├── 源码定位
│   ├── 实际帧捕获
│   └── 带标注截图
├── JavaScript Debugger
│   ├── 调试目标发现
│   ├── 设置断点
│   ├── 暂停执行
│   ├── 恢复执行
│   ├── 单步进入
│   ├── 单步跳过
│   ├── 单步跳出
│   ├── 调用栈
│   ├── 作用域检查
│   ├── 局部变量
│   ├── 修改变量
│   ├── 表达式求值
│   ├── Source Map
│   └── 调试快照
├── Live Development 实时开发
│   ├── 在线执行 JavaScript
│   ├── 在线修改状态
│   ├── 动态 Hook
│   ├── 动态函数替换
│   ├── Fake 模拟依赖
│   ├── 模拟数据注入
│   ├── 干预记录
│   ├── 干预撤销
│   ├── 状态回滚
│   ├── 模块热更新
│   └── 应用完整重载
├── Logs & Traces
│   ├── 结构化日志
│   ├── 函数调用跟踪
│   ├── 依赖调用跟踪
│   ├── 异步调用跟踪
│   ├── 因果关系链
│   ├── 时间跨度
│   ├── 操作回执
│   ├── 性能采样
│   └── 诊断查询
└── 后台作业
    ├── 提交任务
    ├── 查询状态
    ├── 作业列表
    ├── 取消作业
    ├── 等待结果
    ├── 批量操作
    ├── 增量事件订阅
    ├── 事件读取
    └── 取消订阅
~~~

## 10 核心运行时与渲染系统

[脚本运行时](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/runtime-and-core.md)执行应用代码，[Scene](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/scene-and-host.md)提交场景变更，[GPUI 后端](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/gpui-backend.md)负责布局、绘制和输入。调试时可分别检查事件是否送达、场景是否提交以及帧是否绘制。

~~~text
Cavetto Runtime
├── SpiderMonkey
│   ├── 原生 mozjs
│   ├── WASI Worker
│   ├── JavaScript 执行
│   ├── 源码加载
│   ├── Stencil 编译缓存
│   ├── 运行时隔离
│   ├── 工作线程
│   ├── Rust 能力桥接
│   └── 调试器集成
├── SolidJS 2
│   ├── TSX
│   ├── Universal Renderer
│   ├── 响应式 Signal
│   ├── 组件生命周期
│   ├── 列表渲染
│   ├── 条件渲染
│   └── 状态更新
├── Redux Toolkit
│   ├── 独立 Store
│   ├── Action 分发
│   ├── Reducer
│   ├── Listener Middleware
│   ├── 状态快照
│   ├── 状态差异
│   └── 网络网关集成
├── Scene 场景系统
│   ├── 持久场景树
│   ├── 创建节点
│   ├── 插入节点
│   ├── 删除节点
│   ├── 文本修改
│   ├── 属性修改
│   ├── 事件修改
│   ├── 批量事务
│   ├── 原子提交
│   ├── 失败回滚
│   └── 场景版本管理
├── GPUI 渲染后端
│   ├── 布局计算
│   ├── 窗口渲染
│   ├── 文本渲染
│   ├── 节点状态保持
│   ├── 可见性计算
│   ├── 裁剪
│   ├── 几何投影
│   ├── 语义投影
│   ├── 离屏渲染
│   ├── 合成图层
│   ├── 纹理池
│   ├── 二维变换
│   ├── 内容模糊
│   ├── 背景模糊
│   └── 图层混合
└── 输入与事件
    ├── 鼠标点击
    ├── 双击
    ├── 指针移动
    ├── 键盘输入
    ├── 文本输入
    ├── 触摸
    ├── 滚动
    ├── 拖动
    ├── 滑动
    ├── 长按
    ├── 焦点管理
    ├── 命中测试
    ├── 事件注册
    ├── 监听器替换
    ├── 监听器销毁
    ├── 双向事件桥
    └── 事件提交与帧完成确认
~~~

## 11 动画与动效系统

[动效规范](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/motion.md)区分动画控制、求解、目标绑定与组合。下列分支同时列出规范中的设计能力和检查工具，实际运行效果需结合宿主显示快照判断。

~~~text
Motion Engine
├── 动画控制
│   ├── Timeline 时间轴
│   ├── State Machine 状态机
│   ├── Signal Driver 信号驱动
│   └── Interactive Driver 交互驱动
├── 动画求解
│   ├── 弹簧物理动画
│   ├── 缓动
│   ├── 关键帧
│   ├── 属性插值
│   ├── 动画轨道
│   └── 属性混合
├── 布局与过渡
│   ├── 布局动画
│   ├── FLIP
│   ├── 进入动画
│   ├── 退出动画
│   ├── 共享元素
│   └── 过渡会话
├── 动画检查
│   ├── 动画列表
│   ├── 动画轨道检查
│   ├── Motion Graph
│   ├── 动画快照
│   ├── 显示状态快照
│   ├── 轨迹记录
│   ├── 运行状态对比
│   └── 动效评估报告
└── 动画测试
    ├── 虚拟时钟
    ├── 时钟重置
    ├── 时间推进
    ├── 单帧执行
    ├── 确定性回放
    ├── 手势轨迹回放
    └── 动效断言
~~~

## 12 全部 81 个 UI 组件

按 [UI Kit 注册表](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/packages/ui-kit/registry.json)的分组和组件名称列出。用英文名可在[组件目录](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/ui-kit/COMPONENT_CATALOG.md)中查找对应条目。

~~~text
Cavetto UI Kit
├── 基础（18）
│   ├── Alert 警告
│   ├── AspectRatio 宽高比
│   ├── Avatar 头像
│   ├── Badge 徽章
│   ├── Breadcrumb 面包屑
│   ├── Button 按钮
│   ├── ButtonGroup 按钮组
│   ├── Card 卡片
│   ├── Direction 方向
│   ├── Empty 空状态
│   ├── Item 列表项
│   ├── Kbd 键盘提示
│   ├── Marker 标记
│   ├── Progress 进度条
│   ├── Separator 分隔线
│   ├── Skeleton 骨架屏
│   ├── Spinner 加载指示
│   └── Typography 排版
├── 输入（14）
│   ├── Checkbox 复选框
│   ├── Field 表单字段
│   ├── Input 输入框
│   ├── InputGroup 输入组
│   ├── InputOTP 验证码输入
│   ├── Label 标签
│   ├── NativeSelect 原生选择
│   ├── Questionnaire 问卷
│   ├── RadioGroup 单选组
│   ├── Slider 滑块
│   ├── Switch 开关
│   ├── Textarea 多行输入
│   ├── Toggle 切换按钮
│   └── ToggleGroup 切换组
├── 集合与导航（8）
│   ├── Accordion 手风琴
│   ├── Collapsible 折叠面板
│   ├── Combobox 组合选择
│   ├── Command 命令面板
│   ├── Menubar 菜单栏
│   ├── NavigationMenu 导航菜单
│   ├── Select 选择器
│   └── Tabs 标签页
├── 浮层（10）
│   ├── AlertDialog 警告对话框
│   ├── ContextMenu 上下文菜单
│   ├── Dialog 对话框
│   ├── Drawer 抽屉
│   ├── DropdownMenu 下拉菜单
│   ├── HoverCard 悬停卡片
│   ├── Popover 弹出层
│   ├── Sheet 面板
│   ├── Toast 消息通知
│   └── Tooltip 提示气泡
├── 数据与内容（16）
│   ├── Attachment 附件
│   ├── Bubble 气泡
│   ├── Calendar 日历
│   ├── Carousel 轮播
│   ├── Chart 图表
│   ├── CodeBlock 代码块
│   ├── DataTable 数据表格
│   ├── DatePicker 日期选择
│   ├── Message 消息
│   ├── MessageScroller 消息滚动
│   ├── Pagination 分页
│   ├── Resizable 尺寸调整
│   ├── ScrollArea 滚动区域
│   ├── Sidebar 侧边栏
│   ├── Table 表格
│   └── Trace 跟踪展示
├── 动效（5）
│   ├── Animated 动画
│   ├── AnimatedPresence 进出场动画
│   ├── MotionGroup 动效组
│   ├── SharedElement 共享元素
│   └── Transition 过渡
├── 桌面（5）
│   ├── SplitPane 分割窗口
│   ├── StatusBar 状态栏
│   ├── TitleBar 标题栏
│   ├── Toolbar 工具栏
│   └── TreeView 树形视图
└── 移动端（5）
    ├── ActionSheet 操作面板
    ├── BottomSheet 底部面板
    ├── BottomTabBar 底部导航
    ├── SafeArea 安全区域
    └── TopBar 顶栏
~~~

## 13 测试、录制与证据系统

[测试与证据规范](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/evidence-replay-and-testing.md)区分严格回放和实验分支。模拟输入、故障注入与真实宿主的输入及渲染证据分别记录。

~~~text
Testing & Evidence
├── 自动化测试
│   ├── Fixture 测试数据
│   ├── Stub
│   ├── Fake
│   ├── Mock
│   ├── Spy
│   ├── 测试 Hook
│   ├── 依赖替换
│   ├── 路由导航
│   ├── 深链接测试
│   ├── 场景脚本
│   ├── 多结果断言
│   ├── 独立回放
│   ├── 回归测试
│   ├── 测试暂停
│   ├── 测试恢复
│   ├── 测试中止
│   ├── 测试重试
│   └── 首次失败保留
├── 故障注入
│   ├── I/O 超时
│   ├── 写锁竞争
│   ├── 网络 503
│   ├── 依赖异常
│   ├── 模拟响应
│   ├── 状态异常
│   └── 组合故障
├── 录制与时间旅行
│   ├── 开始录制
│   ├── 停止录制
│   ├── 录制列表
│   ├── 录制详情
│   ├── 事件写入
│   ├── 创建独立回放环境
│   ├── 时间定位
│   ├── 单步回放
│   ├── 向前与回退
│   ├── 状态分歧检查
│   ├── 场景差异检查
│   ├── 假设分支实验
│   ├── 失败步骤缩减
│   └── 关闭回放
├── 视觉回归
│   ├── 实际窗口截图
│   ├── 离屏渲染截图
│   ├── 标注截图
│   ├── Golden 基准图
│   ├── 像素比较
│   ├── 差异图
│   ├── 基准更新
│   └── 几何断言
├── 生成式与压力测试
│   ├── 随机操作探索
│   ├── 属性测试
│   ├── 模型测试
│   ├── 组合测试
│   ├── 负载测试
│   ├── 并发测试
│   ├── 峰值测试
│   ├── 长时间稳定性测试
│   └── 容量测试
├── 覆盖率
│   ├── 行为覆盖记录
│   ├── 功能覆盖报告
│   ├── 未覆盖项
│   ├── 部分验证项
│   └── 验证来源追溯
└── Evidence Store 证据库
    ├── SQLite 持久化
    ├── 事件记录
    ├── 调用跨度
    ├── 因果关系
    ├── 观测快照
    ├── 截图产物
    ├── 日志产物
    ├── 内容摘要
    ├── 增量读取
    └── Flight Recorder 环形记录
~~~

### 开发示例与验证应用

[示例应用](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/apps)用于开发和回归验证，单独列在这里。

~~~text
示例应用
├── Solid 基础示例
│   ├── 计数器
│   ├── 点击事件
│   ├── 主题切换
│   ├── 列表窗口移动
│   ├── 千行反序排列
│   └── 折叠列表
├── Solid 设置示例
│   ├── 端点配置
│   ├── 环境选择
│   ├── 结构化证据开关
│   ├── 自动重试
│   ├── 配置附件
│   ├── 保存与失败重试
│   ├── 重置确认
│   ├── 维护日期
│   ├── 审计表格分页
│   ├── 延迟图表
│   ├── 跟踪记录
│   └── 相机与文件选择器探测
├── Redux 设置示例
│   ├── 主题切换
│   ├── 网络端点
│   ├── 环境选择
│   ├── 遥测开关
│   ├── 重试次数
│   ├── 故障提示
│   ├── 保存与重试
│   ├── 状态重置
│   └── 异步返回顺序竞争演示
└── UI Kit 展示
    └── Solid 组件展示与交互验证
~~~

## 14 AI Agent 与 MCP 工具系统

按 [MCP 工具清单](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/crates/cavetto-dev-mcp/src/lib.rs)中 `mcp_tools_manifest` 的接口前缀分组。每行保留完整调用名，可直接在仓库内搜索。工具注册只反映接口存在，执行前仍需检查目标能力与授权。

~~~text
01 会话 · session（3）
├── session.status  查看会话和目标状态
├── session.lease.acquire  获取或检查分级租约
└── session.capabilities  查看目标调试能力清单
~~~

~~~text
02 应用 · app（8）
├── app.status  查看应用身份及预览地址
├── app.reload  重新载入应用
├── app.update.status  查看更新状态和热更新条件
├── app.update.validate  验证构建产物摘要与兼容性
├── app.update.reload  全量重载并推进代次
├── app.update.module  应用模块补丁或转为全量重载
├── app.update.receipts  查询更新回执
└── app.update.eval_bench  测量脚本求值延迟
~~~

~~~text
03 界面 · ui（8）
├── ui.observe  观测界面及语义树
├── ui.diff  对比结构与布局
├── ui.query  按标识、角色、名称或文本查询
├── ui.wait  等待指定界面或帧条件
├── ui.capture_frame  捕获实际窗口帧
├── ui.trajectory  回放确定性输入轨迹
├── ui.inspect_node  检查盒模型、样式和源码位置
└── ui.hit_test_inspect  只读检查坐标命中候选
~~~

~~~text
04 宿主 · host（1）
└── host.input  按坐标或目标分发真实输入并返回阶段回执
~~~

~~~text
05 框架 · framework（1）
└── framework.invoke  直接调用框架事件处理器，绕过宿主输入
~~~

~~~text
06 截图 · capture（2）
├── capture.render  离屏渲染已提交场景
└── capture.annotated  捕获带布局边界和十字线的标注截图
~~~

~~~text
07 视觉基准 · golden（3）
├── golden.compare  对比基准图并保留差异证据
├── golden.diff  计算像素差异图
└── golden.update  更新基准图
~~~

~~~text
08 证据 · evidence（1）
└── evidence.artifact.read  读取证据文件内容
~~~

~~~text
09 对象检查 · inspect（4）
├── inspect.catalog  列出检查模块
├── inspect.read  读取对象摘要
├── inspect.expand  分页展开对象并脱敏
└── inspect.history  读取变更历史
~~~

~~~text
10 调试 · debug（12）
├── debug.targets.list  列出目标及引擎能力
├── debug.pause  请求暂停
├── debug.stack  查看调用栈、作用域和局部变量
├── debug.step_over  单步跳过
├── debug.step_into  单步进入
├── debug.step_out  单步跳出
├── debug.continue  恢复执行
├── debug.breakpoints.set  设置断点
├── debug.sourcemap.load  加载源码映射
├── debug.snapshot  捕获暂停快照
├── debug.set_variable  修改暂停栈帧变量
└── debug.eval_frame  在暂停栈帧计算表达式
~~~

~~~text
11 开发干预 · dev（6）
├── dev.eval  在授权开发会话中执行脚本
├── dev.hook.install  安装动态钩子
├── dev.hook.remove  移除钩子
├── dev.hook.list  查看钩子和调用次数
├── dev.fake.install  安装模拟依赖
└── dev.fake.remove  移除模拟依赖
~~~

~~~text
12 源码定位 · source（1）
└── source.lookup  界面节点与源码位置双向查询
~~~

~~~text
13 链路 · trace（1）
└── trace.query  查询关联事件和调用记录
~~~

~~~text
14 测试控制 · test_control（7）
├── test_control.fixture.load  加载测试数据
├── test_control.override.install  安装依赖替换或故障配置
├── test_control.route.navigate  通过指定入口导航
├── test_control.clock.set_mode  切换时钟模式
├── test_control.clock.reset  重置时钟和帧号
├── test_control.clock.advance  推进指定时间
└── test_control.clock.step_frame  向前推进一帧
~~~

~~~text
15 动效 · motion（9）
├── motion.list  列出轨道
├── motion.inspect  检查轨道、通道和会话
├── motion.snapshot  获取动效及显示快照
├── motion.graph  检查动效图与状态机
├── motion.trace  读取轨迹事件
├── motion.evaluate  评估动效断言
├── motion.report  保存评估报告
├── motion.compare  与基线快照比较
└── motion.replay  回放动效和手势轨迹
~~~

~~~text
16 场景 · scenario（1）
└── scenario.run  执行声明式场景并核验断言与证据
~~~

~~~text
17 能力 · capability（5）
├── capability.list  列出能力和权限状态
├── capability.grant  授予指定范围的访问权
├── capability.revoke  撤销授权并终止关联句柄
├── capability.invoke  调用已注册宿主能力
└── capability.network.request  通过网络网关发起请求
~~~

~~~text
18 生命周期 · lifecycle（1）
└── lifecycle.phase.set  设置应用前后台、挂起或结束阶段
~~~

~~~text
19 状态 · state（5）
├── state.register_provider  注册可编辑调试数据源
├── state.list  列出数据源和字段
├── state.read  读取脱敏字段与版本
├── state.edit  校验版本后编辑字段
└── state.dispatch  分发状态动作并回读
~~~

~~~text
20 测试数据 · fixture（3）
├── fixture.list  查看当前数据
├── fixture.apply  应用指定范围的数据
└── fixture.remove  移除数据
~~~

~~~text
21 模拟依赖 · mock（3）
├── mock.list  查看替换和调用历史
├── mock.install  安装模拟或故障
└── mock.remove  移除替换
~~~

~~~text
22 干预记录 · intervention（4）
├── intervention.list  列出干预记录
├── intervention.inspect  查看干预与回读结果
├── intervention.revoke  撤销活动干预
└── intervention.rollback  校验版本后回滚可逆修改
~~~

~~~text
23 测试运行 · test（10）
├── test.start  开始测试
├── test.attempt  创建首次或重试记录
├── test.step_begin  开始步骤
├── test.step_end  结束步骤并采集诊断
├── test.finish  结束测试
├── test.pause  在步骤边界暂停
├── test.resume  恢复运行
├── test.abort  中止并保留证据
├── test.list  列出测试
└── test.inspect  查看尝试、步骤和诊断
~~~

~~~text
24 运行预算 · runtime（2）
├── runtime.budgets.get  读取执行、并发、内存、步骤和输出预算
└── runtime.budgets.set  更新运行预算
~~~

~~~text
25 批处理 · operation（1）
└── operation.batch  按顺序执行可检查的步骤
~~~

~~~text
26 后台作业 · job（5）
├── job.submit  提交长任务
├── job.status  查询进度和回执
├── job.list  列出近期任务
├── job.cancel  请求取消并保留已有回执
└── job.wait  限时等待结果
~~~

~~~text
27 增量事件 · cursor（3）
├── cursor.subscribe  订阅事件游标
├── cursor.read  增量读取事件
└── cursor.unsubscribe  退订游标
~~~

~~~text
28 录制 · record（5）
├── record.start  开始录制
├── record.stop  停止并保存摘要
├── record.list  列出录制会话
├── record.inspect  查看清单、分段和条目
└── record.ingest  写入确定性边界事件
~~~

~~~text
29 回放 · replay（8）
├── replay.open  创建隔离回放会话
├── replay.seek  定位或回退
├── replay.step  单步前进
├── replay.inspect  查看状态和游标
├── replay.diff  检查状态或场景分歧
├── replay.fork  创建假设分支
├── replay.close  关闭回放
└── replay.shrink  缩减失败步骤
~~~

~~~text
30 覆盖率 · coverage（4）
├── coverage.record  记录有证据的覆盖项
├── coverage.report  生成覆盖报告
├── coverage.gaps  列出未覆盖和部分验证项
└── coverage.explain  解释覆盖证据来源
~~~

~~~text
31 诊断 · diagnostics（1）
└── diagnostics.query  跨证据库、场景和干预记录关联查询
~~~

~~~text
32 性能 · perf（4）
├── perf.record.start  开始计时采样
├── perf.snapshot  获取场景、资源和耗时分位数快照
├── perf.record.stop  停止并保存摘要
└── perf.diff  对比性能快照
~~~

~~~text
33 环形记录 · flight（3）
├── flight.configure  配置容量或清空
├── flight.status  查看占用和丢弃次数
└── flight.dump  保存记录为证据文件
~~~

~~~text
34 压力测试 · stress（1）
└── stress.run  运行并发负载和组合故障测试
~~~

~~~text
35 手势 · gesture（1）
└── gesture.trajectory  通过宿主发送带时间戳的指针、滑动、拖动、长按和滚动序列
~~~

~~~text
36 随机探索 · fuzz（1）
└── fuzz.explore  用固定随机种子探索界面并记录失败路径
~~~

~~~text
37 平台 · platform（1）
└── platform.matrix  查看六端能力矩阵与不支持项
~~~

~~~text
38 存储 · storage（5）
├── storage.usage  查看三空间用量
├── storage.cleanup  清理缓存或已卸载应用的保留数据
├── storage.export  导出并校验用户文件
├── storage.uninstall  按保留或删除应用数据策略卸载
└── storage.sync  查看目录同步状态〔六端均不支持〕
~~~

## 15 Node.js 兼容系统

[兼容台账](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/node-api-ledger.md)对照 Node.js v24.24.0 的 72 个内置模块。注册了同名接口不能证明行为兼容。这里采用[机器台账](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/evidence/node-api-ledger.json)的模块级状态。

~~~text
Node.js Compatibility
├── 部分实现（29）
│   ├── assert
│   ├── assert/strict
│   ├── async_hooks
│   ├── buffer
│   ├── constants
│   ├── crypto
│   ├── diagnostics_channel
│   ├── dns
│   ├── dns/promises
│   ├── events
│   ├── fs
│   ├── fs/promises
│   ├── http
│   ├── https
│   ├── net
│   ├── os
│   ├── path
│   ├── perf_hooks
│   ├── process
│   ├── querystring
│   ├── stream
│   ├── stream/promises
│   ├── string_decoder
│   ├── timers
│   ├── timers/promises
│   ├── tls
│   ├── url
│   ├── util
│   └── zlib
├── 未验证（1）
│   └── util/types
├── 未实现（25）
│   ├── child_process
│   ├── cluster
│   ├── console
│   ├── dgram
│   ├── inspector
│   ├── inspector/promises
│   ├── module
│   ├── node:sea
│   ├── node:sqlite
│   ├── node:test
│   ├── node:test/reporters
│   ├── path/posix
│   ├── path/win32
│   ├── punycode
│   ├── readline
│   ├── readline/promises
│   ├── repl
│   ├── stream/consumers
│   ├── stream/web
│   ├── sys
│   ├── trace_events
│   ├── tty
│   ├── v8
│   ├── wasi
│   └── worker_threads
└── 明确不支持（17）
    ├── _http_agent
    ├── _http_client
    ├── _http_common
    ├── _http_incoming
    ├── _http_outgoing
    ├── _http_server
    ├── _stream_duplex
    ├── _stream_passthrough
    ├── _stream_readable
    ├── _stream_transform
    ├── _stream_wrap
    ├── _stream_writable
    ├── _tls_common
    ├── _tls_wrap
    ├── domain
    ├── http2
    └── vm
~~~

## 16 跨平台、构建与工程管理

[开发工具与 CI 手册](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/specs/devtools-and-ci-runbook.md)说明各平台的验证流程。[架构总览](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/ARCHITECTURE_MAP.zh-CN.md)说明六层依赖和模块归属。

~~~text
Platform & Engineering
├── 六个目标平台
│   ├── Windows
│   ├── Linux
│   ├── macOS
│   ├── Android
│   ├── iOS
│   └── Web
├── 设备与交互预设
│   ├── Desktop
│   ├── Tablet 横屏与竖屏
│   ├── Mobile
│   ├── TV（原型及规划）
│   ├── Mini Window
│   └── Web
├── 平台后端
│   ├── GPUI Desktop
│   ├── Android GPUI
│   ├── Vulkan
│   ├── GLES
│   ├── Metal
│   ├── WebGPU
│   ├── WebAssembly
│   └── WASI Worker
├── 性能测试
│   ├── T0～T3 分层基准
│   ├── T4 Apple Metal 诊断
│   ├── 场景性能
│   ├── 渲染性能
│   ├── 动画性能
│   ├── 资源快照
│   ├── 性能分位数
│   ├── 基线对比
│   └── 多平台矩阵
├── 构建与发布
│   ├── Rust 构建
│   ├── TypeScript 构建
│   ├── Solid 应用构建
│   ├── 上游依赖版本锁定
│   ├── GPUI 补丁管理
│   ├── 多平台打包
│   ├── ELF 校验
│   ├── PE 校验
│   ├── Mach-O 校验
│   ├── APK / AAB
│   ├── IPA
│   ├── WASM
│   └── 发布产物验证
├── CI/CD
│   ├── GitHub Actions
│   ├── 跨平台运行器
│   ├── SSH 交互式调试
│   ├── 自动化测试
│   ├── 类型检查
│   ├── 协议检查
│   └── G1～G5 验收检查
├── 架构治理
│   ├── 六层架构边界
│   ├── 依赖方向检查
│   ├── 功能目录
│   ├── 组件目录
│   ├── 契约目录
│   ├── 概念词典
│   ├── 功能依赖关系
│   ├── 影响面分析
│   ├── 源码符号追溯
│   ├── 测试追溯
│   ├── PR 历史追溯
│   └── Commit 历史追溯
└── 平台说明
    ├── 构建目标为 Windows、Linux、macOS、Android、iOS 和 Web
    ├── 电视是原型预设和规划方向
    ├── 完整桌面六应用的主要验证环境为 Linux
    ├── 投屏依赖选装模块和真实接收器
    └── 设备能力取决于硬件和系统许可
~~~

## 17 PR #167 当前界面页面树

[Cavetto Core GUI 原型](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/design-system/prototypes/cavetto-core-gui.html)的五个一级页面是 Home、Apps、Activity、Control 和 Settings。工作台、独立面板与受信弹窗位于页面导航之外。

~~~text
Cavetto Core GUI
├── Prototype Workbench
│   ├── 设备切换
│   ├── 主题切换
│   ├── Command
│   ├── Surface
│   ├── Host 授权
│   └── 恢复模式
├── Home
│   ├── 应用入口
│   ├── 运行状态
│   ├── 最近记录
│   └── 内嵌暂存板
├── Apps
│   ├── 已安装应用与应用详情（身份、代次、权限、资源、私有存储和卸载）
│   ├── 安装与更新
│   └── Skin 管理
├── Activity
│   ├── 当前任务
│   ├── 保存回执与详情
│   ├── 运行异常
│   └── 权限审计
├── Control
│   ├── Server
│   ├── MCP
│   ├── Runtime Inspector
│   ├── UI Inspector
│   ├── Logs & Traces
│   ├── Record & Replay
│   └── 测试与故障注入
├── Settings
│   ├── General 通用
│   ├── Appearance & Interaction 外观与交互
│   ├── Runtime & Resources 运行时与资源
│   ├── Privacy & Security 隐私与安全
│   ├── Storage & Data 存储与数据
│   ├── Services & Connections 服务与连接
│   └── About & Recovery 关于与恢复
├── Surface
│   └── Staging Board
├── Mini Window
│   ├── Staging Board
│   ├── Active Tasks
│   └── Quick Control
└── Host 受信交互层
    ├── 权限申请弹窗
    ├── 保存位置选择器
    ├── 分级卸载弹窗
    ├── 安全恢复横幅
    ├── 命令面板
    └── Toast 通知
~~~

### 各页面与浮层的操作

设置页面的全部条目见[08 系统设置全部功能](#08-系统设置全部功能)。

~~~text
工作台与页面
├── 工作台
│   ├── 桌面预设
│   ├── 平板预设
│   ├── 平板横竖屏切换
│   ├── 手机预设
│   ├── 电视预设
│   ├── 方向键焦点与确认
│   ├── 迷你窗口
│   ├── Web 预设
│   ├── 深浅主题
│   ├── 命令面板
│   ├── Surface 开关
│   ├── Host 授权演示
│   └── 安全恢复横幅
├── 导航
│   ├── 顶部胶囊导航
│   ├── 手机底部导航
│   ├── 搜索命令
│   ├── 上下选择和回车执行
│   ├── Ctrl/⌘ + K 命令面板
│   ├── Ctrl/⌘ + B 暂存板
│   ├── Ctrl/⌘ + 1 至 5 切换主页
│   ├── Esc 关闭或返回
│   ├── 任务指示
│   ├── 剪贴板采集提示
│   └── 操作通知
├── Home 首页
│   ├── 文件管理器入口
│   ├── 暂存板入口
│   ├── 订阅阅读器入口
│   ├── 图片库入口
│   ├── 应用总览
│   ├── 引擎状态
│   ├── 渲染后端
│   ├── 运行与安装数量
│   ├── 服务状态
│   ├── 最近记录
│   ├── 打开回执
│   ├── 挂载暂存板
│   ├── 从画布卸下
│   └── 弹出独立面板
├── Apps 应用列表与详情
│   ├── 查看已安装应用
│   ├── 版本、发布者和运行状态
│   ├── 挂起或恢复入口
│   ├── 应用、安装、实例与代次标识
│   ├── 当前、候选及退役代次
│   ├── 切换代次
│   ├── 查看权限范围与可用性
│   ├── 申请权限
│   ├── 吊销权限
│   ├── 查看处理器用量与配额
│   ├── 查看内存用量与上限
│   ├── 查看沙盒使用量
│   ├── 清理应用缓存
│   └── 分级卸载入口
├── Apps 更新与皮肤
│   ├── 查看签名候选版本
│   ├── 校验签名演示
│   ├── 激活候选版本
│   ├── 胶囊导航皮肤
│   ├── 双面板皮肤
│   └── 电视焦点皮肤
├── Activity 活动中心
│   ├── 发起测试保存
│   ├── 等待
│   ├── 准备
│   ├── 提交
│   ├── 验证
│   ├── 结束
│   ├── 取消保存
│   ├── 保存回执列表
│   ├── 任务标识
│   ├── 归属应用
│   ├── 结果状态
│   ├── 目标路径
│   ├── 字节数
│   ├── SHA-256 摘要
│   ├── 运行异常
│   ├── 中断恢复记录
│   └── 授权、拒绝与撤销审计
└── Control 控制面
    ├── 启停服务
    ├── 监听地址与端口
    ├── 查看本地及远端连接角色
    ├── 启停 MCP
    ├── 端点与复制提示
    ├── 查看运行时对象、租约和脱敏字段
    ├── 查看界面节点、边界、挂载与受信浮层
    ├── 日志与因果跟踪
    ├── 开始或停止录制
    ├── 回退一步
    ├── 单步前进
    ├── 选择故障目标
    ├── 模拟读写超时
    ├── 模拟写锁竞争
    ├── 模拟网络 503
    └── 查看模拟断言结果
~~~

~~~text
独立面板与受信弹窗
├── Surface 暂存板
│   ├── 画布内嵌
│   ├── 桌面抽屉
│   ├── 移动端底部面板
│   ├── 迷你窗口
│   ├── 剪贴板采集开关
│   ├── 输入草稿
│   ├── 暂存
│   ├── 查看计数与条目
│   ├── 置顶或取消置顶
│   ├── 移除
│   └── 另存为
├── Mini Window 迷你窗口
│   ├── 暂存板
│   ├── 当前任务
│   ├── 快捷新建保存
│   ├── 快捷启停服务
│   ├── 快捷启停 MCP
│   ├── 打开完整控制面
│   └── 返回桌面
└── Host 受信弹窗
    ├── 查看申请主体、能力和范围
    ├── 拒绝
    ├── 仅允许一次
    ├── 允许当前代次
    ├── 选择 Documents
    ├── 选择 Archive
    ├── 取消保存选择
    ├── 保留数据卸载
    ├── 删除应用数据卸载
    └── 确认或取消卸载
~~~

## 18 规划中的扩展应用

[内置应用生态提案](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md)列出以下后续评估对象。其中音频播放器涵盖音乐与音频播放。这些候选项不计入已提供的六个桌面应用。

~~~text
未来应用生态
└── RFC 中的后续应用候选
    ├── 笔记
    ├── 音频播放器
    ├── 日历
    ├── 联系人
    ├── 任务管理
    ├── 录音
    ├── 扫描
    ├── 地图
    ├── 浏览器
    ├── 密码管理器
    ├── 白板与绘画
    ├── 邮件
    └── 文档编辑
~~~

## 19 整个项目的实际开发状态

以下统计和逐项状态来自该提交的[功能目录](https://github.com/tims-SP/Cavetto/blob/5c4a8fb5e7c07e86afa0e1eadd02e4c3cdd2ec15/docs/product/feature-catalog.md)。决策、开发与验证分别记录。已弃用项在源目录中标作未开始、未验证，这里按历史记录单独统计。

| 领域 | 功能记录数 |
| --- | ---: |
| 应用生态 | 4 |
| 框架运行时 | 10 |
| 场景与渲染 | 6 |
| 输入与事件 | 4 |
| 平台能力、权限与网络 | 5 |
| 开发运行时 | 10 |
| 测试与场景 | 9 |
| 可观测性与证据 | 6 |
| 开发者接口 | 7 |
| 平台与基准 | 6 |
| UI Kit 组件体系 | 8 |
| **合计** | **75** |

| 开发与验证状态 | 数量 |
| --- | ---: |
| 已实现且已验证 | 61 |
| 已实现、部分验证，决策仍为提案 | 2 |
| 开发中、部分验证 | 3 |
| 已弃用的历史功能 | 9 |
| **合计** | **75** |

### 全部功能编号与状态

~~~text
正式产品目录
├── 应用生态
│   ├── FTR-ECO-001  三应用协作阅读桌〔提案·已实现·部分验证〕
│   ├── FTR-ECO-002  桌面工作区和六个内置应用〔提案·已实现·部分验证〕
│   ├── FTR-ECO-003  阅读、收集与保存本地订阅文章〔开发中·部分验证〕
│   └── FTR-ECO-004  签名版 Foundation 安装与恢复〔开发中·部分验证〕
├── 框架运行时
│   ├── FTR-FRM-001  Hermes 虚拟机生命周期与求值隔离〔已弃用〕
│   ├── FTR-FRM-002  HBC v99 字节码编译〔已弃用〕
│   ├── FTR-FRM-003  Svelte 5 自定义渲染器〔已弃用〕
│   ├── FTR-FRM-004  SolidJS 2.0 通用渲染器〔已实现·已验证〕
│   ├── FTR-FRM-005  Vue 自定义渲染适配〔已弃用〕
│   ├── FTR-FRM-006  React 协调器适配〔已弃用〕
│   ├── FTR-FRM-007  JSI 场景变更桥接〔已弃用〕
│   ├── FTR-FRM-008  Hermes 引擎系统库与 Ibex 依赖替换〔已弃用〕
│   ├── FTR-FRM-009  Hermes 六端一致性验证〔已弃用〕
│   └── FTR-FRM-010  SpiderMonkey 六端迁移、原生嵌入与 Web WASI Worker〔开发中·部分验证〕
├── 场景与渲染
│   ├── FTR-SCN-001  场景树事务批处理、原子提交和失败回滚〔已实现·已验证〕
│   ├── FTR-SCN-002  GPUI 宿主渲染器与节点状态〔已实现·已验证〕
│   ├── FTR-SCN-003  布局、可见性、裁剪和几何边界〔已实现·已验证〕
│   ├── FTR-SCN-004  界面语义树与快照差异〔已实现·已验证〕
│   ├── FTR-SCN-005  跨平台动效引擎、弹簧、属性混合与布局过渡〔已实现·已验证〕
│   └── FTR-SCN-006  合成器、二维子树变换、内容及背景模糊〔已实现·已验证〕
├── 输入与事件
│   ├── FTR-INP-001  宿主与脚本双向事件桥〔已实现·已验证〕
│   ├── FTR-INP-002  Hermes 所属线程命令队列〔已弃用〕
│   ├── FTR-INP-003  监听器注册、替换和销毁〔已实现·已验证〕
│   └── FTR-INP-004  框架刷新、场景提交、布局及帧完成的分阶段确认〔已实现·已验证〕
├── 平台能力、权限与网络
│   ├── FTR-CAP-001  能力注册和动态授权〔已实现·已验证〕
│   ├── FTR-CAP-002  网络网关与访问范围控制〔已实现·已验证〕
│   ├── FTR-CAP-003  Linux 原生服务与硬件探测〔已实现·已验证〕
│   ├── FTR-CAP-004  提供方注册、环境服务和系统权限边界〔已实现·已验证〕
│   └── FTR-CAP-005  跨平台服务适配与硬件、系统验证〔已实现·已验证〕
├── 开发运行时
│   ├── FTR-DEV-001  会话、执行代次与分级控制租约〔已实现·已验证〕
│   ├── FTR-DEV-002  对象检查、分页、循环引用和脱敏〔已实现·已验证〕
│   ├── FTR-DEV-003  Solid 组件、响应式状态和源码定位〔已实现·已验证〕
│   ├── FTR-DEV-004  应用调试数据、监视、差异与历史〔已实现·已验证〕
│   ├── FTR-DEV-005  断点、暂停、单步、栈帧求值与变量修改〔已实现·已验证〕
│   ├── FTR-DEV-006  动效图检查和动效规范评估〔已实现·已验证〕
│   ├── FTR-DEV-007  确定性录制与时间旅行回放〔已实现·已验证〕
│   ├── FTR-DEV-008  Redux Toolkit 状态、动作和异步跟踪〔已实现·已验证〕
│   ├── FTR-DEV-009  在线执行、状态修改与临时干预〔已实现·已验证〕
│   └── FTR-DEV-010  应用更新校验、全量重载和模块热更新〔已实现·已验证〕
├── 测试与场景
│   ├── FTR-TST-001  测试数据装载、注入与清理〔已实现·已验证〕
│   ├── FTR-TST-002  依赖替换、模拟和故障注入〔已实现·已验证〕
│   ├── FTR-TST-003  类型化测试钩子〔已实现·已验证〕
│   ├── FTR-TST-004  普通导航、深链接和测试入口〔已实现·已验证〕
│   ├── FTR-TST-005  场景脚本、独立回放与断言〔已实现·已验证〕
│   ├── FTR-TST-006  确定性动效时钟和输入轨迹重放〔已实现·已验证〕
│   ├── FTR-TST-007  覆盖率记录、生成式测试与压力测试〔已实现·已验证〕
│   ├── FTR-TST-008  测试步骤、重试、首错证据与持久回归套件〔已实现·已验证〕
│   └── FTR-TST-009  真实帧、基准图和像素差异回归〔已实现·已验证〕
├── 可观测性与证据
│   ├── FTR-OBS-001  函数与依赖调用跟踪〔已实现·已验证〕
│   ├── FTR-OBS-002  结构化日志和审计事件〔已实现·已验证〕
│   ├── FTR-OBS-003  因果链与分阶段操作回执〔已实现·已验证〕
│   ├── FTR-OBS-004  界面观测与实际帧捕获〔已实现·已验证〕
│   ├── FTR-OBS-005  SQLite 证据持久化与产物存储〔已实现·已验证〕
│   └── FTR-OBS-006  动效轨迹、显示快照与评估证据〔已实现·已验证〕
├── 开发者接口
│   ├── FTR-IFC-001  版本化开发协议〔已实现·已验证〕
│   ├── FTR-IFC-002  cavetto-dev 命令行〔已实现·已验证〕
│   ├── FTR-IFC-003  MCP 适配、本地标准输入输出与远程流式 HTTP〔已实现·已验证〕
│   ├── FTR-IFC-004  Rust 与 TypeScript 测试 SDK〔已实现·已验证〕
│   ├── FTR-IFC-005  临时 CI 运行器 SSH 诊断〔已实现·已验证〕
│   ├── FTR-IFC-006  功能目录、架构检查与全链路追溯〔已实现·已验证〕
│   └── FTR-IFC-007  命令行、MCP 和测试 SDK 动效工具〔已实现·已验证〕
├── 平台与基准
│   ├── FTR-PLT-001  六端发布打包与二进制校验〔已实现·已验证〕
│   ├── FTR-PLT-002  六端对齐 Zed GPUI v1.30.2〔已实现·已验证〕
│   ├── FTR-PLT-003  Android GPUI 后端与图形适配〔已实现·已验证〕
│   ├── FTR-PLT-004  T0–T3 分层基准与 G1–G5 矩阵检查〔已实现·已验证〕
│   ├── FTR-PLT-005  Apple Metal T4 可选诊断探针〔已实现·已验证〕
│   └── FTR-PLT-006  GPUI 版本锁定与补丁治理〔已实现·已验证〕
└── UI Kit 组件体系
    ├── FTR-UIK-001  shadcn/ui 上游基线、许可与适配〔已实现·已验证〕
    ├── FTR-UIK-002  设计令牌、主题、字体与样式变体〔已实现·已验证〕
    ├── FTR-UIK-003  宿主布局、焦点、虚拟列表与绘制原语〔已实现·已验证〕
    ├── FTR-UIK-004  基础与表单组件〔已实现·已验证〕
    ├── FTR-UIK-005  浮层和复合交互组件〔已实现·已验证〕
    ├── FTR-UIK-006  数据、日期、可视化和内容组件〔已实现·已验证〕
    ├── FTR-UIK-007  组件注册表与依赖信息〔已实现·已验证〕
    └── FTR-UIK-008  Solid 2 组件六端一致性验证〔已实现·已验证〕
~~~
