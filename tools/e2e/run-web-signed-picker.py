"""Chromium test of production review dialogs. Uses the native build of the
same web_verify_app verifier, signed fixtures and one disposable catalog row.
No launch, fabricated first-frame receipt or Preview bridge.
"""
import argparse
import base64
import json
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile

from playwright.sync_api import sync_playwright

product = runpy.run_path(str(Path(__file__).with_name("run-web-product.py")))
web = Path(__file__).resolve().parents[2] / "platforms/web"
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_han import CHARS
from package_web import stage_review_font


def exercise(page, args):
    def verify(package, key):
        raw = b"\0" + base64.b64decode(key) + base64.b64decode(package)
        return json.loads(subprocess.run([args.verifier], input=raw, stdout=subprocess.PIPE,
                                         check=True, timeout=10).stdout)

    page.expose_function("inspectSigned", verify)
    package = args.package.read_bytes()
    key = args.public.read_bytes()
    sample = [base64.b64encode(data).decode() for data in (package, key)]
    info = verify(*sample)
    assert set(info["capabilities"]) == {"storage.app", "file.picker"}
    upgrade = verify(base64.b64encode(args.update.read_bytes()).decode(), sample[1])
    assert upgrade["id"] == info["id"] and upgrade["version"] > info["version"]
    assert upgrade["capabilities"] == ["file.picker"]

    def setup(state):
        return page.evaluate("""async ([state, data, publicKey]) => {
          const {packageReview} = await import("./package-review.js");
          const digest = async bytes => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
            n => n.toString(16).padStart(2, "0")).join("");
          const decode = value => Uint8Array.from(atob(value), c => c.charCodeAt(0));
          const encode = bytes => btoa(Array.from(bytes, x => String.fromCharCode(x)).join(""));
          const verify = (bytes, key) => inspectSigned(encode(bytes), encode(key));
          const info = await inspectSigned(data, publicKey);
          const {id, publisher, version, digest:hash} = info;
          if (state === "new") sessionStorage.removeItem(id);
          if (state === "disabled" || state === "granted") {
            const active = {slot:"a", version, digest:hash, storage:"granted", epoch:1, revision:1, frame:1};
            sessionStorage.setItem(id, JSON.stringify({schema:1, id, publisher, publicKey:[...decode(publicKey)],
              active, highest:version, digest:hash, state:"stable", candidate:null,
              installation:crypto.randomUUID(), enabled:state !== "disabled"}));
          }
          if (state === "uninstalled") {
            sessionStorage.setItem(id, JSON.stringify({schema:1, id, publisher, publicKey:[...decode(publicKey)],
              active:null, highest:version, digest:hash, state, candidate:null}));
          }
          const store = {
            ids:async () => [id],
            read:async () => JSON.parse(sessionStorage.getItem(id)),
            select:async (name, row) => {
              if (name !== id) throw Error("Wrong app");
              sessionStorage.setItem(id, JSON.stringify(row));
            },
            load:async () => decode(data).buffer,
          };
          const initial = await store.read();
          window.review = packageReview(store, digest, {verify, hostModule:{},
            open:() => {throw Error("A review must never start a VM");}});
          await review.recover();
          if (review.incomplete) throw Error("Catalog unavailable");
          return initial;
        }""", [state, *sample])

    def disclose(selector):
        text = page.locator(selector + " [role=status]").inner_text()
        print(text, flush=True)
        assert "file.picker" in text and "unavailable" in text

    def select(source):
        for control, path in (("#package-file", source), ("#package-key", args.public)):
            with page.expect_file_chooser() as selection:
                page.locator(control).click()
            selection.value.set_files(path)

    if any(ord(c) in CHARS and c.isalnum() for c in info["name"]):
        setup("new")
        page.evaluate("review.show()")
        dialog = page.locator("#package-review")
        page.route("**/fonts/CavettoHan-Regular.otf", lambda route: route.fulfill(
            status=200, content_type="font/otf", body=b"wrong generation"), times=1)
        select(args.package)
        dialog.locator("[role=status]").filter(has_text="Could not load the app name font").wait_for()
        assert not dialog.locator("dd").count()
        assert dialog.locator("#package-approve").is_hidden() and dialog.locator("#package-deny-storage").is_hidden()
        assert not page.evaluate("review.installed.length")
        # Hold the real decoded face until a later dialog owns the same DOM.
        page.evaluate("""() => {
          const load = FontFace.prototype.load;
          FontFace.prototype.load = async function() {
            if (!this.family.includes("Cavetto Han")) return load.call(this);
            FontFace.prototype.load = load;
            const face = await load.call(this);
            await new Promise(resolve => { window.resumeName = resolve; });
            return face;
          };
        }""")
        select(args.package)
        page.wait_for_function("() => typeof window.resumeName === 'function'")
        assert not dialog.locator("dd").count()
        assert dialog.locator("#package-approve").is_hidden() and dialog.locator("#package-deny-storage").is_hidden()
        dialog.locator("#package-close").click()
        page.evaluate("""async () => {
          review.show();
          window.resumeName();
          delete window.resumeName;
          await new Promise(resolve => requestAnimationFrame(resolve));
        }""")
        assert dialog.locator("#package-file").is_visible() and not dialog.locator("dd").count()
        assert dialog.locator("#package-approve").is_hidden() and dialog.locator("#package-deny-storage").is_hidden()
        assert not page.evaluate("[...document.fonts].some(face => face.family.includes('Cavetto Han'))")
        dialog.locator("#package-close").click()

    for state in ("new", "uninstalled", "granted"):
        updating = state == "granted"
        selected = upgrade if updating else info
        source = args.update if updating else args.package
        setup(state)
        page.evaluate("review.show()")
        select(source)
        page.locator("#package-approve").wait_for()
        identity = page.locator("#package-review dd").first
        assert identity.evaluate("""row => {
          const panel = row.closest("dialog").getBoundingClientRect(), box = row.getBoundingClientRect();
          return document.activeElement === row && box.top >= panel.top && box.bottom <= panel.bottom;
        }""")
        page.keyboard.press("Tab")
        assert page.locator("#package-close").evaluate("button => document.activeElement === button")
        fields = page.locator("#package-review dd").all_text_contents()
        assert fields == [selected["name"], selected["id"], str(selected["version"]), selected["publisher"],
                          selected["digest"], ", ".join(selected["capabilities"])]
        assert page.locator("#package-deny-storage").is_visible() == (not updating)
        expected = "Trust publisher and install" if updating else "Trust, allow storage and install"
        assert page.locator("#package-approve").inner_text() == expected
        disclose("#package-review")
        page.locator("#package-close").click()
        assert page.evaluate("review.installed.length") == int(updating)

    setup("disabled")
    page.evaluate("review.reviewStorage(review.installed[0])")
    assert page.locator("#installed-app").is_hidden()

    def check_row(actual, expected):
        # JSON distinguishes a Boolean from the numbers 0 and 1.
        assert json.dumps(actual, sort_keys=True) == json.dumps(expected, sort_keys=True)

    def saved_row():
        return page.evaluate("id => JSON.parse(sessionStorage.getItem(id))", info["id"])

    expected = None
    for state, button in (("granted", "Block"), ("reopen", "Allow")):
        page.reload()
        initial = setup(state)
        if expected is None:
            expected = initial
        else:
            check_row(initial, expected)
        page.evaluate("review.reviewStorage(review.installed[0])")
        permission = page.locator("#installed-permission")
        permission.wait_for()
        assert permission.inner_text() == button + " private storage"
        disclose("#installed-app")
        permission.click()
        disclose("#installed-app")
        page.locator("#installed-cancel").click()
        check_row(saved_row(), expected)
        assert permission.inner_text() == button + " private storage"
        permission.click()
        permission.click()
        page.locator("#installed-app").wait_for(state="hidden")
        # Only private storage may change. A legitimate app ID can contain "picker".
        expected["active"]["storage"] = "denied" if button == "Block" else "granted"
        check_row(saved_row(), expected)
    assert not page.workers


def main():
    if not __debug__:
        raise RuntimeError("Assertions required")
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("verifier", "package", "update", "public"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--executable", default=shutil.which("chromium"))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder, sync_playwright() as pw:
        site = Path(folder)
        for name in ("_headers", "index.html", "site.css", "package-review.js", "app-storage.js", "verify-app.js"):
            shutil.copy(web / "site" / name, site)
        for name in ("cavetto-local-file.js", "cavetto-wasi.js"):
            shutil.copy(web / name, site)
        (site / "start.js").write_text("")  # dialogs only
        (site / "apps").mkdir()
        (site / "apps/releases.js").write_text(
            "export const verifierIntegrity = undefined;\n" + stage_review_font(site), encoding="utf-8")
        with product["serve"](site, []) as origin:
            with pw.chromium.launch(executable_path=args.executable) as browser:
                print("Chromium", browser.version)
                page = browser.new_page()
                page.set_default_timeout(12000)
                errors = []
                page.on("pageerror", lambda e: errors.append(str(e)))
                page.goto(origin)
                exercise(page, args)
                assert not errors
                print("PASS signed install and upgrade reviews, disabled catalog, block, reopen and allow")


if __name__ == "__main__":
    main()
