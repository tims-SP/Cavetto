"""Trusted task definitions. No executable commands come from the model or the queue."""

import sys
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
AGENT = Path.home() / ".local/bin/dsh-agent"
BASE = "5cf8753a9fd7a5f313e3ca67dfb4cd55274afd65"
RUST = "crates/cavetto-foundation-host/src/feed.rs"
ANDROID = "tools/e2e/android_build.py"
AT = "tools/tests/test_android_build_preflight.py"
MOBILE = "tools/tests/test_mobile_spidermonkey.py"
SDK = "tools/tests/test_ecosystem.py"
WEB = "tools/tests/test_web_article_pair_removal.py"
PY = (sys.executable, "-B")
PREFLIGHT = PY + ("tools/e2e/run-android-e2e.py", "--preflight-only", "--package-abis", "arm64-v8a,x86_64")
CARGO = ("cargo", "check", "--locked", "-p", "cavetto-foundation-host")
ANDROID_TEST = PY + (
    "-m",
    "unittest",
    "-v",
    "tools.tests.test_android_build_preflight",
    "tools.tests.test_prepare_android_ndk",
    "tools.tests.test_android_upgrade",
)
PATH_TEST = PY + (
    "-m",
    "unittest",
    "-v",
    "tools.tests.test_mobile_spidermonkey.MobileSourceTest",
    "tools.tests.test_ecosystem.ProjectChecks",
)


@dataclass(frozen=True)
class Task:
    title: str
    goal: str
    paths: tuple
    context: tuple
    probes: tuple
    failure: tuple
    test_first: bool = False


TASKS = {
    "android": Task(
        "fix(android): 在 macOS 使用本机 NDK 工具链校验双 ABI",
        "M1-CFG。复用上一轮未合入的 android-macos.patch。先只引入该候选中的回归测试，"
        "让测试运行器在旧实现上捕获真实失败。再修复 Android 预检选取宿主工具链的逻辑。"
        "Linux 保持原行为，macOS 不能回退到 Linux。不得改写 NDK 目录。"
        "两个 ABI 都要检查 clang 和 libc++，预检不触发构建。",
        (AT, ANDROID),
        ((ANDROID, 1, 81), (AT, 17, 128)),
        (ANDROID_TEST, PREFLIGHT),
        ("missing executable API 31 NDK Clang",),
        True,
    ),
    "paths": Task(
        "test(mobile): 在临时目录含符号链接时匹配实际解析路径",
        "M1-CFG。修复 macOS /var 与 /private/var 造成的三个测试夹具误报。"
        "只改测试。继续向 build_all 提供原始路径，用规范化后的期望值精确断言两个返回值；"
        "NotesProject 的 existing.home/output 要匹配生产代码，保持 root 使用传入 temp。"
        "不得去掉或放宽现有断言、屏蔽测试、改 TMPDIR 或改变生产行为。"
        "补一个能在普通目录也稳定复现显式 feed 通过目录符号链接传入的测试，"
        "精确检查解析到实际文件且不会被当作默认源。保持改动小。",
        (MOBILE, SDK),
        (
            (MOBILE, 1, 103),
            (SDK, 80, 98),
            (SDK, 149, 165),
            ("tools/build_mobile_bundles.py", 81, 91),
            ("tools/e2e/project_sdk.py", 80, 108),
        ),
        (PATH_TEST,),
        (
            "FAIL: test_missing_explicit_feed",
            "FAIL: test_mobile_sources_are_complete",
            "FAIL: test_second_host_never_reinstalls",
        ),
    ),
    "rust": Task(
        "fix(foundation): 明确非 Linux 恢复路径的空通知类型",
        "M1-CFG。非 Linux 的 Feed::restore 编译 E0282。检查并复用已存在的 baa9e49a 一行候选。"
        "保留 Linux 行为和非 Linux 无通知的语义，不能重构、不能触碰业务状态及持久化。仅验证 macOS cargo check。",
        (RUST,),
        ((RUST, 162, 212), ("crates/cavetto-foundation-host/src/feed/persistence.rs", 92, 114)),
        (CARGO,),
        ("error[E0282]", "src/feed.rs:184"),
    ),
}

WEB_TEST = PY + (
    "-m",
    "unittest",
    "-v",
    "tools.tests.test_web_article_pair_removal.ArticlePairTests.test_packaged_manifest_string_is_decoded_and_source_digest_is_checked",
    "tools.tests.test_package_web",
)
TASKS["web"] = Task(
    "test(web): 使用真实临时目录验证打包后的资源清单",
    "M1-CFG。组装审计 pair 在 macOS 默认临时目录失败。package_web.read_asset 要拒绝所有符号链接及含链接的父目录。"
    "只在 test_packaged_manifest_string_is_decoded_and_source_digest_is_checked 中修正临时根目录初始化一行，"
    "沿用 test_package_web.py 构造干净路径的做法。不能改变断言、测试数据、生产保护、TMPDIR 或其余方法。",
    (WEB,),
    ((WEB, 134, 167), ("tools/package_web.py", 34, 39), ("tools/tests/test_package_web.py", 10, 18)),
    (WEB_TEST,),
    (
        "test_packaged_manifest_string_is_decoded_and_source_digest_is_checked",
        "Missing or invalid Web resource: verifier.wasm",
    ),
)
