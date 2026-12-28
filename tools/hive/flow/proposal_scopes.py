"""Each proposed edit is bounded to one implementation and one registered regression.
The task and regression path come from field_suite.CASES, never from a model.
"""

SCOPES = (
    ("uikit_remount_trace", "tools/e2e/uikit_remount_trace.py", "动画环形轨迹绕回时的首尾、错误序列及跨代残留"),
    ("uikit_anchors", "tools/e2e/uikit_anchors.py", "重挂载前后锚点换代与重复同名目标"),
    ("effect_pixels", "tools/e2e/effect_pixels.py", "动态模糊变化、像素对照缺失与错误帧的拒绝"),
    ("preview_startup", "tools/e2e/run-preview-startup.py", "真实首帧和输入确认之间的时序、旧回执与冷暖样本归属"),
    ("node.web_startup", "platforms/web/site/start.js", "异步初始化中途失败后重试和迟到结果归属"),
    ("node.carousel_drag", "packages/ui-kit/solid/carousel-drag.ts", "拖动取消、指针切换和边缘松手时的选中项"),
    ("ts.board-document", "apps/foundation/board-document.ts", "多字节长度边界与失败编辑保持原有内容"),
    ("ts.board-list", "apps/foundation/board-list.ts", "过滤、翻页与删除时选择项和分页状态的一致性"),
    ("ts.board-files-share-receiver", "apps/foundation/board-files-share-receiver.ts", "重复投递与异步确认后原条目的归属"),
    ("node.file_receipt_details", "apps/foundation/file-receipt-details.tsx", "文件回执打开、切换与消失时的状态和文本更新"),
    ("linux_board_references", "tools/e2e/run-linux-board-references.py", "多个同名条目下保存结果的目标核对"),
    ("ts.reader-subscription-cache", "apps/foundation/reader-subscription-cache.ts", "刷新、恢复和同一来源的重复写入"),
    ("ts.reader-subscriptions", "apps/foundation/reader-online-subscriptions.ts", "并发订阅更新失败或乱序时的列表一致性"),
    ("ts.reader-body-selection", "apps/foundation/source-excerpt.ts", "多字节文本、选区边界及切换阅读项后清空选区"),
    ("ts.foundation-images-search", "apps/foundation/images.tsx", "搜索、过滤与图片预览切换时选中项是否仍有效"),
    ("ts.foundation-images-selection", "apps/foundation/media-selection.ts", "图片范围多选后列表重排和选择锚点失效"),
    ("image_gallery", "tools/e2e/run-image-gallery.py", "跨越驻留上限后核对虚拟列表往返滚动的可见区和完整缩略图"),
    ("project_sources", "tools/e2e/run-project-sources.py", "SDK 面板卸载、隐藏时更新与恢复后的双向源码归属"),
    ("project_sessions", "tools/e2e/run-project-sessions.py", "一端关闭和重开时另一端的会话身份、未保存输入和清理回执"),
    ("ts.workspace-find-keys", "apps/foundation/workspace-find.tsx", "查找快捷键和失焦、取消时输入归属"),
    ("ts.foundation-settings-appearance", "apps/foundation/workspace-settings.tsx", "主题预览取消与重新进入后选中状态"),
    ("foundation_motion", "tools/e2e/foundation_motion.py", "切换应用时同一帧重复或缺少完整结束证据"),
    ("foundation_pixels", "tools/e2e/foundation_pixels.py", "窗口裁剪、错位与空白区域导致图像误报"),
    ("linux_audio", "tools/e2e/run-linux-audio.py", "音频丢失、恢复与左右声道的对照"),
    ("linux_debugger", "tools/e2e/run-linux-debugger.py", "打开、关闭与重复打开调试视图的窗口归属"),
    ("x11_supervisor", "tools/e2e/x11_supervisor.py", "启动中断和异常返回后按所有权回收子进程"),
    ("rust.ownership", "crates/cavetto-control/src/discovery.rs", "多个开发会话同时关闭与重开时的登记和清理"),
    ("rust.registry-publication", "crates/cavetto-dev-cli/src/registry/server.rs", "目录服务退出时仅回收本次发布且仍未替换的文件"),
)
