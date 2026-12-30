from pathlib import Path
from dispatch import *
import subprocess as sp


def commit(title, *paths):
    sp.run(["bash", "commit.sh", "work", title, *paths], check=True)


commit(
    "fix(preview): 为模块加载和并行准备增加可重试的启动超时",
    "platforms/web/cavetto-web-runtime.html",
    "platforms/web/cavetto-web-runtime.js",
    "tools/tests/test_dev_preview.mjs",
    "tools/tests/test_preview_preparation.mjs",
)
commit(
    "fix(package): 发布交互包前检查宿主、CLI 和 Web 桥",
    "tools/package_interactive.py",
    "tools/tests/test_package_interactive.py",
)
