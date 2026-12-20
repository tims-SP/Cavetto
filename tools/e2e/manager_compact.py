"""Exercise both --install and explicit cleanup after uninstalling with data retained."""

from dev_credentials import control_env
from manager_x11 import fingerprint, running, scroll_actions
from project_sdk import require
from project_x11 import X11, desktop


def compact_desktop(root):
    """The CLI preselection path does not require starting a file chooser service."""
    env = dict(control_env(), XDG_STATE_HOME=str(root / "state"), OMP_THREAD_LIMIT="1", LP_NUM_THREADS="2")
    env.pop("CAVETTO_DEV_HOME", None)
    return desktop(root, env)


def verify(driver, before):
    size = (320, 568)
    driver.window.resize(*size)
    driver.screen.read(driver.window, "preselected", size=size, buttons=("Verify package",),
                       conditions=("Journal 1", "publisher pub"), missing=("Trust and install",))
    driver.state(before)
    driver.click("Verify package")
    driver.screen.read(driver.window, "review", size=size, conditions=(
        "Signature verified", driver.versions[1]["id"], "Version 1", "storage app",
    ))
    fingerprint(driver.screen.image, driver.publisher, driver.env)
    driver.record("trusted-fingerprint", version=1, sha256=driver.publisher)
    scroll_actions(driver.window)
    driver.read("actions", "Cancel", "Trust and install")
    driver.click("Trust and install")
    driver.read("installed", "Open", "Manage", conditions=("Awaiting first launch",))
    driver.state(1, trial=True)


def uninstall(driver, *, keep):
    driver.click("Manage")
    driver.read("manage", "Back", "Disable")
    scroll_actions(driver.window)
    action = "Uninstall and keep data" if keep else "Uninstall and delete data"
    warning = "kept for the same publisher" if keep else "cannot undo"
    driver.read("actions-settings", action)
    driver.click(action)
    scroll_actions(driver.window)
    driver.read("confirm", action, "Cancel", conditions=(warning,))
    driver.click(action)


def purge_retained(driver):
    driver.read("keep", "Manage", conditions=("private data kept",), missing=("Open",))
    driver.state(None, retained=True)
    driver.click("Manage")
    action = "Delete retained data"
    driver.read("retained", action, "Back", conditions=("Uninstalled",))
    driver.click(action)
    driver.read("purge-confirm", action, "Cancel", conditions=("cannot undo",))
    driver.click("Cancel")
    driver.read("purge-cancel", action, "Back", conditions=("Uninstalled",))
    driver.state(None, retained=True)
    driver.click(action)
    driver.read("purge-again", action, "Cancel", conditions=("cannot undo",))
    driver.click(action)


def compact(driver, first_note):
    """A second real desktop process and an empty input verify that deletion persisted."""
    command = [driver.desktop, "--data-dir", driver.profile, "--install", driver.archive(1),
               "--publisher-key", driver.keys]
    for stage in ("initial", "reinstall"):
        first = stage == "initial"
        driver.prefix = stage + "-"
        with running(command, driver.files, driver.desktop_env) as host:
            driver.window = X11(driver.env, host.pid)
            verify(driver, 0 if first else None)
            driver.open("application", 1, edit=first_note if first else None)
            uninstall(driver, keep=first)
            if first:
                purge_retained(driver)
            result = "Deleted retained private data" if first else "deleted private app data"
            driver.read("purged", "Refresh", conditions=(result, "No installed apps"), missing=("Open", "Manage"))
            driver.state(None)
            driver.window.close()
            require(host.wait(timeout=60) == 0, "Compact manager did not exit normally")
            driver.record("desktop-closed", session=stage, exit=0)
    driver.record("complete", desktop_exit=0, app_removed=True, private_data_removed=True)
