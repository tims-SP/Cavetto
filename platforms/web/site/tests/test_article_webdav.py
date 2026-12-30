"""Run with Python and Playwright. Both origins are disposable loopback servers."""
from contextlib import contextmanager
from functools import cache
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import shutil
import sys
from threading import Event, Thread
import unittest

from playwright.sync_api import sync_playwright

MODULE = Path(__file__).resolve().parents[1] / "article-webdav.js"
sys.path.insert(0, str(MODULE.parents[3] / "tools"))
import package_web

webdav_module = cache(package_web.article_webdav_module)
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
            return self.reply(200, webdav_module(), "text/javascript")
        if self.path in ("/files-webdav.js", "/save-location.js"):
            return self.reply(200, (MODULE.parent / self.path[1:]).read_bytes(), "text/javascript")
        if self.path == "/favicon.ico":
            return self.reply(204)
        case = self.record()
        if case == "redirect":
            return self.reply(307)
        if self.path not in self.server.files:
            return self.reply(404)
        if self.server.pause_read:
            self.server.read_started.set()
            self.server.release.wait(10)
            try:
                self.reply(200, self.server.files[self.path])
            except ConnectionError:
                pass  # Revocation closed the connection.
            return
        data = self.server.files[self.path]
        body = {"short": data[:-1], "long": data + b"x", "changed": b"X" + data[1:]}.get(case, data)
        self.reply(206 if case == "partial" else 200, body)


@contextmanager
def serve():
    with ThreadingHTTPServer(("127.0.0.1", 0), Server) as server:
        server.calls, server.preflight, server.files, server.leaks = [], [], {}, []
        server.committed, server.release = Event(), Event()
        server.pause_read, server.read_started = False, Event()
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


def expire_after(page, operation, *, late_signal):
    # Expire the next request after real I/O completes, before its result
    # reaches the caller. Keep the host grant live throughout the race.
    page.evaluate("""([operation, lateSignal]) => {
      const deadline = new AbortController();
      const timeout = AbortSignal.timeout;
      AbortSignal.timeout = () => {
        AbortSignal.timeout = timeout;
        return deadline.signal;
      };
      const host = operation === "fetch" ? window : crypto.subtle;
      const original = host[operation];
      host[operation] = async (...args) => {
        host[operation] = original;
        const value = await original.apply(host, args);
        if (lateSignal) {
          // Microtasks may resume before the timeout event is delivered.
          const now = performance.now.bind(performance);
          performance.now = () => now() + 30_000;
        } else {
          deadline.abort();
        }
        return value;
      };
    }""", [operation, late_signal])


class ArticleWebDAV(unittest.TestCase):
    @staticmethod
    def open_files(page, site):
        page.goto(site.url)
        page.evaluate("""async () => {
          const meta = document.createElement("meta");
          meta.name = "cavetto-webdav";
          meta.content = "/dav/";
          document.head.append(meta);
          const {filesWebDAV} = await import("/files-webdav.js");
          window.files = filesWebDAV(() => {});
        }""")
        page.get_by_role("button", name="Choose WebDAV folder").click()
        page.get_by_role("button", name="Allow for this tab").click()

    def test_files_rechecks_source_access_across_digest_create_and_readback(self):
        with serve() as site, sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=shutil.which("chromium"))
            page = browser.new_page()
            self.open_files(page, site)
            page.evaluate("""({name, data, sha256}) => {
              const fetch = window.fetch.bind(window);
              window.upload = async revokeDuring => {
                const picker = {};
                const id = files.project(picker, null, false).remoteOffer.id;
                const transfer = files.claim(id, picker, null, () => true);
                let current = true;
                window.fetch = (url, options) => {
                  const request = fetch(url, options);
                  if (options.method === revokeDuring) current = false;
                  return request;
                };
                const pending = transfer.send({name, bytes:new Uint8Array(data), sha256}, () => {}, () => current);
                if (revokeDuring === "digest") current = false;
                return pending;
              };
            }""", dict(name=NAME, data=list(DATA), sha256=DIGEST))
            path = "/dav/" + NAME
            self.assertEqual(page.evaluate("upload", "digest"), {"status": "failed"})
            self.assertEqual(site.calls, [])
            self.assertEqual(page.evaluate("upload", "PUT"), {"status": "unknown"})
            self.assertEqual(site.calls, [("PUT", path, "*")])
            self.assertEqual(site.files.pop(path), DATA)
            site.calls.clear()
            self.assertEqual(page.evaluate("upload", "GET"), {"status": "unknown"})
            self.assertEqual(site.calls, [("PUT", path, "*"), ("GET", path, None)])
            browser.close()

    def test_files_journal_requires_an_exact_version_before_reporting_an_outcome(self):
        with serve() as site, sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=shutil.which("chromium"))
            page = browser.new_page()
            self.open_files(page, site)
            page.evaluate("""() => {
              window.restore = entry => {
                const receipt = files.restore(entry);
                return [receipt.status, Boolean(files.project(null, receipt, false).remoteCheck)];
              };
              window.replaceCheck = entry => {
                const receipt = files.restore(entry);
                const id = files.project(null, receipt, false).remoteCheck.id;
                const claimed = files.claim(id, null, receipt, () => true);
                const before = claimed.live();
                const replaced = files.restore(entry);
                const next = files.project(null, replaced, false).remoteCheck.id;
                const picker = {};
                const choice = files.project(picker, replaced, false).remoteOffer.id;
                files.restore(null);
                return [before, claimed.live(), next !== id,
                  files.project(picker, null, false).remoteOffer.id === choice];
              };
            }""")
            version = dict(webdav=1, bytes=len(DATA), sha256=DIGEST)
            self.assertEqual(page.evaluate("replaceCheck", dict(version, result=None)),
                             [True, False, True, True])
            for result in (None, {"status": "unknown"}, {"status": "saved"}, {"status": "recovered"}):
                self.assertEqual(page.evaluate("restore", dict(version, result=result)), ["unknown", True])
            for status in ("conflict", "failed", "cancelled"):
                entry = dict(version, result={"status": status})
                self.assertEqual(page.evaluate("restore", entry), [status, False])
                for changes in ({"sha256": ""}, {"bytes": 262145}, {"folder": "Documents"},
                                {"result": {"status": status, "file": NAME}}):
                    self.assertEqual(page.evaluate("restore", {**entry, **changes}), ["unknown", False])
            self.assertEqual(site.calls, [])
            browser.close()

    def test_metadata_after_restart(self):
        with serve() as site, serve() as other, sync_playwright() as pw:
            executable = shutil.which("chromium")
            browser = pw.chromium.launch(executable_path=executable)
            page = browser.new_page()
            page.goto(site.url + "/policy")
            directory = site.url + "/lost/"
            path = "/lost/" + NAME
            page.evaluate(SETUP, dict(directory=directory, name=NAME, sha256=DIGEST,
                                      data=list(DATA), allow=["create"]))
            page.click("#create")
            self.assertEqual(page.evaluate("window.result"), {"status": "unknown"})
            browser.close()
            self.assertEqual(site.files[path], DATA)
            self.assertEqual(site.calls, [("PUT", path, "*")])
            site.calls.clear()

            # No original text, handle or grant crosses the process boundary.
            browser = pw.chromium.launch(executable_path=executable)
            page = browser.new_page()
            page.goto(site.url + "/policy")
            page.evaluate("""async meta => {
              const {verifyArticleWebDAV: verify} = await import("/article-webdav.js");
              document.cookie = "fixture=private; Path=/";
              const lease = new AbortController();
              let grant;
              const host = {signal:lease.signal, developmentLoopback:true, authorize(scope) {
                const fresh = grant;
                grant = null;
                return fresh && Object.isFrozen(scope) && scope.directory === meta.directory &&
                  scope.target === meta.directory + meta.name && scope.name === meta.name &&
                  scope.bytes === fresh.bytes && scope.sha256 === fresh.sha256 &&
                  scope.method === "GET" && scope.purpose === "verify";
              }};
              window.revoke = () => lease.abort();
              window.probe = (change, options) => verify({...meta, ...change}, {...host, ...options});
              document.getElementById("verify").onclick = event => {
                grant = event.isTrusted ? {...meta, ...window.change} : null;
                window.result = probe(window.change);
                grant = null;
              };
            }""", dict(directory=directory, name=NAME, sha256=DIGEST, bytes=len(DATA)))
            denied = {"status": "denied"}
            unknown = {"status": "unknown"}
            self.assertEqual(page.evaluate("probe()"), denied)
            invalid = [{"directory": other.url + "/lost/"}, {"directory": directory + "../"},
                       {"name": "../" + NAME}, {"sha256": DIGEST[:16]}, {"sha256": "0" * 64},
                       *[{"bytes": n} for n in (0, -1, 1.5, str(len(DATA)), 262145)]]
            for change in invalid:
                self.assertEqual(page.evaluate("c => probe(c, {authorize:() => true})", change), denied)
            self.assertEqual(page.evaluate("probe({}, {authorize:async () => true})"), denied)
            self.assertEqual(page.evaluate("""() => {
              const c = new AbortController();
              return probe({}, {signal:c.signal, authorize() { c.abort(); return true; }});
            }"""), denied)
            page.evaluate("window.change = {directory:location.origin + '/other/'}")
            page.click("#verify")
            self.assertEqual(page.evaluate("window.result"), denied)
            page.evaluate("delete window.change")
            self.assertFalse(site.calls or other.calls)

            page.click("#verify")
            self.assertEqual(page.evaluate("window.result"),
                             dict(status="recovered", file=NAME, bytes=len(DATA), sha256=DIGEST))
            self.assertEqual(page.evaluate("probe()"), denied)
            # Same filename prefix, incorrect full digest.
            page.evaluate("sha256 => { window.change = {sha256}; }", DIGEST[:16] + "0" * 48)
            page.click("#verify")
            self.assertEqual(page.evaluate("window.result"), unknown)
            page.evaluate("delete window.change")
            for body in (b"X" + DATA[1:], DATA[:-1], DATA + b"x", None):
                if body is None:
                    del site.files[path]
                else:
                    site.files[path] = body
                page.click("#verify")
                self.assertEqual(page.evaluate("window.result"), unknown)

            site.files[path] = DATA
            for late_signal in (False, True):
                expire_after(page, "digest", late_signal=late_signal)
                page.click("#verify")
                self.assertEqual(page.evaluate("window.result"), unknown)
                page.evaluate("delete performance.now")
            site.pause_read = True
            page.click("#verify")
            self.assertTrue(site.read_started.wait(5))
            page.evaluate("revoke()")
            self.assertEqual(page.evaluate("window.result"), unknown)
            site.release.set()
            page.click("#verify")
            self.assertEqual(page.evaluate("window.result"), denied)
            self.assertEqual(site.calls, [("GET", path, None)] * 9)
            self.assertFalse(site.preflight or other.preflight or other.calls or site.leaks)
            self.assertEqual(site.files[path], DATA)
            methods = [method for method, _, _ in site.calls]
            print(json.dumps(dict(browser=browser.version, before_restart="unknown", after_restart="recovered",
                                  get=methods.count("GET"), put=methods.count("PUT"), other_origin=len(other.calls),
                                  leaked_headers=len(site.leaks))))
            browser.close()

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

            for case, late_signal in (("late", False), ("late-clock", True)):
                prepare(case)
                expire_after(page, "fetch", late_signal=late_signal)
                click("create", "unknown")
                self.assertEqual(page.evaluate("scopes"), ["create"])
                self.assertEqual(dav.files[f"/{case}/" + NAME], DATA)
                page.evaluate("delete performance.now")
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
            expected = [("PUT", "ok"), ("GET", "ok"), ("PUT", "ok"), ("PUT", "late"), ("PUT", "late-clock"),
                        ("PUT", "lost"), ("GET", "lost"), ("GET", "absent"), ("PUT", "no-read"),
                        ("PUT", "pause"), ("PUT", "opaque")]
            expected += [("PUT", code) for code in ("409", "403", "204", "503", "307")]
            expected += [(method, case) for case in ("redirect", "changed", "short", "long", "partial")
                         for method in ("PUT", "GET")]
            self.assertEqual(dav.calls, [(m, f"/{case}/{NAME}", "*" if m == "PUT" else None)
                                         for m, case in expected])
            self.assertTrue(dav.preflight)
            for path, method in dav.preflight:
                self.assertIn((method, path, "*"), dav.calls)
            print(json.dumps(dict(browser=browser.version, results=results, calls=len(dav.calls),
                                  same_origin=len(site.calls), preflight=len(dav.preflight), leaked_headers=dav.leaks)))
            browser.close()


if __name__ == "__main__":
    unittest.main()
