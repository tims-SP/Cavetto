"""Select the test executable from this invocation, not a stale target glob."""
import json
import sys
from pathlib import Path

name = sys.argv[2] if len(sys.argv) > 2 else "node_async"
matches = set()
for line in Path(sys.argv[1]).read_text(encoding="utf-8").splitlines():
    try:
        event = json.loads(line)
    except json.JSONDecodeError:
        continue
    if (event.get("reason") == "compiler-artifact"
            and event.get("target", {}).get("name") == name
            and event.get("executable")):
        matches.add(event["executable"])
    if event.get("reason") == "compiler-message":
        sys.stderr.write(event.get("message", {}).get("rendered") or "")
if len(matches) != 1:
    raise SystemExit(f"Expected exactly one {name} test executable: {matches}")
print(matches.pop())
