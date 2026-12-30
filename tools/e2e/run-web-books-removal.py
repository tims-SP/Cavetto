#!/usr/bin/env python3
"""Check Books selection and removal across Web Preview restarts (M1-SELECTION)."""
from contextlib import contextmanager
import json

from books_removal import exercise_removal, sources
from project_sdk import require
from web_canvas import Canvas, canvas_parser, run_canvas


def drive(options, browser, *, host, cli, boots, **_):
    view = Canvas(options, browser, cli, boots)
    originals = sources()

    def read_home(name):
        return bytes(view.page.evaluate("""async name => {
          const {openLibrary} = await import("/platforms/web/cavetto-foundation.js");
          const library = await openLibrary();
          try { return Array.from(new Uint8Array(await library.readHome(name))); }
          finally { library.close?.(); }
        }""", name))

    @contextmanager
    def session():
        with host():
            require(boots[-1]["storage"] == options.storage, "Unexpected Web storage")
            if len(boots) == 1:
                # Only seed the fresh browser context. The second launch must
                # recover the books and their annotations from the same Home.
                view.page.evaluate("""async files => {
                  const {openLibrary} = await import("/platforms/web/cavetto-foundation.js");
                  const library = await openLibrary();
                  try {
                    for (const [name, data] of Object.entries(files)) {
                      await library.writeHome(name, new Uint8Array(data).buffer);
                    }
                  } finally { library.close?.(); }
                }""", {name: list(data) for name, data in originals.items()})
            yield

    try:
        exercise_removal(view, session, originals, read_home)
        require(len(boots) == 2, "Expected two Web Preview launches")
    except Exception:
        (options.out / "failure.json").write_text(json.dumps(view.report, indent=2) + "\n")
        raise
    view.finish("WEB_BOOKS_REMOVAL_PASS")


if __name__ == "__main__":
    run_canvas(canvas_parser(__doc__).parse_args(), drive, viewport=(1080, 1080))
