import tempfile
import unittest
from pathlib import Path
from PIL import Image, ImageDraw
from tools.e2e.foundation_pixels import check_article_suffix, reader_pixels


class ReaderPixelTest(unittest.TestCase):
    def test_reject_repeated_missing_glyphs_even_when_the_title_and_body_have_ink(self):
        for pitch in (7, 9):
            patch = Image.new("RGB", (220, 24), "white")
            draw = ImageDraw.Draw(patch)
            draw.text((0, 4), "Article", fill="#273e39")
            check_article_suffix(patch, 1)
            for x in range(60, 60 + 5 * pitch, pitch):
                draw.rectangle((x, 6, x + 7, 18), outline="#273e39")
            with self.assertRaisesRegex(ValueError, "CJK"):
                check_article_suffix(patch, 1)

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
            draw.rectangle((27, 49, 94, 54), fill="#b7b7ba")
            draw.text((5, 0), "Unrelated menu text", fill="#18181b")
            for missing in ["article-title", "article-body"]:
                shot.save(path)
                with self.assertRaisesRegex(ValueError, missing):
                    reader_pixels(path, bounds)
                draw.text((35, 29 + 2 * bounds[missing]["y"]), "Read article", fill="#18181b")
            shot.save(path)
            proof = reader_pixels(path, bounds)
            self.assertEqual(proof["scale"], 2)
            self.assertEqual(proof["offset"], [7, 29])
            self.assertGreater(proof["article-title"]["ink"], 4)

    def test_monochrome_dark_and_light_themes_require_contrast(self):
        bounds = {
            "indicator-reader": {"x":10, "y":10, "width":34, "height":3},
            "article-title": {"x":10, "y":25, "width":130, "height":18},
            "article-body": {"x":10, "y":50, "width":130, "height":18},
        }
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "reader.png"
            for surface, ink in [("#111113", "#fafafa"), ("#ffffff", "#18181b")]:
                shot = Image.new("RGB", (200, 125), surface)
                draw = ImageDraw.Draw(shot)
                draw.rectangle((10, 10, 43, 12), fill="#b7b7ba")
                for name in ("article-title", "article-body"):
                    shot.save(path)
                    with self.assertRaisesRegex(ValueError, name):
                        reader_pixels(path, bounds)
                    draw.text((15, bounds[name]["y"]), "Read article", fill=ink)
                shot.save(path)
                proof = reader_pixels(path, bounds)
                self.assertEqual(proof["scale"], 1)
                self.assertEqual(proof["offset"], [0, 0])
                self.assertGreater(proof["article-title"]["ink"], 4)
                self.assertGreater(proof["article-body"]["ink"], 4)
                draw.rectangle((10, 10, 43, 12), fill=surface)
                shot.save(path)
                with self.assertRaisesRegex(ValueError, "indicator"):
                    reader_pixels(path, bounds)
