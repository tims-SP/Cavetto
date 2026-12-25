"""Observe the stock v1 probe without changing its commands, return values or assertions."""

import importlib, sys, json, pathlib

sys.path.insert(0, "tools/e2e")
suite = importlib.import_module("run-uikit-cli-suite")
original = suite.run_cli
trace = pathlib.Path(sys.argv[1])
del sys.argv[1]
last = 0


def observe(cli, ready, *args, **kwargs):
    global last
    result = original(cli, ready, *args, **kwargs)
    if args == ("clock", "advance", "60"):
        view = result["data"]["snapshot"]
        row = original(cli, ready, "motion", "trace", "1024" if last == 0 else "256")["data"]
        stats = row["stats"]
        delta = [t for t in row["events"] if t["seq"] > last]
        print(stats, len(delta), delta[0]["seq"] if delta else None, flush=True)
        assert [t["seq"] for t in delta] == list(range(last + 1, stats["total_emitted"] + 1))
        last = stats["total_emitted"]
        with trace.open("a") as f:
            f.write(
                json.dumps(
                    {
                        "events": delta,
                        "stats": stats,
                        "sessions": len(view["sessions"]),
                        "drops": view["trace_dropped_events"],
                        "clock": view["clock_mode"],
                    }
                )
                + "\n"
            )
        print(
            last,
            stats["dropped_events"],
            len(view["sessions"]),
            view["trace_dropped_events"],
            view["clock_mode"],
            flush=True,
        )
    return result


suite.run_cli = observe
sys.exit(suite.main())
