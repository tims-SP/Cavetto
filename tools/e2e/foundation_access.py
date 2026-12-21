"""Check protected Foundation links through the signed desktop's painted controls."""
import subprocess
import sys


def denied_connections(node):
    state = [node(f"provider-{link}-status")["name"] for link in ("collect", "save")]
    assert state == ["Not allowed", "Not allowed"], state
    return state


def refuse_remote_allow(cli, node, query):
    """A controller is allowed to inspect this screen but cannot approve access."""
    node("provider-collect-allow")
    try:
        cli("act", "provider-collect-allow", "--action", "click")
    except RuntimeError as error:
        if "HOST_ACTION_FAILED" not in str(error):
            raise
    else:
        raise AssertionError("Dev RPC opened a privileged review")
    status = node("shell-status")["name"]
    assert status == "Use the visible control in the desktop window to confirm this action.", status
    assert not query("provider-collect-confirm")
    denied_connections(node)
    return "HOST_ACTION_FAILED"


def grant_in_window(env, process, args, cli, node, until):
    """Use XTest on the private Xvfb server. Never drive a user's desktop."""
    display = env.get("DISPLAY", "")
    if not (sys.platform.startswith("linux") and args.xvfb and process.poll() is None
            and display.startswith(":") and display[1:].isdigit()):
        raise RuntimeError("Native grant evidence requires the test's own Xvfb client")
    windows = subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--pid", str(process.pid)], env=env,
        check=True, capture_output=True, text=True, timeout=5,
    ).stdout.splitlines()
    if len(windows) != 1 or not windows[0].isdigit():
        raise AssertionError("Expected one desktop client")
    inputs = []

    def visible(name, after=0):
        def settled():
            data = cli("query", "--id", name)
            hits = data.get("matches", [])
            if (data["boundsConsistent"] and data["sceneRevision"] > after
                    and len(hits) == 1 and hits[0].get("bounds")):
                return hits[0]["bounds"], data["sceneRevision"]
        return until(settled)

    def press(target, expected):
        box, before = visible(target)
        if box["coordinateSpace"] != "window-logical" or process.poll() is not None:
            raise AssertionError("Expected live desktop geometry")
        x, y, width, height = [round(box[key] * box["scaleFactor"])
                               for key in ("x", "y", "width", "height")]
        if not (0 <= x < x + width <= args.width and 0 <= y < y + height <= args.height):
            raise AssertionError(f"{target} is outside the desktop client")
        point = [x + width // 2, y + height // 2]
        subprocess.run(["xdotool", "mousemove", "--window", windows[0], *map(str, point), "click", "1"],
                       env=env, check=True, capture_output=True, timeout=5)
        _, committed = visible(expected, before)
        inputs.append({"id": target, "point": point, "before": before,
                       "committed": committed, "observed": expected})

    for link in ("collect", "save"):
        prefix = f"provider-{link}-"
        press(prefix + "allow", prefix + "confirm")
        assert node(prefix + "status")["name"] == "Not allowed"
        press(prefix + "confirm", prefix + "revoke")
        assert node(prefix + "status")["name"] == "Allowed"
    return inputs
