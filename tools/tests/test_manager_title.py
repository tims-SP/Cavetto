"""The two known Chinese title glyphs need actual strokes before install."""
from pathlib import Path
from unittest import TestCase
from unittest.mock import Mock, patch

from PIL import Image, ImageDraw

from tools.e2e import manager_title as title


class SignedTitleTest(TestCase):
    def setUp(self):
        capture = (Path(__file__).resolve().parents[2] / 'docs/evidence/rune-linux-2026-12-19'
                   / 'ecosystem-0442/recipient-1-download-title-first.png')
        with Image.open(capture) as image:
            self.frame = image.convert('RGB')

    def test_real_first_frame_and_equal_width_missing_glyphs(self):
        self.assertTrue(title.readable(self.frame))
        self.assertEqual(title.glyphs(self.frame), [18, 19])
        for border in (1, 2, 3, 4, 8):
            with self.subTest(border=border):
                frame = self.frame.copy()
                draw = ImageDraw.Draw(frame)
                draw.rectangle((87, 33, 133, 61), fill='#121214')
                for x in (89, 109):
                    draw.rectangle((x, 38, x+15, 53), outline='white', width=border)
                self.assertTrue(title.visible(frame))
                self.assertEqual(title.glyphs(frame), [16, 16])
                self.assertFalse(title.readable(frame))

    def test_one_transient_full_width_box_preserves_the_first_bad_sample(self):
        bad = self.frame.copy()
        draw = ImageDraw.Draw(bad)
        draw.rectangle((108, 33, 133, 61), fill='#121214')
        draw.rectangle((110, 38, 128, 56), outline='white', width=2)
        self.assertEqual(title.glyphs(bad), title.glyphs(self.frame))
        blank = Image.new('RGB', bad.size)
        for first, next_frame, when in ((bad, self.frame, 0), (self.frame, bad, 490)):
            with self.subTest(when=when):
                sample = Mock(side_effect=[blank, blank, first, next_frame, self.frame])
                with (patch.object(title.time, 'monotonic', side_effect=[0, .005, .010, .500, 4.020]),
                      patch.object(title.time, 'sleep'), patch('builtins.print')):
                    initial, last, failure, report = title.observe(sample)
                self.assertIs(initial, first)
                self.assertIs(last, self.frame)
                self.assertIs(failure, bad)
                self.assertEqual(report['invalid_at_ms'], when)

    def test_outlined_placeholders_with_diagonals_are_not_readable_characters(self):
        for crossed in (False, True):
            for width in (15, 16, 19):
                with self.subTest(crossed=crossed, width=width):
                    frame = self.frame.copy()
                    draw = ImageDraw.Draw(frame)
                    draw.rectangle((87, 33, 133, 61), fill='#121214')
                    for x in (89, 109):
                        end = x + width - 1
                        draw.rectangle((x, 38, end, 37+width), outline='white')
                        draw.line((x, 38, end, 37+width), fill='white')
                        if crossed:
                            draw.line((end, 38, x, 37+width), fill='white')
                    self.assertEqual(title.glyphs(frame), [width, width])
                    self.assertFalse(title.readable(frame))
