"""Offline replay. No provider calls and no Git writes."""

from control import TARGETS, audit_rows, contract, plan, snapshot
from scheduler import SEATS


def smoke():
    jobs, folder = plan()
    audit_rows(folder, jobs)
    view = snapshot()
    total = 0
    for name in TARGETS:
        result = contract(name)
        print(name, result)
        total += result["cases"]
    print(
        "passed",
        total,
        "policy cases,",
        len(jobs),
        "citations,",
        len(view["github"]),
        "GitHub items,",
        sum(SEATS.values()),
        "logical seats",
    )


if __name__ == "__main__":
    smoke()
