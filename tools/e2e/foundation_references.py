"""Exercise last-known content, navigation cancellation and damaged Shell settings."""
import hashlib
import json
import math


def invalid_selection(page, library, storage, backend):
    """Invalidate only the test library's existing selection, never a user path."""
    if not page:
        path = storage.parent.parent / "system" / "presentation" / "shell.json"
        assert json.loads(path.read_text())["skin"] == "rows"
        path.write_text('{"skin":"broken","app":123}')
        return
    page.evaluate("""async ([library, backend]) => {
      const name = "system/presentation/shell.json";
      const invalid = {skin:"broken", app:123};
      if (backend === "IndexedDB") {
        const db = await new Promise((resolve, reject) => {
          const req = indexedDB.open(library);
          req.onsuccess = () => resolve(req.result);
          req.onerror = () => reject(req.error);
        });
        try {
          await new Promise((resolve, reject) => {
            const tx = db.transaction("state", "readwrite");
            const store = tx.objectStore("state");
            const get = store.get(name);
            get.onsuccess = () => {
              if (get.result?.skin !== "rows") return tx.abort();
              store.put(invalid, name);
            };
            tx.oncomplete = resolve;
            tx.onabort = () => reject(tx.error || Error("No persisted Shell selection"));
          });
        } finally { db.close(); }
      } else {
        const root = await (await navigator.storage.getDirectory()).getDirectoryHandle(library);
        const system = await root.getDirectoryHandle("system");
        const presentation = await system.getDirectoryHandle("presentation");
        const file = await presentation.getFileHandle("shell.json");
        if (JSON.parse(await (await file.getFile()).text()).skin !== "rows") throw Error("No persisted selection");
        const stream = await file.createWritable();
        await stream.write(JSON.stringify(invalid));
        await stream.close();
      }
    }""", [library, backend])


def check_unavailable_article(node, dispatch_click, *, by_point=False):
    assert node("board-title")["name"] == "Article unavailable"
    assert node("read-unavailable")["name"] == (
        "Reopen the original feed in Reader to read or save this article again."
    )
    button = node("save-as")
    assert button["states"]["enabled"] is False, button
    if by_point:
        # Native Rune excludes disabled controls from interactive ID hits.
        # Click the painted center and require the Host to echo that exact location.
        bounds = button["bounds"]
        assert bounds["coordinateSpace"] == "window-logical", bounds
        center = [bounds["x"] + bounds["width"] / 2, bounds["y"] + bounds["height"] / 2]
        result = dispatch_click("save-as", button, point=center)
        assert result["requestedTarget"] is None and result["routedNodeId"] is None, result
        point = result["resolvedPoint"]
        assert isinstance(point, list) and len(point) == 2, result
        assert all(type(v) in (int, float) and math.isclose(v, c, abs_tol=0.001, rel_tol=0)
                   for v, c in zip(point, center)), result
    else:
        result = dispatch_click("save-as", button)
        assert result["requestedTarget"] == "save-as", result
    assert result["route"] == "host_input", result
    assert result["eventDispatched"] is True and result["routedPublicId"] is None, result
    assert result["listenerInvoked"] is False and result["sceneCommitted"] is False, result
    keys = (
        "requestedTarget", "route", "sceneRevision", "eventDispatched", "routedPublicId",
        "listenerInvoked", "sceneCommitted",
    )
    if by_point:
        keys += ("resolvedPoint", "routedNodeId")
    return {key: result[key] for key in keys}


def verify_references(host, feed, storage, click, node, query, capture, read_file,
                      receipt, until, no_files, damage_skin, dispatch_click, *, native):
    # Same title and link. Only the second paragraph changes.
    title = "Project log"
    link = "https://example.org/issue"
    bodies = ["First entry. Original text.", "First entry. Revised text."]
    texts = [(title + "\n" + link + "\n\n" + body + "\n").encode() for body in bodies]
    digests = [hashlib.sha256(text).hexdigest() for text in texts]
    files = [storage / "Documents" / ("article-" + digest[:16] + ".txt") for digest in digests]
    saved = []

    def import_copy(index):
        feed.write_text(f"<rss><channel><item><title>{title}</title><link>{link}</link>"
                        f"<description>{bodies[index]}</description></item></channel></rss>")

    def check_reader(index):
        node("home")
        click("nav-reader")
        assert node("article-title")["name"] == title
        assert node("article-body")["name"] == bodies[index]

    def save(index):
        click("save-as")
        assert title in node("picker-title")["name"]
        click("save-documents")
        result = until(receipt)
        assert result == {"status":"saved", "sha256":digests[index], "bytes":len(texts[index]),
                          "file":files[index].relative_to(storage).as_posix()}, result
        assert read_file(files[index]) == texts[index]
        saved.append(result)

    import_copy(0)
    with host():
        check_reader(0)
        click("collect")
        click("nav-reader")
        click("collect")
        assert node("board-count")["name"].endswith("·  1")
        click("save-as")
        node("picker-title")
        click("nav-reader")
        click("nav-files")
        assert not query("picker-title") and not query("save-documents")
        assert until(receipt)["status"] == "cancelled" and no_files()
        capture("ref-abandoned")
        click("nav-board")
        save(0)
        click("skin-switch")
        assert node("skin-switch")["name"] == "Top tabs"
        capture("ref-original")
        damage_skin()

    import_copy(1)
    with host():
        check_reader(1)
        assert node("skin-switch")["name"] == "Sidebar"
        click("nav-board")
        rejected_click = check_unavailable_article(node, dispatch_click, by_point=native)
        assert not query("picker-title") and not query("save-documents")
        assert read_file(files[0]) == texts[0]
        capture("ref-stale")
        click("nav-reader")
        click("collect")
        assert node("board-count")["name"].endswith("·  2")
        assert node("board-title")["name"] == title
        save(1)
        assert read_file(files[0]) == texts[0]
        capture("ref-revised")

    import_copy(0)
    with host():
        check_reader(0)
        click("nav-board")
        assert node("board-title")["name"] == "Article unavailable"
        click("board-next")
        assert node("board-title")["name"] == title
        click("board-remove")
        assert node("board-title")["name"] == "Article unavailable"
        click("board-remove")
        assert not query("board-title")
        click("nav-files")
        assert sorted(node("file-list")["name"].splitlines()) == sorted(r["file"] for r in saved)
        for path, text in zip(files, texts):
            assert read_file(path) == text
        capture("ref-retained")
    return {"receipts":saved, "same_title_and_link":True, "deduplicated":True,
            "abandoned_picker":"cancelled", "invalid_skin":"default",
            "stale_reference":"denied", "rejected_click":rejected_click, "remaining_exports":2}
