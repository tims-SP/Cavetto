from dispatch import *

js = "platforms/web/cavetto-web-runtime.js"
dom = "crates/cavetto-motion/src/domain"
pack = "tools/package_interactive.py"
pt = "tools/tests/test_package_interactive.py"
wave(
    "four",
    [
        (
            "boot-fast",
            "test",
            "M2-BOOT。写一个简短 Node test，vm 仅截取实际源码 async function preloadDebugSource 至 const [[modulesReady, storage], candidate] 之后第一个分号并补上右花括号；模拟悬挂的 prepareEngine，手动触发超时（AbortSignal.timeout 与 setTimeout 均伪造），用 Promise.race + setImmediate 检查必须拒绝并提示重试。最多45行。文件 tools/tests/test_preview_preparation.mjs。",
            [(js, 2432, 2488)],
        ),
        (
            "motion-analysis",
            "research",
            "M1-REMOUNT。找出 graph_view 卸载后是否泄漏历史轨道，如何保留有意的诊断和清理实时图，给出最小 Rust 修复建议。",
            [
                (dom + ".rs", 765, 844),
                (dom + ".rs", 1758, 1835),
                (dom + "/history.rs", 103, 170),
                ("tools/e2e/uikit_remount.py", 52, 90),
            ],
        ),
        (
            "motion-long",
            "test",
            "M1-REMOUNT。在已有 mjs 文件末尾追加一个紧凑 node:test 测试，交替改组、隐藏更新和恢复缓存，至少256轮断言每轮唯一正确 owner，动画值无漂移且不重播，返回 code 仅追加的片段。",
            [("tools/tests/test_uikit_motion.mjs",), ("tests/ts/motion-remount.tsx",)],
        ),
        (
            "kit-dev",
            "develop",
            "M1-CI。stage 禁止打包空或非普通文件、Unix 没有可执行位的桥或 host、cli。Windows 的 exe 不要求权限位。缺失仍须 FileNotFoundError。最小修改 package_interactive.py、现有测试 fixture 设置 Unix 权限；新测试由他人负责。",
            [(pack,), (pt, 31, 112)],
        ),
    ],
    4,
)
