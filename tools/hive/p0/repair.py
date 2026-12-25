from dispatch import *

m = "crates/cavetto-scene-mutation/tests/motion_ownership.rs"
t = "tools/tests/test_preview_preparation.mjs"
wave(
    "repair",
    [
        (
            "owner-repair",
            "develop",
            "修复你新增的直接卸载测试。只改新增测试。按真实源码使用 matches! 结构化判断 EvictElement 的 reason，去掉 Debug 字符串。验证迟到控制和再次同名挂载；勿对未知语义臆测。精简到约22行。",
            [
                (m, 32, 55),
                (m, 114, 154),
                (m, 246, 300),
                ("crates/cavetto-scene-mutation/src/motion.rs", 141, 170),
                ("../logs/owner-first.log",),
            ],
        ),
        (
            "boot-repair",
            "develop",
            "测试遇到函数体内分号，请仅修改截取代码，按 latestBrowserReports.db5Probe = 截断，不依赖实现变量名和分号。仅返回一个替换 edit。",
            [
                (t, 1, 10),
                ("platforms/web/cavetto-web-runtime.js", 2473, 2498),
                ("../logs/boot-first.log", 1, 10),
            ],
        ),
        (
            "remount-filter",
            "research",
            "结合测试和实现：如何在不改变原 graph_view 语义、仍然拒绝所有多余轨道情况下，精确验证一个被直接取消的 width 轨道只作为同一卸载前所有者的终态诊断？简短返回方案。",
            [
                ("crates/cavetto-motion/tests/continuity/detached_tracks.rs", 12, 50),
                ("tools/e2e/uikit_remount.py", 46, 89),
                ("tools/e2e/uikit_remount.py", 226, 253),
                ("crates/cavetto-motion/src/domain.rs", 1759, 1786),
            ],
        ),
    ],
    3,
)
