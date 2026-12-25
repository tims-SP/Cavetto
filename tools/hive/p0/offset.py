from dispatch import *

t = "crates/cavetto-rune-host-renderer/src/shared_proxy/tests.rs"
gate(wd, SimpleNamespace(paths=[t]), out / "origin-lead")
wave(
    "origin",
    [
        (
            "dynamic-origin",
            "test",
            "只追加一个小 Rust 测试函数：使用 thread_local! Cell<bool> 控制根容器垂直 padding 由 40 改 16，再改 40，左右及底部补偿保持 320x100 画布；在同一 Runtime 先有完成的动画，再移动容器、重新发起代理过渡，验证窗口 bounds 与 proxy 以及实际绘制 rect 无累积偏移。不能编辑原测试或生产代码，最多40行。",
            [(t, 73, 125), (t, 169, 204)],
        ),
        (
            "prep-review",
            "review",
            "独立审查实际 JS 代码与现有 Node 测试，找出最有必要补充的遗漏，特别关注超时、成功、迟到的结果、测试执行入口。不限制现有1200毫秒门槛。",
            [
                ("platforms/web/cavetto-web-runtime.js", 2432, 2515),
                ("tools/tests/test_preview_preparation.mjs",),
                ("platforms/web/cavetto-web-runtime.html", 478, 519),
            ],
        ),
    ],
    2,
)
