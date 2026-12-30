from pathlib import Path
d=Path("tools/e2e")
p=d/'book_fixture.py'
assert not p.exists()
p.write_text('''"""Independent expected context for short, plain-text Books fixtures (FTR-ECO-002)."""
import hashlib
import json


def plain_text_revision(name, source):
    """These fixtures have one chapter and one short passage per nonempty line."""
    passages = [line.strip() for line in source.decode("utf-8").splitlines() if line.strip()]
    if not name.endswith(".txt") or not passages or any(len(line) > 320 for line in passages):
        raise ValueError("Expected short plain-text fixture passages")
    revision = hashlib.sha256(source).hexdigest()
    context = ["cavetto-book-rendered-v1", revision, "txt", name, "", [[0, name]], passages]
    encoded = json.dumps(context, ensure_ascii=False, separators=(",", ":")).encode()
    return hashlib.sha256(encoded).hexdigest()
''')
p=Path('tools/tests/test_book_fixture.py')
p.write_text('''"""Cross-check the expected Books export source against the shared fixture."""
import json
from pathlib import Path
import unittest

from tools.e2e.book_fixture import plain_text_revision


class RenderedContext(unittest.TestCase):
    def test_exact_parsed_context(self):
        path = Path(__file__).resolve().parents[2] / "tests/fixtures/book-context.json"
        fixture = json.loads(path.read_text(encoding="utf-8"))
        source = fixture["source"].encode()
        revision = plain_text_revision(fixture["name"], source)
        self.assertEqual(revision, fixture["expectedContext"])
        self.assertNotEqual(revision, fixture["expectedRawRevision"])
        self.assertNotEqual(revision, plain_text_revision("different.txt", source))

    def test_no_inference_for_other_reading_modes(self):
        for name, source in [("x.md", b"title"), ("y.txt", b""), ("z.txt", b"x" * 321)]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                plain_text_revision(name, source)
''')
p=d/'run-linux-books-removal.py'
s=p.read_text().replace('from foundation_x11 import', 'from book_fixture import plain_text_revision\nfrom foundation_x11 import')
old='            view.node("book-excerpt-missing", "Source unavailable")'
assert s.count(old)==2
s=s.replace(old,'''            # Opening a different book must not silently switch its export target.
            absent("book-export")
            view.click("excerpt-pick-0", "book-excerpt-missing", "Source unavailable")''')
s=s.replace("hashlib.sha256(sources['b.txt']).hexdigest()", "plain_text_revision('b.txt', sources['b.txt'])")
p.write_text(s)
p=d/'run-linux-foundation-retrieve.py'
s=p.read_text().replace('from foundation_task import','from book_fixture import plain_text_revision\nfrom foundation_task import')
s=s.replace('SHA-256 {hashlib.sha256(article).hexdigest()}','SHA-256 {plain_text_revision(name, article)}')
s=s.replace('''            view.click("book-import", "book-selection", quote)
            view.node("book-excerpt-text", body)''','''            view.click("book-import", "book-selection", quote)
            require(not cli("query", "--id", "book-export")["matches"],
                    "Imported Markdown implicitly selected a different source's excerpt")
            view.click("excerpt-pick-0", "book-excerpt-text", body)''')
p.write_text(s)
p=d/'run-linux-board-restore.py'
s=p.read_text().replace('import hashlib\n','import hashlib\nfrom importlib import import_module\n')
s=s.replace('from project_sdk import require, sha256','from project_sdk import require, sha256\n\nread_reference_ids = import_module("run-linux-board-references").read_reference_ids')
s=s.replace('                require(json.loads(backup) == [article_id(second), article_id(first)], "Wrong references")','                read_reference_ids(backup, [article_id(second), article_id(first)], "before restore")')
p.write_text(s)
p=d/'run-linux-reading.py'
s=p.read_text().replace('import json\n','import hashlib\nimport json\n')
s=s.replace('def filter_titles(view, group, selected, match):','def filter_titles(view, group, selected, match, *, pick, counter):')
s=s.replace('view.node(group + "-matches", "Matches · 1")','view.node(counter, "Matches · 1")').replace('group + "-pick-1"','pick')
s=s.replace('    titles = [item.findtext("title") for item in ElementTree.parse(options.feed).findall("./channel/item")]','    items = ElementTree.parse(options.feed).findall("./channel/item")\n    titles = [item.findtext("title") for item in items]')
s=s.replace('    first, second = titles','''    first, second = titles
    require(not items[1].findtext("link"), "Use the plain welcome feed")
    second_copy = f"{second}\\n\\n{items[1].findtext('description')}\\n".encode()
    board_pick = "board-pick-" + hashlib.sha256(second_copy).hexdigest()''')
s=s.replace('filter_titles(view, "article", first, second)','filter_titles(view, "article", first, second, pick="article-pick-1", counter="article-matches")').replace('filter_titles(view, "board", first, second)','filter_titles(view, "board", first, second, pick=board_pick, counter="board-list-count")')
p.write_text(s)
