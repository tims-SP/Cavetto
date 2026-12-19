"""Offline PR #167 browser regressions. Requires Playwright and Chromium.

Spec: docs/design-system/prototypes/README.md (FTR-ECO-002, FTR-IFC-003)
"""
import json
from pathlib import Path
import shutil
import unittest

try:
    from playwright.sync_api import sync_playwright, expect
except ImportError:
    sync_playwright = None

ROOT = Path(__file__).resolve().parents[2]
HTML = ROOT / "docs/design-system/prototypes/cavetto-core-gui.html"


@unittest.skipUnless(sync_playwright and shutil.which("chromium"), "requires Playwright and Chromium")
class Prototype(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        runtime = sync_playwright().start()
        cls.addClassCleanup(runtime.stop)
        cls.browser = runtime.chromium.launch(executable_path=shutil.which("chromium"))
        cls.addClassCleanup(cls.browser.close)

    def setUp(self):
        self.page = self.browser.new_page(viewport={"width": 1320, "height": 880})
        self.addCleanup(self.page.close)
        self.errors = []
        self.page.on("pageerror", lambda error: self.errors.append(str(error)))
        self.page.on("request", lambda req: self.errors.append(req.url) if req.url.startswith("http") else None)
        self.page.set_default_timeout(3000)
        self.page.set_content(HTML.read_text(encoding="utf-8"))

    def tearDown(self):
        self.assertEqual(self.errors, [])

    def click(self, key):
        self.page.locator(f'[data-op="{key}"]').first.click()

    def tool(self, key):
        self.page.locator(f'[data-tool="{key}"]').click()

    def upload(self, selector, name, data):
        self.page.locator(selector).set_input_files(
            {"name": name, "mimeType": "text/plain", "buffer": data.encode()}
        )

    def test_mcp_single_owner_and_log_lifecycle(self):
        page = self.page
        self.click("go:control")
        self.click("go:mcp")
        self.assertEqual(page.locator('[data-op="mcpToggle"]').count(), 1)
        self.assertLess(page.locator(".logrow").first.bounding_box()["y"], 830)
        self.click("freeze")
        self.click("ping")
        self.assertEqual(page.locator(".logrow").count(), 4)
        self.click("freeze")
        self.assertEqual(page.locator(".logrow").count(), 6)
        page.locator("#connection summary").click()
        self.click("transport:stdio")
        expect(page.locator("#connection")).to_contain_text("cavetto-dev mcp-stdio")
        self.click("transport:http")
        page.locator("#catalog summary").click()
        expect(page.locator("#toolRows button")).to_have_count(144)
        page.fill("#toolSearch", "app.reload")
        self.click("tool:app.reload")
        self.click("probe:app.reload")
        page.select_option("[data-option=logStatus]", "warn")
        expect(page.locator(".logrow")).to_have_count(2)
        self.click("log:0")
        expect(page.locator("dialog")).to_contain_text("Controller")
        page.keyboard.press("Escape")
        data = [
            {"method": "tools/call", "params": {"name": "session.status", "token": "private"},
             "status": "ok", "duration": 5},
            {"method": "ui.observe", "error": {"message": "private"}, "time": "13:44:00"},
        ]
        self.upload("#mcpImport", "logs.jsonl", "\n".join(map(json.dumps, data)))
        expect(page.locator(".logrow")).to_have_count(2)
        page.fill("#logSearch", "observe")
        expect(page.locator(".logrow")).to_have_count(1)
        with page.expect_download() as dl:
            self.click("exportLogs")
        text = dl.value.path().read_text()
        self.assertNotIn("private", text)
        self.assertEqual([row["status"] for row in json.loads(text)], ["error"])
        self.upload("#mcpImport", "bad.json", "{")
        expect(page.locator("#toast")).to_contain_text("JSON")
        expect(page.locator(".logrow")).to_have_count(1)
        self.click("clearLogs")
        self.click("clearConfirmed")
        expect(page.locator(".logrow")).to_have_count(0)
        self.click("source:demo")
        self.click("go:control")
        self.click("server")
        self.click("go:settings")
        self.click("category:services")
        self.assertEqual(page.locator("[data-op=mcpToggle]").count(), 0)
        self.click("go:control")
        self.click("go:mcp")
        self.click("ping")
        expect(page.locator(".logrow").first).to_contain_text("失败")

    def test_books_and_targeted_export(self):
        self.click("go:books")
        self.upload("#bookFile", "example.txt", "a" * 600 + "second page")
        self.click("book:2")
        self.click("mark")
        self.click("excerpt")
        self.click("nextPage")
        self.click("excerpt")
        with self.page.expect_download() as dl:
            self.click("exportExcerpt:0")
        self.assertIn("second page", dl.value.path().read_text())
        self.click("shelf")
        self.click("removeBook:2")
        expect(self.page.locator("dialog")).to_contain_text("example.txt")
        self.click("dropBook:2")
        expect(self.page.locator("main")).not_to_contain_text("example.txt")

    def test_no_implicit_navigation_or_cast_change(self):
        page = self.page
        self.click("go:reader")
        self.tool("articlePage")
        self.tool("collect")
        expect(page.locator("h1")).to_have_text("订阅阅读")
        self.click("go:apps")
        self.click("go:board")
        self.click("save:0")
        self.click("store:0:Documents")
        expect(page.locator("h1")).to_have_text("暂存板")
        self.click("go:activity")
        self.click("stop")
        expect(page.locator("main")).to_contain_text("已取消")
        self.click("go:apps")
        self.click("go:video")
        for action in ("scan", "receiver:0", "cast", "scan", "receiver:1", "remote"):
            self.tool(action)
        expect(page.locator("#casting")).to_contain_text("停止投屏")
        expect(page.locator("#casting")).to_contain_text("山谷 · 晨光 → 客厅电视")
        self.tool("cast")
        self.tool("choose-subtitle")
        self.tool("subtitle:2")
        expect(page.locator("#video-subtitles")).to_contain_text("晨光.vtt")
        self.click("go:apps")
        self.click("go:files")
        self.tool("entry:2")
        self.assertEqual(page.locator("[data-tool*=subtitle]").count(), 0)

    def test_layout_and_navigation(self):
        page = self.page
        self.click("arrange")
        self.click("duplicate:0")
        self.click("visible:1")
        self.click("addBlock:news")
        self.click("arrange")
        expect(page.locator("#modules")).to_contain_text("最新订阅")
        page.keyboard.press("Control+k")
        page.fill("#searchPage", "debug.status")
        page.keyboard.press("Enter")
        expect(page.locator("main")).to_contain_text("debug.status")
        self.click("go:settings")
        self.click("category:appearance")
        self.click("theme:dark")
        for width in (1320, 390):
            page.set_viewport_size({"width": width, "height": 820})
            for key in ("home", "apps", "activity", "reader", "books", "board", "files",
                        "images", "video", "control", "mcp", "settings"):
                section = key
                if key in ("reader", "books", "board", "files", "images", "video"):
                    section = "apps"
                    self.click("go:apps")
                if key == "mcp":
                    section = "control"
                self.click("go:" + key)
                expect(page.locator("main h1")).to_be_visible()
                expect(page.locator("nav [aria-current=page]")).to_have_attribute("data-op", "go:" + section)
                self.assertTrue(page.locator("#canvas-scroll").evaluate(
                    "el=>el.scrollWidth<=el.clientWidth+1"), (key, width))

    def test_centered_top_navigation_and_history(self):
        page = self.page
        tabs = page.locator("header nav button")
        expect(tabs).to_have_text(["Home", "Apps", "Activity", "Control", "Settings"])
        expect(page.locator("aside")).to_have_count(0)
        for width in (1440, 1024, 768, 390, 320):
            page.set_viewport_size({"width": width, "height": 820})
            boxes = tabs.evaluate_all("items => items.map(t => t.getBoundingClientRect().toJSON())")
            self.assertLess(abs((boxes[0]["left"] + boxes[-1]["right"]) / 2 - width / 2), 2)
            self.assertTrue(all(0 <= b["left"] < b["right"] <= width for b in boxes))
            self.assertEqual(len({b["top"] for b in boxes}), 1)
            self.assertLessEqual(boxes[0]["bottom"], page.locator("main").bounding_box()["y"])
        self.click("go:control")
        self.click("go:mcp")
        self.click("back")
        expect(page.locator("h1")).to_have_text("开发控制台")
        self.click("forward")
        expect(page.locator("h1")).to_have_text("MCP")
        page.keyboard.press("Control+1")
        expect(page.locator("#modules")).to_be_visible()
        self.click("go:apps")
        self.click("appsTab:skins")
        self.click("go:home")
        page.keyboard.press("Control+2")
        expect(page.locator('[data-op="appsTab:installed"]')).to_have_attribute("aria-pressed", "true")

    def test_feed_collect_and_save_readback(self):
        page = self.page
        self.click("go:reader")
        for xml in (
            "<rss><channel><item><title>Sample</title><description>First</description></item></channel></rss>",
            '<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>Sample</title><summary>First</summary></entry></feed>',
            json.dumps({"items": [{"title": "Sample", "content_text": "First"}]}),
        ):
            self.upload("#pick-feed", "test.xml", xml)
            expect(page.locator(".prose")).to_have_text("First")
        self.tool("collect")
        self.click("go:apps")
        self.click("go:board")
        expect(page.locator("main")).to_contain_text("Sample")
        self.click("save:1")
        self.click("store:1:Archive")
        self.click("go:activity")
        expect(page.locator('[data-op="receipt:0"]')).to_be_visible(timeout=7000)
        self.click("receipt:0")
        expect(page.locator("dialog")).to_contain_text("Archive/")
        with page.expect_download() as dl:
            self.click("savedFile:0")
        self.assertEqual(dl.value.path().read_text(), "Sample\n\nFirst\n")

    def test_generation_and_permissions(self):
        page = self.page
        self.click("go:apps")
        self.click("manage:files")
        self.click("perm:files:2")
        self.click("grant1:files:2")
        expect(page.locator('[data-op="perm:files:2"]')).to_have_text("模拟请求")
        self.click("perm:files:2")
        self.click("grant2:files:2")
        expect(page.locator('[data-op="perm:files:2"]')).to_have_text("撤销")
        self.click("activate:files:1")
        self.click("generation:files:1")
        expect(page.locator('[data-op="perm:files:2"]')).to_have_text("模拟请求")
        self.click("cleanApp:files")
        expect(page.locator('[data-op="cleanApp:files"]')).to_be_disabled()
        self.click("go:activity")
        self.click("activity:audit")
        expect(page.locator("main")).to_contain_text("代次变更")

    def preview(self, device):
        self.click("devices")
        self.click("device:" + device)
        expect(self.page.locator("#device-frame")).to_have_attribute("data-size", device)

    def test_iphone_tab_state_and_local_back(self):
        page = self.page
        self.preview("mobile")
        expect(page.locator("header nav, [data-op=forward]")).to_have_count(0)
        tabs = page.locator("nav button")
        expect(tabs).to_have_text(["首页", "应用", "活动", "控制", "设置"])
        for width in (390, 320):
            page.set_viewport_size({"width": width, "height": 750})
            self.assertTrue(tabs.evaluate_all("""items => items.every(t => {
                const r = t.getBoundingClientRect();
                return r.width >= 44 && r.height >= 44 && r.bottom <= innerHeight &&
                       r.top >= document.querySelector('main').getBoundingClientRect().bottom;
            })"""))
        self.click("go:control")
        page.get_by_label("控制台功能").select_option("ui")
        expect(page.locator("#geometry")).to_contain_text(".tabs")
        self.click("go:mcp")
        self.click("ping")
        expect(page.locator(".logrow").first).to_be_visible()
        self.click("go:settings")
        self.click("category:appearance")
        self.click("theme:dark")
        page.locator('[data-option="fontScale"]').select_option("16")
        self.click("go:control")
        expect(page.locator("h1")).to_have_text("MCP")
        stamp = page.locator(".logrow .num").first
        self.assertTrue(stamp.evaluate("el => el.scrollWidth <= el.clientWidth"))
        self.click("back")
        expect(page.locator("#geometry")).to_be_visible()
        expect(page.locator("[data-op=back]")).to_have_count(0)
        self.click("go:settings")
        expect(page.locator("h1")).to_have_text("外观与交互")
        self.click("back")
        expect(page.locator("h1")).to_have_text("设置")
        self.click("go:home")
        self.click("go:books")
        self.click("book:0")
        self.click("back")
        expect(page.locator("#bookFile")).to_have_count(1)
        self.click("back")
        expect(page.locator("#modules")).to_be_visible()

    def test_macos_and_windows_commands(self):
        page = self.page
        self.preview("macos")
        expect(page.locator("header kbd")).to_have_text("⌘ K")
        page.keyboard.press("Meta+,")
        expect(page.locator("h1")).to_have_text("设置")
        page.keyboard.press("Meta+[")
        expect(page.locator("#modules")).to_be_visible()
        page.keyboard.press("Meta+]")
        self.click("category:appearance")
        page.keyboard.press("Meta+k")
        expect(page.locator("#searchPage")).to_be_focused()
        page.keyboard.press("Escape")
        self.preview("windows")
        expect(page.locator("header kbd")).to_have_text("Ctrl K")
        expect(page.locator("header [data-op=forward]")).to_have_count(0)
        page.keyboard.press("Alt+ArrowLeft")
        expect(page.locator("h1")).to_have_text("设置")
        self.click("go:control")
        self.click("go:mcp")
        page.keyboard.press("Alt+ArrowLeft")
        expect(page.locator("h1")).to_have_text("开发控制台")
        page.keyboard.press("Alt+ArrowRight")
        expect(page.locator("h1")).to_have_text("MCP")
        page.keyboard.press("Control+k")
        expect(page.locator("#searchPage")).to_be_focused()

    def test_platform_detection_and_desktop_resize(self):
        for ua, device in (("iPhone", "mobile"), ("Macintosh", "macos"), ("Windows NT", "windows")):
            with self.subTest(device=device):
                page = self.browser.new_page(user_agent=ua, viewport={"width": 390, "height": 844})
                self.addCleanup(page.close)
                page.set_content(HTML.read_text(encoding="utf-8"))
                expect(page.locator("#device-frame")).to_have_attribute("data-size", device)
                expect(page.locator("header nav")).to_have_count(0 if device == "mobile" else 1)
                for width in (320, 768, 1160, 1366):
                    page.set_viewport_size({"width": width, "height": 844})
                    expect(page.locator("nav")).to_have_count(1)
                    self.assertTrue(page.locator("nav button").evaluate_all("""tabs => tabs.every(t => {
                        const box = t.getBoundingClientRect();
                        return box.left >= 0 && box.right <= innerWidth && t.scrollWidth <= t.clientWidth + 1;
                    })"""), (device, width))
