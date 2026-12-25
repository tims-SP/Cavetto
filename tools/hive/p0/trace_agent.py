from dispatch import *

wave(
    "trace",
    [
        (
            "trace-investigate",
            "research",
            "实测长会话第47轮 active 断言失败，前46轮完全正常。只分析判据和如何增量归档证明连续，不能放宽原判定、扩大缓冲或清空历史。简短建议。",
            [
                ("tools/e2e/uikit_remount.py", 45, 92),
                ("crates/cavetto-motion/src/inspector.rs", 162, 209),
                ("crates/cavetto-motion/src/domain.rs", 594, 610),
                ("../logs/linux48.log",),
            ],
        ),
        (
            "trace-review",
            "research",
            "长会话测试每轮约87事件，按 motion trace 512 抓取末尾窗口并按 seq 顺序拼接，保留原 4096 环形缓冲和原验收要求。设计仅供蜂群独立诊断的 Python 方法验证每次增量无缺口和计数一致，不改变产品。限30行。",
            [
                ("crates/cavetto-motion/src/inspector.rs", 154, 211),
                ("crates/cavetto-runtime/src/motion_watch.rs", 68, 129),
            ],
        ),
    ],
    2,
)
