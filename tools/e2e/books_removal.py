"""Exercise the same Books selection, removal and restart on X11 and Web Preview."""
import hashlib
import json

if __package__:
    from .book_fixture import plain_text_revision
else:
    from book_fixture import plain_text_revision


def sources():
    return {f"{letter}.txt": f"Story {letter}\nPassage {letter}\n".encode() for letter in "abcd"}


def exercise_removal(view, session, originals, read_home):
    """Drive real controls. File reads always use the independently expected path."""
    def absent(name):
        if view.cli("query", "--id", name)["matches"] != []:
            raise AssertionError(f"Unexpected {name}")

    def intact():
        for name, data in originals.items():
            if read_home(name) != data:
                raise AssertionError(f"Modified original {name}")

    with session():
        view.click("nav-books", "book-candidate", "a.txt")
        for letter in "ab":
            view.click("book-import", "book-passage", "Story " + letter)
            view.click("book-page-next", "book-passage", "Passage " + letter)
            view.click("book-bookmark", "book-bookmark", "Remove bookmark")
        view.click("book-excerpt", "book-excerpt-text", "Passage b")
        view.node("book-candidate", "c.txt")
        view.click("book-remove", "book-warning", "b.txt")
        view.snapshot("pending")
        view.click("book-file-next", "book-candidate", "d.txt")
        absent("book-remove-confirm")
        view.click("book-file-prev", "book-candidate", "c.txt")
        absent("book-remove-confirm")
        view.click("book-remove", "book-warning", "b.txt")
        view.click("book-browse", "book-source-pick-1", "d.txt")
        view.click("book-source-pick-1", "book-candidate", "d.txt")
        absent("book-remove-confirm")
        view.node("book-count", "Books · 2")
        view.node("book-passage", "Passage b")
        view.snapshot("cancelled")

        # Open the other book, then deliberately return to the second
        # book and confirm only its removal.
        view.click("book-prev", "book-selection", "a.txt")
        view.click("book-select", "book-passage", "Passage a")
        view.click("book-next", "book-selection", "b.txt")
        view.click("book-select", "book-passage", "Passage b")
        view.click("book-remove", "book-warning", "b.txt")
        view.click("book-remove-confirm", "book-count", "Books · 1")
        view.node("book-selection", "a.txt")
        view.node("book-bookmark", "Remove bookmark")
        # Opening a different book must not silently switch its export target.
        absent("book-export")
        view.click("excerpt-pick-0", "book-excerpt-missing", "Source unavailable")
        view.node("book-excerpt-text", "Passage b")
        intact()
        view.snapshot("removed")

    with session():
        view.click("nav-books", "book-passage", "Passage a")
        view.node("book-selection", "a.txt")
        view.node("book-bookmark", "Remove bookmark")
        # Opening a different book must not silently switch its export target.
        absent("book-export")
        view.click("excerpt-pick-0", "book-excerpt-missing", "Source unavailable")
        view.node("book-excerpt-text", "Passage b")
        view.click("book-export", "book-status", "Excerpt exported")
        receipt = json.loads(view.node("book-receipt")[0]["value"])
        quote = f"Passage b\n\n— b.txt · b.txt · passage 2 · SHA-256 {plain_text_revision('b.txt', originals['b.txt'])}\n".encode()
        digest = hashlib.sha256(quote).hexdigest()
        path = f"Documents/books/excerpt-{digest[:12]}.md"
        if (receipt["status"] != "saved" or receipt["sha256"] != digest
                or receipt["file"] != path or read_home(path) != quote):
            raise AssertionError("Exported the wrong excerpt")
        view.report["receipt"] = receipt
        view.snapshot("reopened")

        # Reimport must start at the first passage without the old mark.
        view.node("book-candidate", path)
        view.click("book-file-next", "book-candidate", "b.txt")
        view.click("book-import", "book-passage", "Story b")
        view.click("book-excerpt-return", "book-passage", "Passage b")
        if view.node("book-bookmark")[0]["name"] != "Bookmark":
            raise AssertionError("Removed bookmark returned")
        view.node("book-excerpts", "Excerpts · 1")
        intact()
        view.snapshot("reimported")
