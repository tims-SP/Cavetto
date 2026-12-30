"""Immutable acceptance examples and replay for the three pure policy functions."""

import itertools
import json


def samples(name):
    if name == "parse":
        job = {"first": 11, "lines": ["hello world", "repeated text", "hello world", "x" * 190]}

        def msg(quote):
            return json.dumps({"quote": quote, "test": "test", "answer": "answer"})

        for raw, state, hits in [
            (msg("hello world"), "cited", [11, 13]),
            (msg("x" * 100), "cited", [14]),
            (msg("x" * 101), "format", None),
            (msg("x" * 120), "format", None),
            (msg("hello"), "format", None),
            (msg("hello world\n"), "format", None),
            (msg("missing quote"), "check", []),
            ("bad", "format", None),
            ('{"quote":123}', "format", None),
            ("\x60\x60\x60json\n" + msg("repeated text") + "\n\x60\x60\x60", "cited", [12]),
        ]:
            yield [raw, job], [state, hits]
    elif name == "valid_review":
        base = {"verdict": "pass", "blocking": [], "reason": "ok", "limits": []}
        for change, findings, result in [
            ({}, [], True),
            ({"limits": ["not tested"]}, [], True),
            ({"limits": [None]}, [], False),
            ({"limits": ["  "]}, [], False),
            ({"limits": [{"why": "x"}]}, [], False),
            ({"rulings": {"invented": "ok"}}, [], False),
            ({"rulings": []}, [], False),
            ({"rulings": {}}, [], True),
            ({"rulings": {"r": "ok"}}, ["r"], True),
            ({"rulings": {"r": "结论和理由"}}, ["r"], False),
            ({"blocking": ["bug"]}, [], False),
            ({"verdict": "repair", "blocking": ["real issue"]}, [], True),
            ({"reason": " "}, [], False),
            ({"verdict": "repair", "blocking": []}, [], False),
            ({"rulings": {}}, ["r"], False),
        ]:
            yield [dict(base, **change), findings], result
        for obj in [None, [], 3]:
            yield [obj, []], False
    elif name == "pick":
        for size in range(4):
            for roles in itertools.product(("read", "write", "review"), repeat=size):
                rows = [{"role": r, "id": str(i)} for i, r in enumerate(roles)]
                for mask in range(8):
                    free = {r: int(bool(mask & (1 << i))) for i, r in enumerate(("read", "write", "review"))}
                    yield [rows, free], next((v["id"] for v in rows if free[v["role"]]), None)
        yield [[{"id": "stop", "role": "missing"}, {"id": "ok", "role": "write"}], {"write": 1}], "ok"
        rows = [{"role": "read", "id": "bad"}, {"role": "write", "id": "ok"}]
        for capacity in (True, False, 0.5, 2.0, "3", None, -1, [], {}):
            yield [rows, {"read": capacity, "write": 2}], "ok"
            yield [rows, {"read": capacity}], None
    else:
        raise ValueError(name)


def measure(name, fn):
    errors = []
    for n, (args, want) in enumerate(samples(name), 1):
        before = json.dumps(args)
        try:
            got = fn(*args)
            if name == "parse":
                got = [got.get("state"), got.get("matches")]
            if got != want or type(got) != type(want) or before != json.dumps(args):
                errors.append([n, str(got)[:80], want])
        except Exception as e:
            errors.append([n, type(e).__name__, want])
    return {"cases": n, "failed": len(errors), "examples": errors[:4]}


if __name__ == "__main__":
    import sys
    from pathlib import Path

    # Sole input is one AST-checked function. No project modules are loaded here.
    import builtins

    permitted = "isinstance str int all any bool len list dict set enumerate next tuple min max ValueError TypeError Exception".split()
    namespace = {"json": json, "__builtins__": {name: getattr(builtins, name) for name in permitted}}
    name = sys.argv[1]
    exec(compile(Path(sys.argv[2]).read_text(), "<policy>", "exec"), namespace)
    print(json.dumps(measure(name, namespace[name])))
