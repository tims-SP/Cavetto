from dispatch import *

pt = "tools/tests/test_package_interactive.py"
vc = "tools/verify_core_targets.py"
vt = "tools/tests/test_verify_core_targets.py"
html = "platforms/web/cavetto-web-runtime.html"
wave(
    "six",
    [
        (
            "kit-test",
            "test",
            "仅返回新增的 InteractivePackageTests 内的方法，前置四空格。分别验证空 bridge、空 host、不可执行 CLI 或 bridge 被拒绝且目标不存在，Windows 系统略过 chmod 测试。用 subTest，恢复文件。期望 ValueError。",
            [(pt, 1, 10), (pt, 33, 54), (pt, 76, 101)],
        ),
        (
            "ci-types",
            "develop",
            "仅改 check_web_boots。严格检查每个 boot 的实例数、节点数必须为正 int 排除 bool，时间为正的有限 int 或 float 而非布尔。错误用现有 require 而非 TypeError 等。保留历史兼容。",
            [(vc, 1, 24), (vc, 169, 177), (vt, 116, 136)],
        ),
        (
            "ci-test",
            "test",
            "仅返回新增 CoreTargetChecks 内一个方法，四空格缩进。分别测试 check_web_boots 拒绝 float 8.0 实例数、布尔节点数及布尔、无穷大、NaN 时间，合法小数时间允许。",
            [(vt, 1, 20), (vt, 116, 136), (vc, 169, 177)],
        ),
        (
            "module-dev",
            "develop",
            "只改 HTML start 函数，使用 Promise.race 给动态导入模块设置 30 秒超时，失败时显示可重试提示。清理定时器，迟到的加载不能启动，不能限制 startPreview 本身或改动其他行为。",
            [(html, 479, 508)],
        ),
        (
            "remount-owner",
            "research",
            "只研究现有 Rust Scene 测试尚缺少的直接卸载活跃轨道的归属测试，给出可用 Rust 测试函数。确保保持取消诊断可检查。",
            [("crates/cavetto-scene-mutation/tests/motion_ownership.rs", 1, 200)],
        ),
        (
            "remount-offset",
            "research",
            "找出 M1-REMOUNT 实际父偏移和缓存重挂时涉及的未覆盖问题，给最短具体回归方案，避免凭空猜测。",
            [("packages/ui-kit/solid/motion.tsx", 70, 244), ("tests/ts/motion-remount.tsx",)],
        ),
    ],
    6,
)
