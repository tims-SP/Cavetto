"""Reject stale or contradictory permission frames before a Web trial can pass."""

import json
from pathlib import Path
import runpy
import subprocess
import sys
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parents[1]
with patch.object(sys, "path", [str(TOOLS / "e2e"), *sys.path]):
    trial = runpy.run_path(str(TOOLS / "e2e" / "run-web-signed-trial.py"))


class SignedTrialFrameTests(unittest.TestCase):
    def test_current_frame_is_required_and_old_allowed_or_unavailable_frames_never_pass(self):
        allowed = "Storage allowed"
        blocked = "Access blocked"
        unavailable = "Could not verify access. Close the app and try again."
        after = {"generation": "same-generation", "sceneRevision": 9, "frameSeq": 13}

        def case(labels, expected, result, *, revision=10, frame=14, generation="same-generation", hidden=False):
            root = {"name": "", "children": [
                {"name": label, "bounds": {"width": 0 if hidden else 100, "height": 20}}
                for label in labels
            ]}
            return {"input": {"snapshot": {"generation": generation, "sceneRevision": revision,
                                          "frameSeq": frame, "gcp": {"root": root}},
                              "after": after, "expected": expected}, "expected": result}

        cases = [
            case([allowed], "allowed", True, revision=9),
            case([blocked], "blocked", True),
            case([unavailable], "unavailable", True),
            case([allowed], "unavailable", False),
            case([unavailable], "unavailable", False, frame=13),
            case([unavailable], "unavailable", False, revision=9),
            case([unavailable], "unavailable", False, generation="different-generation"),
            case([unavailable, allowed], "unavailable", False),
            case([allowed, unavailable], "allowed", False),
            case([unavailable], "unavailable", False, hidden=True),
            case([unavailable], "unavailable", False, frame=True),
            case([blocked], "unavailable", False),
        ]
        source = "const predicate = (" + trial["ACCESS_STATUS"] + ");" + """
          let input = "";
          for await (const chunk of process.stdin) input += chunk;
          const cases = JSON.parse(input);
          process.stdout.write(JSON.stringify(cases.map(c => predicate(c.input))));
        """
        result = subprocess.run(["node", "--input-type=module", "-e", source],
                                input=json.dumps(cases), capture_output=True, text=True, check=True)
        self.assertEqual(json.loads(result.stdout), [c["expected"] for c in cases])
