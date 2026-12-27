"""Choose one provider for the foreground process, including its receipts."""
import os

name = os.environ.get("CAVETTO_HIVE_PROVIDER", "opencode")
if name == "codex":
    import codex_session as provider
elif name == "opencode":
    import opencode_session as provider
else:
    raise ValueError("CAVETTO_HIVE_PROVIDER must be opencode or codex")
