import json
import re
import sys
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
AGENTS_MD = REPO_ROOT / "AGENTS.md"
sys.path.insert(0, str(REPO_ROOT / "tools"))
import docs_catalog  # noqa: E402

MAX_BYTES = 16384
MAX_LINES = 160


class TestAgentsMd(unittest.TestCase):
    def test_single_root_agents_file_exists(self):
        instructions = [
            path.relative_to(REPO_ROOT).as_posix()
            for path in docs_catalog.collect_repo_markdown_files(REPO_ROOT)
            if path.name in {"AGENTS.md", "CLAUDE.md"}
        ]
        self.assertEqual(instructions, ["AGENTS.md"])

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

        targets = re.findall(r"\]\(([^)]+)\)", text)
        paths = {target.partition("#")[0] for target in targets}
        for guide in ("docs/RUST_STYLE.md", "docs/TYPESCRIPT_STYLE.md"):
            self.assertIn(guide, paths, f"missing language guide: {guide}")

        for target in targets:
            if target.startswith(("http://", "https://", "#")):
                continue
            path_part = target.split("#", 1)[0]
            self.assertTrue((REPO_ROOT / path_part).exists(), f"broken markdown link target: {target}")

    def test_architecture_policy_links_to_current_guide_sections(self):
        policy = json.loads((REPO_ROOT / "docs/architecture-policy.json").read_text(encoding="utf-8"))
        headings = set(re.findall(r"^## (.+)$", AGENTS_MD.read_text(encoding="utf-8"), re.MULTILINE))
        for invariant in policy["invariants"]:
            source, _, section = invariant["source"].partition("#")
            self.assertEqual(source, policy["direction_source"])
            self.assertIn(section, headings, invariant["id"])

    def test_macro_architecture_present(self):
        text = AGENTS_MD.read_text(encoding="utf-8")
        for marker in ("L1", "L2", "L3", "L4", "L5", "L6", "EX-GPUI-UPSTREAM"):
            self.assertIn(marker, text, f"missing required architectural marker: {marker}")


if __name__ == "__main__":
    unittest.main()
