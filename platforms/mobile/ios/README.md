# iOS ARM64 模拟器构建前检查

在启动 `ios-arm64-sim --smoke` 前，先确认 macOS 构建进程能从 `PATH` 找到并运行 `pkg-config`。正式打包入口 `tools/package_ios.py` 调用 `tools/e2e/ios_spidermonkey.py`，后者设置 `MOZJS_FROM_SOURCE=1`，为 `aarch64-apple-ios-sim` 从源码构建 `mozjs_sys 153.9.0-0`。缺少这个宿主工具会使 SpiderMonkey 配置失败，此时模拟器尚未启动。

在仓库根目录，用将要运行打包命令的同一终端或构建任务执行以下检查。它只查询宿主工具，不启动编译。

```sh
python3 - <<'PY'
import shutil
import subprocess
import sys

tool = shutil.which("pkg-config")
if not tool:
    sys.exit("iOS 构建前检查失败：当前 PATH 中找不到可执行的 pkg-config")
print(tool, flush=True)
subprocess.run([tool, "--version"], check=True)
PY
```

确认输出可执行文件路径和版本号，并且退出码为 0。若失败，先核对实际构建进程的 `PATH` 和工具可用性，再从同一环境复查。此检查无需查询 Linux 的 `mozjs-128` 系统库。

检查通过后，使用尚不存在的输出目录运行完整构建。例如：

```sh
python3 tools/package_ios.py ios-arm64-sim --smoke --out target/ios-arm64-sim-smoke
```

前置检查只验证 `pkg-config` 可用。`--assets-only` 会跳过原生编译，不能验证 SpiderMonkey 配置或模拟器启动。
