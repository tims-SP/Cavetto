"""Choose one provider for the foreground process, including its receipts."""
from contextlib import contextmanager
from contextvars import ContextVar
import os

name = os.environ.get("CAVETTO_HIVE_PROVIDER", "opencode")
if name == "codex":
    import codex_session as provider
elif name == "opencode":
    import opencode_session as provider
else:
    raise ValueError("CAVETTO_HIVE_PROVIDER must be opencode or codex")


_usage = ContextVar("hive_usage", default=None)


@contextmanager
def usage_scope(key=None):
    """A nested call inherits only the run fingerprint, never another call's counts."""
    parent = _usage.get()
    if key is None and parent is not None:
        key = parent.get("flow_scope")
    row = {} if key is None else {"flow_scope": key}
    token = _usage.set(row)
    try:
        yield row
    finally:
        _usage.reset(token)


def record_usage(tokens):
    row = _usage.get()
    if row is not None:
        row["tokens"] = tokens
