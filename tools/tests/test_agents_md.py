import json
import os
import re
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
AGENTS_MD = REPO_ROOT / "AGENTS.md"
SKIP_DIRS = {
    ".git",
    ".gpui-mobile",
    ".ibex-source",
    ".zed-source",
    "node_modules",
    "target",
    "vendor",
}
MAX_BYTES = 16384
MAX_LINES = 160


class TestAgentsMd(unittest.TestCase):
    def test_single_root_agents_file_exists(self):
        found_agents: list[str] = []
        found_claude: list[str] = []
        for dirpath, dirnames, filenames in os.walk(REPO_ROOT):
            dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
            rel_dir = Path(dirpath).relative_to(REPO_ROOT)
            # Below docs/references/<family>/<upstream>/ these files belong
            # to vendored manuals, just like other third-party vendor files.
            if rel_dir.parts[:2] == ("docs", "references") and len(rel_dir.parts) >= 4:
                dirnames.clear()
                continue
            if "AGENTS.md" in filenames:
                found_agents.append((rel_dir / "AGENTS.md").as_posix())
            if "CLAUDE.md" in filenames:
                found_claude.append((rel_dir / "CLAUDE.md").as_posix())
        self.assertEqual(found_agents, ["AGENTS.md"])
        self.assertEqual(found_claude, [])

    def test_agents_md_stays_concise(self):
        text = AGENTS_MD.read_text(encoding="utf-8")
        byte_len = len(text.encode("utf-8"))
        line_count = len(text.splitlines())
        self.assertLessEqual(byte_len, MAX_BYTES, f"AGENTS.md exceeds {MAX_BYTES} bytes ({byte_len})")
        self.assertLessEqual(line_count, MAX_LINES, f"AGENTS.md exceeds {MAX_LINES} lines ({line_count})")

    def test_referenced_npm_scripts_and_paths_exist(self):
        text = AGENTS_MD.read_text(encoding="utf-8")
        pkg = json.loads((REPO_ROOT / "package.json").read_text(encoding="utf-8"))
        scripts = pkg.get("scripts", {})
        for script_name in sorted(set(re.findall(r"`npm run ([A-Za-z0-9:_-]+)`", text))):
            self.assertIn(script_name, scripts, f"missing npm script in package.json: {script_name}")

        for manifest_rel in re.findall(r"--manifest-path\s+([^\s`]+)", text):
            self.assertTrue((REPO_ROOT / manifest_rel).is_file(), f"missing Cargo manifest: {manifest_rel}")

        for tool_rel in re.findall(r"python3\s+(tools/[^\s`]+)", text):
            self.assertTrue((REPO_ROOT / tool_rel).is_file(), f"missing tool script: {tool_rel}")

        for target in re.findall(r"\]\(([^)]+)\)", text):
            if target.startswith(("http://", "https://", "#")):
                continue
            path_part = target.split("#", 1)[0]
            self.assertTrue((REPO_ROOT / path_part).exists(), f"broken markdown link target: {target}")

    def test_macro_architecture_and_entropy_sections_present(self):
        text = AGENTS_MD.read_text(encoding="utf-8")
        for marker in ("L1", "L2", "L3", "L4", "L5", "L6", "EX-GPUI-UPSTREAM", "Do Not Imitate"):
            self.assertIn(marker, text, f"missing required architectural marker: {marker}")


if __name__ == "__main__":
    unittest.main()
