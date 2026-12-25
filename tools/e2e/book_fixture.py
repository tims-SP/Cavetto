"""Independent expected context for short, plain-text Books fixtures (FTR-ECO-002)."""
import hashlib
import json


def plain_text_revision(name, source):
    """These fixtures have one chapter and one short passage per nonempty line."""
    passages = [line.strip() for line in source.decode("utf-8").splitlines() if line.strip()]
    if not name.endswith(".txt") or not passages or any(len(line) > 320 for line in passages):
        raise ValueError("Expected short plain-text fixture passages")
    revision = hashlib.sha256(source).hexdigest()
    context = ["cavetto-book-rendered-v1", revision, "txt", name, "", [[0, name]], passages]
    encoded = json.dumps(context, ensure_ascii=False, separators=(",", ":")).encode()
    return hashlib.sha256(encoded).hexdigest()
