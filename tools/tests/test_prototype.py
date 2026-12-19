"""Offline PR #167 browser regressions. Requires Playwright and Chromium.

Spec: docs/design-system/prototypes/README.md (FTR-ECO-002, FTR-IFC-003)
"""
import io
import json
from pathlib import Path
import shutil
import unittest
import zipfile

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
        self.page.set_content(HTML.read_text(encoding="utf-8"), timeout=30000)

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
        expect(self.page.locator(".bookwall button.bookface").first).to_have_attribute("title", "打开 example.txt")
        self.click("book:0")
        self.click("mark")
        self.click("excerpt")
        self.click("nextPage")
        self.click("excerpt")
        with self.page.expect_download() as dl:
            self.click("exportExcerpt:0")
        self.assertIn("second page", dl.value.path().read_text())
        self.click("shelf")
        self.click("removeBook:0")
        expect(self.page.locator("dialog")).to_contain_text("example.txt")
        self.click("dropBook:0")
        expect(self.page.locator("main")).not_to_contain_text("example.txt")

    def test_no_implicit_navigation_or_cast_change(self):
        page = self.page
        self.click("go:reader")
        self.tool("articlePage")
        self.tool("collect")
        expect(page.locator(".readerdesk")).to_be_visible()
        self.click("go:home")
        self.click("go:board")
        self.click("x-bsel:1")
        self.click("save:1")
        self.click("store:1:Documents")
        expect(page.locator(".boarddesk")).to_be_visible()
        self.click("go:activity")
        self.click("stop")
        expect(page.locator("main")).to_contain_text("已取消")
        self.click("go:home")
        self.click("go:video")
        for action in ("scan", "receiver:0", "cast", "scan", "receiver:1"):
            self.tool(action)
        page.locator(".cinema details summary").click()
        self.tool("z-net")
        expect(page.locator("#playlist")).to_contain_text("daybreak.mp4", timeout=9000)
        expect(page.locator("#casting")).to_contain_text("停止投屏")
        expect(page.locator("#casting")).to_contain_text("花开 · 盛夏 → 客厅电视")
        self.tool("cast")
        self.tool("choose-subtitle")
        self.tool("subtitle:2")
        expect(page.locator("#video-subtitles")).to_contain_text("晨光.vtt")
        self.click("go:home")
        self.click("go:files")
        self.tool("folder:0")
        self.tool("entry:2")
        self.assertEqual(page.locator("[data-tool*=subtitle]").count(), 0)

    def test_layout_and_navigation(self):
        page = self.page
        self.click("arrange")
        self.click("duplicate:1")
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
                    section = "home"
                    self.click("go:home")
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
            self.tool("z-addfeed")
            self.upload("#sheet #pick-feed", "test.xml", xml)
            expect(page.locator(".readpane .typed")).to_have_text("First")
        self.tool("collect")
        self.click("go:home")
        self.click("go:board")
        expect(page.locator("main")).to_contain_text("Sample")
        self.click("x-bsel:1")
        self.click("save:1")
        self.click("store:1:Archive")
        self.click("go:activity")
        expect(page.locator('[data-op="receipt:local-4"]')).to_be_visible(timeout=7000)
        self.click("receipt:local-4")
        expect(page.locator("dialog")).to_contain_text("Archive/")
        with page.expect_download() as dl:
            self.click("savedFile:local-4")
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
                page.set_content(HTML.read_text(encoding="utf-8"), timeout=30000)
                expect(page.locator("#device-frame")).to_have_attribute("data-size", device)
                expect(page.locator("header nav")).to_have_count(0 if device == "mobile" else 1)
                for width in (320, 768, 1160, 1366):
                    page.set_viewport_size({"width": width, "height": 844})
                    expect(page.locator("nav")).to_have_count(1)
                    self.assertTrue(page.locator("nav button").evaluate_all("""tabs => tabs.every(t => {
                        const box = t.getBoundingClientRect();
                        return box.left >= 0 && box.right <= innerWidth && t.scrollWidth <= t.clientWidth + 1;
                    })"""), (device, width))

    def test_original_workspace_and_receipts(self):
        page = self.page
        expect(page.locator("html.dark.standard")).to_have_count(1)
        expect(page.locator(".dock button")).to_have_count(5)
        expect(page.locator("[data-op='go:board']")).to_have_count(1)
        expect(page.locator(".metrics")).to_contain_text("2 运行中 / 6 已安装")
        expect(page.locator(".notes")).to_contain_text("release-manifest.json")
        self.click("viewNote:0")
        expect(page.locator("dialog")).to_contain_text("8f4c12a9e03b")
        expect(page.locator("dialog [data-op^='save:']")).to_have_count(0)
        page.keyboard.press("Escape")
        self.click("receipt:tsk-8839")
        expect(page.locator("dialog")).to_contain_text("Archive/manifest-3a91d740.json")
        expect(page.locator("dialog")).to_contain_text("4820 B")
        expect(page.locator("dialog")).to_contain_text("原保存归属未确认")
        expect(page.locator("dialog [data-op^='savedFile:']")).to_have_count(0)
        page.keyboard.press("Escape")
        self.click("allTasks")
        expect(page.locator(".task-row")).to_have_count(3)
        self.click("receipt:tsk-8832")
        expect(page.locator("dialog")).to_contain_text("未生成文件")
        expect(page.locator("dialog")).not_to_contain_text("SHA-256")
        page.keyboard.press("Escape")
        self.click("activity:audit")
        expect(page.locator("main .item")).to_have_count(4)
        expect(page.locator("main")).to_contain_text("Allow (Visible Only)")
        self.click("go:apps")
        expect(page.locator("main [data-op^='go:']")).to_have_count(0)
        expect(page.locator("main")).to_contain_text("gen-8c2d-41a0")

    def test_storage_and_origin_edit_are_scoped(self):
        page = self.page
        self.click("go:settings")
        self.click("category:storage")
        for value in ("64 MB", "86.2 MB", "90.2 MB", "214.5 MB", "42 项"):
            expect(page.locator("main")).to_contain_text(value)
        self.click("cleanAll")
        self.click("clearCaches")
        expect(page.locator("main")).to_contain_text("214.5 MB")
        self.click("back")
        self.click("category:services")
        self.click("origin")
        expect(page.locator("#origin")).to_have_value("https://127.0.0.1\nhttps://localhost")
        page.fill("#origin", "https://localhost\nhttp://example.org")
        self.click("applyOrigin")
        expect(page.locator("dialog")).to_be_visible()
        page.fill("#origin", "https://example.org\nhttps://localhost")
        self.click("applyOrigin")
        expect(page.locator("main")).to_contain_text("https://example.org")

    def test_mounted_board_and_mini_share_content(self):
        page = self.page
        page.fill("#draft", "保留草稿")
        self.preview("mini")
        expect(page.locator("#draft")).to_have_value("保留草稿")
        self.click("note")
        expect(page.locator(".notes")).to_contain_text("保留草稿")
        self.click("mini:tasks")
        expect(page.locator(".task-row")).to_have_count(3)
        self.click("mini:control")
        expect(page.locator(".metrics")).to_contain_text("127.0.0.1:4173")
        expect(page.locator('[role="switch"]')).to_have_count(0)
        self.click("mini:board")
        self.click("expandMini")
        expect(page.locator(".boarddesk")).to_be_visible()
        expect(page.locator("main")).to_contain_text("保留草稿")

    def test_epub_reading_order_and_selected_note(self):
        book = io.BytesIO()
        with zipfile.ZipFile(book, "w", zipfile.ZIP_DEFLATED) as archive:
            archive.writestr("META-INF/container.xml",
                             '<container><rootfile full-path="Text/index.opf"/></container>')
            archive.writestr("Text/index.opf", """
                <package><manifest>
                    <item id="a" href="first.xhtml"/><item id="b" href="second.xhtml"/>
                </manifest><spine><itemref idref="b"/><itemref idref="a"/></spine></package>
            """)
            archive.writestr("Text/first.xhtml", "<p>Another chapter</p>")
            archive.writestr("Text/second.xhtml", "<p>Opening chapter</p>")
        self.click("go:books")
        self.page.locator("#bookFile").set_input_files(
            {"name": "demo.epub", "mimeType": "application/epub+zip", "buffer": book.getvalue()}
        )
        self.page.get_by_title("打开 demo.epub", exact=True).click()
        expect(self.page.locator("#passage")).to_have_text("Opening chapter")
        self.click("excerpt")
        self.click("nextPage")
        expect(self.page.locator("#passage")).to_have_text("Another chapter")
        self.click("x-send:0")
        self.click("go:home")
        self.click("go:board")
        self.click("x-btab:quote")
        expect(self.page.locator(".readpane .typed")).to_have_text("Opening chapter")

    def test_local_file_reference_after_rename(self):
        self.click("go:files")
        self.tool("z-text")
        self.page.fill("#fname", "draft.txt")
        self.page.fill("#answer", "local file")
        self.tool("z-newtext")
        expect(self.page.locator("#file-preview")).to_have_text("local file")
        self.tool("z-fref")
        self.tool("dav-rename")
        self.page.fill("#rename input", "finished.txt")
        self.page.locator("#rename button.primary").click()
        expect(self.page.locator(".inspector")).to_contain_text("finished.txt")
        self.click("go:home")
        self.click("go:board")
        self.click("x-btab:file")
        expect(self.page.locator(".readpane")).to_contain_text("路径已改变")
        expect(self.page.locator("[data-op=x-ref]")).to_have_count(0)

    def test_gallery_export_matches_selected_crop(self):
        self.click("go:images")
        self.tool("photo:1")
        preview = self.page.locator("#preview")
        expect(preview).to_have_attribute("alt", "雪线.jpg")
        self.tool("rotate")
        self.tool("square")
        self.tool("brightness_up")
        expect(self.page.locator("#light-level")).to_have_value("15")
        size = preview.evaluate("async img => {await img.decode(); return Math.min(img.naturalWidth,img.naturalHeight)}")
        with self.page.expect_download() as download:
            self.tool("export-image")
        self.assertEqual(download.value.suggested_filename, "雪线.png")
        data = download.value.path().read_bytes()
        self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(int.from_bytes(data[16:20], "big"), size)
        self.assertEqual(int.from_bytes(data[20:24], "big"), size)

    def test_mobile_list_detail_navigation(self):
        self.preview("mobile")
        for key, row, pane in (
            ("files", ".flist [data-tool^='entry:']", ".filedesk .inspector"),
            ("reader", ".story", ".readerdesk .readpane"),
            ("board", "[data-op^='x-bsel:']", ".boarddesk .readpane"),
        ):
            with self.subTest(app=key):
                self.click("go:" + key)
                expect(self.page.locator(pane)).to_be_hidden()
                self.page.locator(row).first.click()
                expect(self.page.locator(pane)).to_be_visible()
                expect(self.page.locator("nav [aria-current]")).to_have_attribute("data-op", "go:home")
                self.click("back")
                expect(self.page.locator(row).first).to_be_visible()
                self.click("back")
                expect(self.page.locator("#modules")).to_be_visible()
