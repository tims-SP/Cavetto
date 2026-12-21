"""Shared checks for live Rune evidence. Replay old snapshots with their release scripts."""


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def verify_lifecycle(report):
    events = report["lifecycle"]
    confirmed = [e for e in events if e["operation"] == "first_frame"]
    require([r["version"] for r in confirmed] == [1, 1, 2, 1, 2], "incorrect activation sequence")
    require(bool(confirmed[1]["recovery"]), "no failed-trial recovery")
    require({"installation busy", "invalid signature"} <= {e.get("rejected") for e in events},
            "missing busy or integrity failure")
    staged = [e["result"] for e in events if e["operation"] == "stage" and "result" in e]
    require(len(staged) == 4 and len({s["publisher"] for s in staged}) == 1
            and len({s["installation"] for s in staged}) == 1, "installation identity changed")
    packs = [e["result"] for e in events if e["operation"] == "pack"]
    require(len(packs) == 3 and len({p["digest"] for p in packs}) == 3,
            "expected distinct initial, failing and replacement packages")
    require([s["pending"] for s in staged] == [*packs, packs[-1]], "staged digest mismatch")
    rollback = [e["result"] for e in events if e["operation"] == "rollback"]
    require(len(rollback) == 1 and rollback[0]["pending"] == packs[0]
            and rollback[0]["highest"] == packs[-1], "inconsistent rollback")
    removed = [e["result"] for e in events if e["operation"] == "uninstall" and "result" in e]
    require(len(removed) == 1 and removed[0]["packages_removed"] == 3
            and removed[0]["data_policy"] == "retain", "missing uninstall receipt")
    require(staged[-1]["grant_epoch"] == staged[0]["grant_epoch"] + 1
            and report["restore_verified"] and report["grant_epoch_rotated"], "old grant epoch")
    require(report["save_recovery"] == ["recovered", "unknown", "conflict"],
            "missing save recovery or conflict")


def verify_backend(record, target):
    """Check the connected target independently of command-line expectations."""
    require(record.get("backend") == "rune", "unexpected runtime backend")
    expected = "web-wasi-worker" if target == "web" else "native-window"
    require(record.get("executionMode") == expected, f"expected {expected} execution")


def verify_provider_access(report, target):
    """A fresh signature or rollback never silently restores desktop user consent."""
    access = report.get("provider_access")
    require(isinstance(access, dict), "missing provider access")
    denied = ["Not allowed", "Not allowed"]
    require(all(access.get(phase) == denied for phase in ("updated", "rolled_back", "reinstalled")),
            "stale provider grant")
    require(access.get("rpc_denied") == "HOST_ACTION_FAILED", "missing remote grant denial")
    presses = access.get("native_presses")
    if target in ("windows", "macos"):
        require(presses == [] and "restored" in access and access["restored"] is None,
                "unexpected automated grant claim")
        return
    require(target == "linux" and isinstance(presses, list) and len(presses) == 4
            and access.get("restored") == ["Allowed", "Allowed"], "missing native desktop grants")
    previous = 0
    expected = [(f"provider-{link}-{source}", f"provider-{link}-{result}")
                for link in ("collect", "save")
                for source, result in (("allow", "confirm"), ("confirm", "revoke"))]
    for action, (source, result) in zip(presses, expected, strict=True):
        require(action.get("id") == source and action.get("observed") == result,
                f"unexpected provider access control {source}")
        point = action.get("point")
        require(isinstance(point, list) and len(point) == 2 and all(type(x) is int and x >= 0 for x in point),
                "missing physical input point")
        before, committed = action.get("before"), action.get("committed")
        require(type(before) is int and type(committed) is int and before > 0
                and previous <= before < committed, "stale provider access frame")
        previous = committed


def verify_live_draw(motion, receipt):
    """Require a painted frame after the shared transition request on the same mounted scene."""
    before, during = receipt.get("before"), receipt.get("during")
    for item, count in ((before, 0), (during, 1)):
        require(isinstance(item, dict) and item.get("backend") == "rune", "missing Rune frame")
        require(all(type(item.get(field)) is int and item[field] > 0
                    for field in ("drawn_frames", "generation", "revision")), "invalid painted indices")
        path = item.get("render_path")
        require(isinstance(path, dict) and path.get("renderer") in ("cpu", "gpu")
                and type(path.get("drawn_live_proxies")) is int and path["drawn_live_proxies"] == count,
                "invalid painted live proxy count")
    require(during["generation"] == before["generation"] and during["revision"] >= before["revision"]
            and during["drawn_frames"] > before["drawn_frames"], "stale shared transition draw")
    expected = {key: during[key] for key in ("backend", "drawn_frames", "generation", "revision")}
    expected.update({key: during["render_path"][key] for key in ("renderer", "drawn_live_proxies")})
    require(expected == motion.get("shared_draw"), "shared draw summary differs from render stats")


def verify_canvas_boot(boot, proof):
    """The empty startup surface is not a frame from the application."""
    require(boot.get("backend") == "rune" and boot.get("renderer") in ("cpu", "webgpu")
            and boot.get("worker_booted") is True, "missing rendered Web worker")
    fields = ("frame_seq", "node_count", "revision", "content_revision", "elapsed_ms")
    require(all(type(boot.get(field)) is int and boot[field] > 0 for field in fields)
            and boot["content_revision"] <= boot["revision"], "missing first Web content frame")
    require(isinstance(proof, dict) and type(proof.get("instances")) is int and proof["instances"] == 1
            and str(proof.get("engine", "")).startswith("JavaScript-C")
            and type(proof.get("nodes")) is int and proof["nodes"] > 0, "missing UI Kit engine proof")


def verify_menu_actions(actions, results):
    """Require both menu choices to have a visible result, not just closed overlays."""
    ids = [item["routedPublicId"] for item in actions]
    expected = ["showcase-open-dropdown-btn", "showcase-dropdown-measure",
                "showcase-open-contextmenu-btn", "showcase-context-expand"]
    require(ids.count(expected[0]) == 1 and ids[ids.index(expected[0]):][:4] == expected
            and results == {"showcase-dropdown": "Measure selected", "showcase-contextmenu": "Preview expanded"},
            "UI Kit menu selection was not observed")
