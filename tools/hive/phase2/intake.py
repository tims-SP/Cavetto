"""Derive a disposable work view from the pinned product catalogue and GitHub snapshot."""

import re
from collections import Counter


def intake(catalog, snapshot):
    tasks = catalog["delivery"]["tasks"]
    index = {r["id"]: r for r in tasks}
    if len(index) != len(tasks):
        raise ValueError("duplicate item")
    memo = {}

    def parents(key, stack=()):
        if key in memo:
            return memo[key]
        if key not in index or key in stack:
            raise ValueError("invalid dependency " + key)
        deps = set()
        for dep in index[key]["dependencies"]:
            deps.add(dep)
            deps.update(parents(dep, (*stack, key)))
        memo[key] = deps
        return deps

    active = {k for k, t in index.items() if t["status"] != "已验证"}

    def priority(key):
        return int(index[key]["priority"][1:])

    pending = []
    for k in index:
        deps = parents(k)
        if k not in active:
            continue
        children = [x for x in index if x in active and k in parents(x)]
        t = index[k]
        pending.append(
            {
                "id": k,
                "title": t["title"],
                "status": t["status"],
                "priority": t["priority"],
                "effective": min(priority(x) for x in [k, *children]),
                "blocked_by": sorted(deps & active),
                "downstream": len(children),
                "feature": t["feature"],
                "next": t["next"],
            }
        )
    pending.sort(
        key=lambda t: (
            bool(t["blocked_by"]) or t["status"] == "已阻塞",
            t["effective"],
            t["status"] != "验收失败",
            -t["downstream"],
        )
    )
    issues = []
    for i in snapshot["items"]:
        if (
            i["url"]
            != f"https://github.com/tims-SP/Cavetto/{'pull' if i['kind'] == 'pr' else 'issues'}/{int(i['number'])}"
        ):
            raise ValueError("unexpected GitHub item")
        refs = [k for k, t in index.items() if re.search(r"#" + str(i["number"]) + r"(?!\d)", t["source"])]
        issues.append({**i, "references": refs})
    if len(set(i["url"] for i in issues)) != len(issues):
        raise ValueError("duplicate GitHub item")
    features = [{k: t[k] for k in ("id", "title", "status")} for t in catalog["features"]]
    return {
        "github_asof": snapshot["asof"],
        "github": issues,
        "pending": pending,
        "features": features,
        "task_counts": dict(Counter(t["status"] for t in tasks)),
        "wip": catalog["delivery"]["resume"],
    }
