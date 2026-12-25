import json, sys, time, subprocess, os, socket, urllib.request as req, shutil, tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright, expect

kit = Path(sys.argv[1]).resolve()
out = Path(sys.argv[2]).resolve()
out.mkdir(parents=True)
with sync_playwright() as pw:
    browser = pw.chromium.launch(executable_path=shutil.which("chromium"))
    for key, resource, hint in [
        ("js-hang", "platforms/web/cavetto-web-runtime.js", "JavaScript modules"),
        ("wasm-hang", "pkg/cavetto_rune_web_host_bg.wasm", "Preparing Web Preview timed out"),
    ]:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        url = f"http://127.0.0.1:{port}/"
        with tempfile.TemporaryDirectory() as home:
            cmd = (
                [sys.executable, "serve-web.py", str(port)]
                if (kit / "serve-web.py").exists()
                else [
                    "./bin/cavetto-web-bridge",
                    "--web-listen",
                    f"127.0.0.1:{port}",
                    "--bundle",
                    "dist/settings-solid.debug.js",
                ]
            )
            proc = subprocess.Popen(
                cmd,
                cwd=kit,
                env=dict(os.environ, HOME=home, XDG_RUNTIME_DIR=home),
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            page = browser.new_page()
            try:
                for _ in range(100):
                    if proc.poll() is not None:
                        raise RuntimeError(f"bridge exited {proc.returncode}")
                    try:
                        with req.urlopen(url, timeout=1):
                            break
                    except OSError:
                        time.sleep(0.1)
                route = "**/" + resource + "*"
                delayed = []
                page.route(route, lambda r: delayed.append(r))
                then = time.monotonic()
                page.goto(url, wait_until="domcontentloaded")
                retry = page.locator("#cavetto-startup a")
                expect(retry).to_have_text("Try again", timeout=45000)
                message = page.locator("#cavetto-startup-status").inner_text()
                print(key, message[:145], flush=True)
                elapsed = time.monotonic() - then
                print("elapsed", elapsed, flush=True)
                assert hint in message and len(delayed) == 1 and 29.9 <= elapsed < 45
                delayed[0].continue_()
                page.wait_for_timeout(1250)
                expect(retry).to_be_visible()
                assert not page.evaluate(
                    "async () => (await (await fetch('/bridge/state')).json()).browserReports?.workerBooted"
                )
                page.screenshot(path=out / (key + ".png"))
                page.unroute(route)
                retry.click()
                page.wait_for_function(
                    """async () => {
                    const state = await (await fetch('/bridge/state')).json();
                    return state.browserReports?.workerBooted && state.browserReports?.firstInteractiveMs > 0 && state.sceneRevision > 0 && state.nodeCount>0;
                }""",
                    timeout=60000,
                    polling=250,
                )
                expect(page.locator("#cavetto-startup")).to_be_hidden()
                page.screenshot(path=out / (key + "-recovered.png"))
                print("recovered", key, flush=True)
            finally:
                page.close()
                proc.terminate()
                try:
                    proc.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
    browser.close()
