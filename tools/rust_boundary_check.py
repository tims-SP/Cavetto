"""Narrow Rust boundary regressions, not a proof of business-free semantics.

Uses the architecture checker's resolved package identities. Source checks are
lexical: no macro expansion, type inference or evaluation of computed keys.
"""
from __future__ import annotations

import os
import re
from collections import deque
from pathlib import Path
from typing import NamedTuple

# Shared UI Kit input contracts, not application-private markers. New entries
# require a contract review; accepting a key does not exempt its file or crate.
SHARED_SCENE_KEYS = frozenset({
    "data-command-input", "data-drawer-drag", "data-message-scroller",
})
# A confirmed application-state shape, independent of struct name/visibility.
# Individual words such as read, saved or folders are not forbidden.
READING_STATE_FIELDS = frozenset({"subscriptions", "saved", "read", "last_read", "folders"})


RAW = re.compile(r'(?:br|cr|r)(#{0,255})"')
IDENT = re.compile(r"(?:r#)?[A-Za-z_][A-Za-z_0-9]*")
CHAR = re.compile(r"(?:b)?'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^'\\\n])'")


class Token(NamedTuple):
    kind: str
    value: str
    line: int


def rust_tokens(text: str) -> list[Token]:
    """Keep literal values separate from identifiers; discard nested comments."""
    result: list[Token] = []
    pos, line = 0, 1
    while pos < len(text):
        start, start_line = pos, line
        if text.startswith("//", pos):
            end = text.find("\n", pos)
            pos = len(text) if end < 0 else end
        elif text.startswith("/*", pos):
            pos += 2
            depth = 1
            while pos < len(text) and depth:
                if text.startswith("/*", pos):
                    depth += 1
                    pos += 2
                elif text.startswith("*/", pos):
                    depth -= 1
                    pos += 2
                else:
                    pos += 1
        elif (raw := RAW.match(text, pos)):
            content = pos + len(raw.group())
            delimiter = '"' + raw.group(1)
            end = text.find(delimiter, content)
            if end < 0:
                raise ValueError(f"unterminated Rust raw string at line {line}")
            result.append(Token("string", text[content:end], line))
            pos = end + len(delimiter)
        elif text[pos] == '"' or text.startswith(('b"', 'c"'), pos):
            quote = pos if text[pos] == '"' else pos + 1
            pos = quote + 1
            value = []
            while pos < len(text) and text[pos] != '"':
                if text[pos] == "\\":
                    pos += 1
                    if pos == len(text):
                        break
                    if text[pos] in ('"', "\\"):
                        value.append(text[pos])
                    elif text[pos] == "x" and re.fullmatch(r"[0-9a-fA-F]{2}", text[pos + 1:pos + 3]):
                        value.append(chr(int(text[pos + 1:pos + 3], 16)))
                        pos += 2
                    elif text.startswith("u{", pos):
                        end = text.find("}", pos + 2)
                        digits = text[pos + 2:end].replace("_", "")
                        if end >= 0 and re.fullmatch(r"[0-9a-fA-F]{1,6}", digits) and int(digits, 16) <= 0x10ffff:
                            value.append(chr(int(digits, 16)))
                            pos = end
                        else:
                            value.extend(("\\", text[pos]))
                    else:
                        value.extend(("\\", text[pos]))
                else:
                    value.append(text[pos])
                pos += 1
            if pos == len(text):
                raise ValueError(f"unterminated Rust string at line {line}")
            pos += 1
            result.append(Token("string", "".join(value), start_line))
        elif (char := CHAR.match(text, pos)):
            pos += len(char.group())
        elif (ident := IDENT.match(text, pos)):
            value = ident.group()
            result.append(Token("ident", value.removeprefix("r#"), line))
            pos += len(value)
        elif text.startswith("::", pos):
            result.append(Token("symbol", "::", line))
            pos += 2
        else:
            if not text[pos].isspace():
                result.append(Token("symbol", text[pos], line))
            pos += 1
        line += text[start:pos].count("\n")
    return result


def source_violations(text: str, path: str) -> list[str]:
    tokens = rust_tokens(text)
    errors: list[str] = []
    for i, token in enumerate(tokens):
        if token.value == "struct" and token.kind == "ident":
            j = i + 1
            angles = parens = brackets = braces = 0
            while j < len(tokens):
                item = tokens[j]
                if item.kind == "symbol":
                    value = item.value
                    if braces:
                        if value == "{": braces += 1
                        elif value == "}": braces -= 1
                        j += 1
                        continue
                    if value == "{" and angles:
                        braces = 1
                        j += 1
                        continue
                    if value in ("{", ";") and not (angles or parens or brackets):
                        break
                    if value == "<": angles += 1
                    elif value == ">": angles = max(0, angles - 1)
                    elif value == "(": parens += 1
                    elif value == ")": parens -= 1
                    elif value == "[": brackets += 1
                    elif value == "]": brackets -= 1
                j += 1
            if j == len(tokens) or tokens[j].value != "{":
                continue
            depth = 1
            fields = set()
            k = j + 1
            while k < len(tokens) and depth:
                value = tokens[k].value
                if tokens[k].kind == "symbol" and value in ("{", "[", "("):
                    depth += 1
                elif tokens[k].kind == "symbol" and value in ("}", "]", ")"):
                    depth -= 1
                elif (depth == 1 and tokens[k].kind == "ident"
                      and k + 1 < len(tokens) and tokens[k + 1].value == ":"):
                    fields.add(value)
                k += 1
            if READING_STATE_FIELDS <= fields:
                errors.append(f"{path}:{token.line}: Rust business-state shape: "
                              "subscriptions/saved/read/last_read/folders belong in the application")
        if token.kind != "string" or not token.value.startswith("data-"):
            continue
        if token.value in SHARED_SCENE_KEYS:
            continue
        # Literal Scene attribute consumption, not logging or passing through a
        # map. Match attrs.get/contains_key/index and the renderer flag helper.
        before = [t.value for t in tokens[max(0, i - 24):i]]
        if before and before[-1] == "&":
            before.pop()
        lookup = before[:]
        if lookup and lookup[-1] == "(" and len(lookup) > 2 and lookup[-2] == ">":
            depth, end = 1, len(lookup) - 3
            while end >= 0:
                if lookup[end] == ">": depth += 1
                elif lookup[end] == "<": depth -= 1
                if depth == 0: break
                end -= 1
            if end > 0 and lookup[end - 1] == "::":
                lookup = lookup[:end - 1] + ["("]
        # Member .attrs only: a local HashMap named attrs is not a Scene read.
        scene_lookup = (len(lookup) >= 5 and lookup[-5:-2] == [".", "attrs", "."]
                        and lookup[-1] == "(" and lookup[-2] in
                        {"get", "get_mut", "contains_key", "insert", "remove",
                         "entry", "get_key_value", "remove_entry"})
        scene_lookup |= len(lookup) >= 3 and lookup[-3:] == [".", "attrs", "["]
        depth, opener = 0, None
        for pos in range(len(before) - 1, -1, -1):
            if before[pos] == ")": depth += 1
            elif before[pos] == "(":
                if depth == 0:
                    opener = pos
                    break
                depth -= 1
        helper_lookup = (opener is not None and opener > 0 and before[opener - 1] == "flag"
                         and (opener < 2 or before[opener - 2] != ".")
                         and before[-1] == ",")
        if scene_lookup or helper_lookup:
            errors.append(f"{path}:{token.line}: Rust private Scene attribute consumption: {token.value!r}")
    return errors


def validate_rust_boundaries(repo_root: Path, units: list[dict]) -> None:
    """Reject declared app dependency paths and known source shapes.

    No dependency kind or known_violations entry exempts this gate.
    """
    by_name = {u["name"]: u for u in units}
    errors: list[str] = []
    # This prohibition is about introducing an application dependency at all,
    # not only enabling it in today's default artifact. Retain the existing
    # per-target/feature layer checks; inspect their normalized declared edges
    # here so an optional or currently disabled branch cannot hide an app.
    for root in units:
        queue = deque([(root["name"], [root["name"]])])
        seen = {root["name"]}
        while queue:
            current, path = queue.popleft()
            for edge in by_name[current]["edges"]:
                target = edge["target"]
                if edge["dep_kind"] not in ("normal", "dev", "build") or target not in by_name:
                    continue
                trail = path + [target]
                if by_name[target]["layer"] == "app":
                    raise ValueError("Rust application dependency violation: "
                                     f"{' -> '.join(trail)} [{edge['dep_kind']}, "
                                     f"cfg={edge['cfg']!r}, optional={edge['optional']}] "
                                     f"({root['dir']}/Cargo.toml)")
                if target not in seen:
                    seen.add(target)
                    queue.append((target, trail))
    for unit in units:
        # Scan source only, including conditional modules; never exempt a crate
        # by its name, layer, metadata role or existing dependency exceptions.
        source_root = repo_root / unit["dir"]
        for directory, dirs, files in os.walk(source_root):
            dirs[:] = sorted(d for d in dirs if d not in {"target", "node_modules", ".git", "dist"})
            for filename in sorted(files):
                if filename.endswith(".rs"):
                    source = Path(directory) / filename
                    errors.extend(source_violations(source.read_text(encoding="utf-8"),
                                                    source.relative_to(repo_root).as_posix()))
    if errors:
        raise ValueError("Rust source boundary violation:\n" + "\n".join(errors))
