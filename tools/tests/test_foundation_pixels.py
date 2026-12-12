import tempfile
import unittest
from pathlib import Path
from PIL import Image, ImageDraw
from tools.e2e.foundation_pixels import reader_pixels


class ReaderPixelTest(unittest.TestCase):
    def test_require_visible_text_in_both_registered_regions(self):
        bounds = {
            "indicator-reader":{"x":10, "y":10, "width":34, "height":3},
            "article-title":{"x":10, "y":25, "width":130, "height":18},
            "article-body":{"x":10, "y":50, "width":130, "height":18},
        }
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "reader.png"
            # Position a scaled test surface inside unrelated desktop chrome.
            shot = Image.new("RGB", (320, 205), "white")
            draw = ImageDraw.Draw(shot)
            draw.rectangle((27, 49, 94, 54), fill="#278476")
            draw.text((5, 0), "Unrelated menu text", fill="#173C35")
            for missing in ["article-title", "article-body"]:
                shot.save(path)
                with self.assertRaisesRegex(ValueError, missing):
                    reader_pixels(path, bounds)
                draw.text((35, 29 + 2 * bounds[missing]["y"]), "Read article", fill="#173C35")
            shot.save(path)
            proof = reader_pixels(path, bounds)
            self.assertEqual(proof["scale"], 2)
            self.assertEqual(proof["offset"], [7, 29])
            self.assertGreater(proof["article-title"]["ink"], 4)
