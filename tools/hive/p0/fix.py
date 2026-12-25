from dispatch import *

m = "crates/cavetto-scene-mutation/src/motion.rs"
t = "crates/cavetto-scene-mutation/tests/motion_ownership.rs"
gate(wd, SimpleNamespace(paths=[m, t]), out / "late-lead")
wave(
    "late",
    [
        (
            "late-owner-dev",
            "develop",
            "真实 Rust 回归在首次迟到 cancel 失败。只改 motion.rs 的 apply_motion：对已不存在的节点发出的 EvictElement 或 ControlTrack 应幂等忽略，不能污染 journal 或影响后来同名全局 owner。严禁改变无节点的全局控制、有效节点行为、原注册报错。尽量 5 行以内。",
            [(m, 67, 139), (t, 248, 300), ("../logs/owner-next.log", -19, 999)],
        ),
        (
            "late-owner-test",
            "test",
            "补充一个最小独立 Rust 测试仅新函数：移除 owner 后同名轨道以全局 node=null 重新注册，旧节点的迟到 cancel、evict 不能移除这条全局轨道或产生多余事件，真正的全局 cancel 仍有效，按 track(2) 改 Value 数组第二项。",
            [(m, 95, 137), (t, 1, 45), (t, 114, 153)],
        ),
    ],
    2,
)
