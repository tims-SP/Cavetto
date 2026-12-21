"""Run with Python and Playwright. Both origins are disposable loopback servers."""
from contextlib import contextmanager
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import shutil
from threading import Event, Thread
import unittest

from playwright.sync_api import sync_playwright

MODULE = Path(__file__).resolve().parents[1] / "article-webdav.js"
DATA = "Autumn\n\nLeaves in the river. 秋\n".encode()
DIGEST = sha256(DATA).hexdigest()
NAME = "article-" + DIGEST[:16] + ".txt"


class Server(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, body=b"", mime="text/plain"):
        self.send_response(status)
        if not (self.path.startswith("/opaque/") and self.command == "PUT"):
            self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Access-Control-Allow-Methods", "PUT, GET")
        self.send_header("Access-Control-Allow-Headers", "If-None-Match, Content-Type")
        self.send_header("Content-Type", mime)
        if status == 307:
            self.send_header("Location", "/forbidden")
        self.end_headers()
        self.wfile.write(body)

    def do_OPTIONS(self):
        self.server.preflight.append((self.path, self.headers.get("Access-Control-Request-Method")))
        self.reply(204)

    def record(self):
        self.server.calls.append((self.command, self.path, self.headers.get("If-None-Match")))
        for key in ("Authorization", "Cookie", "Referer", "Proxy-Authorization"):
            if key in self.headers:
                self.server.leaks.append(key)
        return self.path.split("/")[1]

    def do_PUT(self):
        case = self.record()
        data = self.rfile.read(int(self.headers["Content-Length"]))
        if case.isdecimal():
            return self.reply(int(case))
        if self.path in self.server.files:
            return self.reply(412)
        self.server.files[self.path] = data
        if case == "pause":
            self.server.committed.set()
            self.server.release.wait(10)
            self.close_connection = True
            return
        if case == "lost":
            self.close_connection = True
            return
        self.reply(201)

    def do_GET(self):
        if self.path in ("/", "/policy"):
            policy = b""
            if self.path == "/policy":
                lines = (MODULE.parent / "index.html").read_bytes().splitlines()
                policy = next(line for line in lines if b"Content-Security-Policy" in line)
            controls = b'<button id="create">Save</button><button id="verify">Verify</button>'
            return self.reply(200, policy + controls, "text/html")
        if self.path == "/article-webdav.js":
            return self.reply(200, MODULE.read_bytes(), "text/javascript")
        if self.path == "/favicon.ico":
            return self.reply(204)
        case = self.record()
        if case == "redirect":
            return self.reply(307)
        if self.path not in self.server.files:
            return self.reply(404)
        data = self.server.files[self.path]
        body = {"short": data[:-1], "long": data + b"x", "changed": b"X" + data[1:]}.get(case, data)
        self.reply(206 if case == "partial" else 200, body)


@contextmanager
def serve():
    with ThreadingHTTPServer(("127.0.0.1", 0), Server) as server:
        server.calls, server.preflight, server.files, server.leaks = [], [], {}, []
        server.committed, server.release = Event(), Event()
        server.url = f"http://127.0.0.1:{server.server_port}"
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield server
        finally:
            server.release.set()
            server.shutdown()
            worker.join()


# The test host grants only the clicked operation on one exact article.
SETUP = """async ({directory, name, sha256, data, allow}) => {
  const {prepareArticleWebDAV} = await import("/article-webdav.js");
  const bytes = new Uint8Array(data);
  const lease = new AbortController();
  window.scopes = [];
  let grant;
  const host = {developmentLoopback:true, signal:lease.signal, authorize(scope) {
    scopes.push(scope.purpose);
    if (allow === "revoke") { lease.abort(); return true; }
    return Object.isFrozen(scope) && scope.directory === directory && scope.target === directory + name &&
      scope.name === name && scope.sha256 === sha256 && scope.bytes === data.length &&
      scope.method === (scope.purpose === "create" ? "PUT" : "GET") &&
      grant === (scope.purpose === "verify" ? "verify" : "create") && allow.includes(scope.purpose);
  }};
  const pending = prepareArticleWebDAV({directory, name, sha256, bytes}, host);
  bytes.fill(0);
  const handle = await pending;
  window.revoke = () => lease.abort();
  window.unapproved = () => handle.create();
  for (const method of ["create", "verify"]) {
    document.getElementById(method).onclick = event => {
      grant = event.isTrusted ? method : null;
      window.result = handle[method]().finally(() => { grant = null; });
    };
  }
}"""


class ArticleWebDAV(unittest.TestCase):
    def test_browser(self):
        with serve() as site, serve() as dav, sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=shutil.which("chromium"))
            page = browser.new_page()
            page.goto(site.url)
            page.evaluate("document.cookie = 'fixture=private; Path=/'")
            article = dict(data=list(DATA), sha256=DIGEST, name=NAME)
            results = []

            def prepare(case, allow=("create", "readback", "verify"), endpoint=dav):
                page.evaluate(SETUP, dict(article, allow=allow, directory=f"{endpoint.url}/{case}/"))

            def click(method, expected):
                page.click("#" + method)
                result = page.evaluate("window.result")
                self.assertEqual(result["status"], expected, result)
                self.assertNotIn(dav.url, json.dumps(result))
                results.append([method, result["status"], page.evaluate("scopes")])
                if expected in ("saved", "recovered"):
                    self.assertEqual(result, dict(status=expected, file=NAME, bytes=len(DATA), sha256=DIGEST))

            page.evaluate("""async ({url, name, sha256, data}) => {
              const {prepareArticleWebDAV: prepare} = await import("/article-webdav.js");
              const host = {authorize:() => true, signal:new AbortController().signal, developmentLoopback:true};
              const article = {name, sha256, bytes:new Uint8Array(data), directory:url + "/docs/"};
              async function invalid(input, authority = host) {
                try { await prepare(input, authority); } catch { return; }
                throw Error("Unexpected acceptance");
              }
              await invalid(article, {...host, developmentLoopback:false});
              await invalid(article, {...host, authorize:true});
              await prepare({...article, directory:"https://127.0.0.1/Tea%20time/"}, {...host, developmentLoopback:false});
              for (const directory of ["http://example.invalid/", url + "/../", url + "/%2e%2e/",
                    url + "/a%2fb/", url + "/%255c/", url + "/?token=x", url + "/#", url + "/a\\\\b/",
                    url.replace("://", "://user:pass@")]) await invalid({...article, directory});
              for (const change of [{name:"../"+name}, {name:name+"?x"}, {sha256:"0".repeat(64)},
                    {bytes:new Uint8Array(data.length)}, {bytes:new Uint8Array(262145)}]) {
                await invalid({...article, ...change});
              }
            }""", dict(article, url=dav.url))
            prepare("no-click")
            self.assertEqual(page.evaluate("unapproved()")["status"], "denied")
            prepare("denied", [])
            click("create", "denied")
            prepare("revoke", "revoke")
            click("create", "denied")
            self.assertEqual((dav.calls, dav.preflight), ([], []))

            prepare("ok")
            click("create", "saved")
            click("create", "denied")
            self.assertEqual(dav.files["/ok/" + NAME], DATA)
            self.assertEqual(page.evaluate("scopes"), ["create", "readback"])
            prepare("ok")
            click("create", "conflict")
            self.assertEqual(dav.files["/ok/" + NAME], DATA)

            prepare("lost")
            click("create", "unknown")
            self.assertEqual(page.evaluate("scopes"), ["create"])
            click("create", "denied")
            prepare("lost", ["verify"])
            click("verify", "recovered")
            self.assertEqual(page.evaluate("scopes"), ["verify"])
            prepare("absent", ["verify"])
            click("verify", "unknown")
            prepare("no-read", ["create"])
            click("create", "unknown")
            click("verify", "denied")
            prepare("pause")
            page.click("#create")
            self.assertTrue(dav.committed.wait(5))
            page.evaluate("revoke()")
            self.assertEqual(page.evaluate("window.result"), {"status": "unknown"})
            dav.release.set()
            click("verify", "denied")
            self.assertEqual(dav.files["/pause/" + NAME], DATA)
            prepare("opaque")
            click("create", "unknown")
            self.assertEqual(dav.files["/opaque/" + NAME], DATA)
            for case, status in [("409", "conflict"), ("403", "failed"), ("204", "unknown"),
                                 ("503", "unknown"), ("307", "unknown"), ("redirect", "unknown"),
                                 ("changed", "unknown"), ("short", "unknown"), ("long", "unknown"),
                                 ("partial", "unknown")]:
                prepare(case)
                click("create", status)
            page.goto(site.url + "/policy")
            prepare("blocked")
            click("create", "unknown")
            prepare("local", endpoint=site)
            click("create", "saved")
            self.assertEqual(site.calls, [("PUT", "/local/" + NAME, "*"), ("GET", "/local/" + NAME, None)])
            self.assertEqual(site.files["/local/" + NAME], DATA)
            self.assertFalse(site.preflight or site.leaks or dav.leaks)
            expected = [("PUT", "ok"), ("GET", "ok"), ("PUT", "ok"), ("PUT", "lost"),
                        ("GET", "lost"), ("GET", "absent"), ("PUT", "no-read"),
                        ("PUT", "pause"), ("PUT", "opaque")]
            expected += [("PUT", code) for code in ("409", "403", "204", "503", "307")]
            expected += [(method, case) for case in ("redirect", "changed", "short", "long", "partial")
                         for method in ("PUT", "GET")]
            self.assertEqual(dav.calls, [(m, f"/{case}/{NAME}", "*" if m == "PUT" else None)
                                         for m, case in expected])
            self.assertTrue(dav.preflight)
            for path, method in dav.preflight:
                self.assertIn((method, path, "*"), dav.calls)
            print(json.dumps(dict(browser=browser.version, results=results, calls=dav.calls, same_origin=site.calls,
                                  preflight=dav.preflight, leaked_headers=dav.leaks)))
            browser.close()


if __name__ == "__main__":
    unittest.main()
