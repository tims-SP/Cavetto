import subprocess as sp, sys, os, time, tempfile
from pathlib import Path

sys.path.insert(0, "tools/e2e")
from project_x11 import X11, desktop, desktop_env

root = Path(sys.argv[1]).resolve()
out = Path(sys.argv[2]).resolve()
out.mkdir(parents=True)
for name in ("solid", "redux", "uikit"):
    with tempfile.TemporaryDirectory() as temp, desktop(Path(temp), dict(os.environ)) as env:
        proc = sp.Popen(
            [str(root / "run-interactive.sh"), name],
            cwd=temp,
            env=dict(desktop_env(env), RUNE_CPU_FIRST="only", VK_DRIVER_FILES="/dev/null"),
            stdout=sp.DEVNULL,
            stderr=sp.DEVNULL,
        )
        try:
            win = X11(env, proc.pid)
            win.screenshot(out / (name + ".png"))
            print(name, win.command("getwindowname", win.wid), flush=True)
            win.close()
            code = proc.wait(timeout=20)
            if code != 0:
                raise RuntimeError((name, code))
            print(name, "exit", code, flush=True)
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=6)
