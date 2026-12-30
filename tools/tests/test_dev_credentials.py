"""Control sessions, mobile discovery, and separation of Android APK evidence."""
from contextlib import contextmanager
from importlib import import_module
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile

from tools.tests.android_fixture import android_library
from tools.e2e.dev_credentials import android_token, control_env, control_failure, session_token

E2E = Path(__file__).resolve().parents[1] / "e2e"
PACKAGE = "app.cavetto.devhost"
TOKEN_ENV = "CAVETTO_DEV_RUNTIME_TOKEN"
ENDPOINT_ENV = "CAVETTO_DEV_RUNTIME_ENDPOINT"


def harness(name):
    with patch.object(sys, "path", [str(E2E), *sys.path]):
        return import_module(name)


class ControlEnvTests(unittest.TestCase):
    def test_credentials_are_per_launch_and_never_inherited_by_discovery(self):
        base = {TOKEN_ENV: "inherited", ENDPOINT_ENV: "old", "CAVETTO_DEV_OBSERVER_TOKEN": "old",
                "SIMCTL_CHILD_" + TOKEN_ENV: "old", "DISPLAY": ":100"}
        first = session_token()
        self.assertNotEqual(first, session_token())
        self.assertGreaterEqual(len(first), 32)
        self.assertEqual(control_env(base=base), {"DISPLAY": ":100"})
        self.assertEqual(control_env(first, base=base), {"DISPLAY": ":100", TOKEN_ENV: first})
        self.assertEqual(base[TOKEN_ENV], "inherited")
        for invalid in ("", " ", " control", "token\n", "a" * 1025):
            with self.assertRaises(ValueError):
                control_env(invalid, base=base)

    def test_direct_clients_send_the_session_to_child_env_only(self):
        secret = session_token()
        for platform in ("android", "ios", "web-chrome", "xvfb", "cross-platform"):
            with self.subTest(platform=platform):
                runner = harness(f"run-{platform}-e2e")
                # check_output delegates to run, so this intercepts both launch paths.
                with patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, '{"ok":true}')) as run:
                    reply = runner.run_cli("cavetto-dev", "http://127.0.0.1:8787", secret, 7, "status")
                self.assertTrue(reply["ok"])
                self.assertEqual(run.call_args.kwargs["env"][TOKEN_ENV], secret)
                self.assertEqual(run.call_args.args[0],
                                 ["cavetto-dev", "--endpoint", "http://127.0.0.1:8787", "--lease-epoch", "7", "status"])
                if hasattr(runner, "run_cli_allow_fail"):
                    with patch("subprocess.run", return_value=subprocess.CompletedProcess([], 2, '{"ok":false}')) as run:
                        reply = runner.run_cli_allow_fail("cavetto-dev", "http://127.0.0.1:8787", secret, None, "wait")
                    self.assertFalse(reply["ok"])
                    self.assertNotIn(secret, run.call_args.args[0])
                    self.assertEqual(run.call_args.kwargs["env"][TOKEN_ENV], secret)

    def test_ready_file_clients_use_automatic_auth_despite_caller_credentials(self):
        ready = Path("ready.json")
        result = subprocess.CompletedProcess([], 0, '{"ok":true}')
        for name in ("run-uikit-cli-suite", "verify-devtools-convergence"):
            runner = harness(name)
            with patch.dict(os.environ, {TOKEN_ENV: "stale", ENDPOINT_ENV: "old"}), \
                    patch("subprocess.run", return_value=result) as run:
                if name == "run-uikit-cli-suite":
                    runner.run_cli("cavetto-dev", ready, "status")
                else:
                    runner.run_cli("cavetto-dev", ready, ["status"], control_env())
            self.assertEqual(run.call_args.args[0], ["cavetto-dev", "--ready-file", str(ready), "status"])
            self.assertNotIn(TOKEN_ENV, run.call_args.kwargs["env"])
            self.assertNotIn(ENDPOINT_ENV, run.call_args.kwargs["env"])

    def test_foundation_node_selection_rejects_ambiguous_or_installed_targets(self):
        for flags in (
            ["--node-compat="],
            ["--node-compat=*"],
            ["--node-compat=feed-reader,feed-reader"],
            ["--node-compat=feed-reader", "--node-compat=books"],
            ["--node-compat=feed-reader", "--signed"],
            ["--node-compat=feed-reader", "--android-serial", "test"],
            ["--node-compat=feed-reader", "--ios-udid", "test"],
        ):
            with self.subTest(flags=flags):
                run = subprocess.run(
                    [sys.executable, E2E / "run-foundation-cli.py", "--profile=debug", *flags],
                    text=True, capture_output=True, timeout=10,
                )
                self.assertEqual(run.returncode, 2)
                self.assertIn("error: --node-compat requires", run.stderr)

    def test_foundation_matrix_uses_host_discovery_and_lease_without_echoing_credentials(self):
        runner = harness("run-foundation-cli")
        secret = session_token()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            args = SimpleNamespace(profile="release", cli="cli", host="host", signed=False,
                                   android_serial=None, ios_udid=None, references=False,
                                   out=root, feed=root / "feed.xml", width=960, height=680)
            args.feed.write_text("<feed/>")

            @contextmanager
            def running(*_, **kwargs):
                self.assertEqual(kwargs["env"], {"XDG_RUNTIME_DIR": tmp})
                (root / "ready.json").touch()
                yield None

            target = {"engine": "spidermonkey", "framework": "foundation",
                      "engine_version": "JavaScript-C", "execution_mode": "native-window", "backend": "rune"}

            def cli(command, *, env, **_):
                self.assertEqual(env, {"XDG_RUNTIME_DIR": tmp})
                verb = command[3]
                if verb == "--lease-epoch":
                    self.assertEqual(command[4], "7")
                    verb = command[5]
                else:
                    self.assertEqual(verb, "acquire")
                if verb == "matrix":
                    error = {"code": "AUTH_DENIED", "message": secret}
                    return subprocess.CompletedProcess(command, 2, json.dumps({"error": error}), secret)
                data = {"acquire": {"lease_epoch": 7}, "engine": target,
                        "debug": {"targets": [target]},
                        "query": {"boundsConsistent": True,
                                  "matches": [{"bounds": {"x": 0, "height": 10, "width": 10}}]}}
                return subprocess.CompletedProcess(command, 0, json.dumps({"ok": True, "data": data[verb]}))

            with patch.object(runner, "running", running), patch("subprocess.run", side_effect=cli), \
                    self.assertRaisesRegex(RuntimeError, "matrix.*AUTH_DENIED") as failure:
                runner.verify(args, {"XDG_RUNTIME_DIR": tmp, TOKEN_ENV: secret}, root)
            self.assertNotIn(secret, str(failure.exception))

    def test_classify_reload_stages_without_echoing_rpc_or_build_details(self):
        secret = session_token()
        paint = "committed gen-2: hot reload has no paint for the requested generation (gen-2 revision 91, "
        for message, category in (
            ("hot reload timed out before commit", "reload preparation timeout"),
            (paint + "view deadline)", "reload view timeout"),
            (paint + "draw deadline)", "reload draw timeout"),
            ("hot reload gen-3 revision 48 was replaced before paint acknowledgement", "reload frame superseded"),
            ("SpiderMonkey initialization budget exceeded", "engine initialization timeout"),
            ("SpiderMonkey execution budget exceeded", "engine execution timeout"),
            (paint + "unknown deadline)", None),
            ("other private failure", None),
        ):
            payload = json.dumps({"error": {"code": "HOST_ERROR", "message": message + " " + secret}})
            result = subprocess.CompletedProcess(["app", secret], 2, payload, "/private/" + secret)
            suffix = ", " + category if category else ""
            self.assertEqual(str(control_failure("app", result)), f"cavetto-dev app failed (exit 2, HOST_ERROR{suffix})")
            self.assertEqual(str(control_failure("query", result)), "cavetto-dev query failed (exit 2, HOST_ERROR)")

    def test_transport_and_discovery_diagnostics_exclude_payloads(self):
        secret = session_token()
        for failure, detail in (("failed reaching ", "RPC transport failure"),
                                ("no private credential ", "missing session credential")):
            result = subprocess.CompletedProcess([], 1, secret, "cavetto-dev error: " + failure + secret)
            self.assertEqual(str(control_failure("matrix", result)), f"cavetto-dev matrix failed (exit 1, {detail})")
        result = subprocess.CompletedProcess([], 2, json.dumps({"httpStatus": 401, "error": {"code": secret}}))
        self.assertEqual(str(control_failure("matrix", result)), "cavetto-dev matrix failed (exit 2, HTTP 401)")

    def test_host_timeouts_are_distinct_without_copying_rpc_messages(self):
        secret = session_token()
        for message, expected in (("Error: Timed out waiting for Rune to paint revision 81", "Rune paint timeout"),
                                  ("timed out waiting for browser command", "browser command timeout"),
                                  ("NODE_NOT_ACTIONABLE", "target unavailable")):
            error = {"code":"HOST_ACTION_FAILED", "message": message + secret}
            result = subprocess.CompletedProcess([], 2, json.dumps({"error": error}), secret)
            self.assertEqual(str(control_failure("act", result)),
                             f"cavetto-dev act failed (exit 2, HOST_ACTION_FAILED, {expected})")

    def test_web_failure_reports_only_known_paint_reasons(self):
        runner = harness("run-web-chrome-e2e")
        secret = session_token()
        for reason, expected in (("no new frame", "no new frame"),
                                 ("older revision", "older revision"),
                                 ("frame late by 218ms", "late frame"),
                                 ("older snapshot", "older snapshot"),
                                 ("missing current bounds", "missing current bounds"),
                                 ("viewport offset unchanged", "viewport offset unchanged"),
                                 ("older revision" + secret, None)):
            message = (f"Error: Timed out waiting for Rune to paint revision 22 ({reason}, "
                       f"budget 1200ms, last painted 21, frame 42, previous 41) {secret}")
            result = subprocess.CompletedProcess([], 2, json.dumps({
                "error": {"code": "HOST_ACTION_FAILED", "message": message}}), secret)
            with self.subTest(reason=expected), patch("subprocess.run", return_value=result) as run:
                with self.assertRaises(subprocess.SubprocessError) as raised:
                    runner.run_cli("cli", "private-endpoint", secret, 3, "act", "private-target")
                suffix = f", {expected}" if expected else ""
                self.assertEqual(str(raised.exception),
                                 f"cavetto-dev act failed (exit 2, HOST_ACTION_FAILED, Rune paint timeout{suffix})")
                self.assertTrue(run.call_args.kwargs["capture_output"])

    def test_web_query_timeout_can_retry_without_logging_argv(self):
        runner = harness("run-web-chrome-e2e")
        error = subprocess.TimeoutExpired(["cli", "private-endpoint"], 25)
        with patch("subprocess.run", side_effect=error):
            with self.assertRaises(subprocess.SubprocessError) as raised:
                runner.run_cli("cli", "private-endpoint", session_token(), None, "query")
        self.assertEqual(str(raised.exception), "cavetto-dev query timed out")

    def test_launchers_do_not_publish_control_tokens_in_argv(self):
        for name in ("run-android-e2e.py", "run-ios-e2e.py", "run-web-chrome-e2e.py",
                     "run-xvfb-e2e.py", "run-cross-platform-e2e.py", "run-uikit-cli-suite.py",
                     "run-foundation-cli.py", "run-sdk-and-replay.mjs", "verify-devtools-convergence.py"):
            with self.subTest(name=name):
                source = (E2E / name).read_text(encoding="utf-8")
                self.assertNotIn("local-dev-token", source)
                self.assertNotIn("--token", source)


class AndroidSessionTests(unittest.TestCase):
    def setUp(self):
        self.secret = session_token()
        common = dict(pid=123, session_id="session", runtime_process_instance_id="process",
                      rpc_endpoint="http://127.0.0.1:8787")
        self.ready = dict(common, schema="cavetto-runtime-ready/v1", tls=False)
        self.key = dict(common, schema="cavetto-local-control/v1", token=self.secret)
        self.adb = ["adb", "-s", "emulator-5554"]
        self.pid = b"123"

    def read_token(self, key, after=b"123"):
        def adb(cmd, *, capture_output, timeout, env):
            self.assertTrue(capture_output)
            self.assertGreater(timeout, 0)
            self.assertNotIn(TOKEN_ENV, env)
            self.assertNotIn(self.secret, cmd)
            self.assertEqual(cmd[:5], self.adb + ["shell", "-T"])
            if cmd[5] == "pidof":
                self.assertEqual(cmd[6:], [PACKAGE])
                pid, self.pid = self.pid, after
                return subprocess.CompletedProcess(cmd, 0, pid)
            self.assertEqual(cmd[5:8], ["run-as", PACKAGE, "cat"])
            self.assertEqual(cmd[8].rsplit(".", 1)[0], "files/cavetto-dev-data-solid/targets/target-123")
            item = self.ready if cmd[8].endswith(".json") else key
            return subprocess.CompletedProcess(cmd, 0, json.dumps(item).encode())

        clock = [0]
        with patch("subprocess.run", side_effect=adb), \
                patch("time.monotonic", side_effect=lambda: clock[0]), \
                patch("time.sleep", side_effect=lambda _: clock.__setitem__(0, 1)):
            return android_token(self.adb, PACKAGE, "solid", False, timeout=1)

    def test_reads_matching_private_key_and_descriptor_on_current_emulator_only(self):
        self.assertEqual(self.read_token(self.key), self.secret)

    def test_rejects_stale_mismatched_or_malformed_records_without_disclosure(self):
        for change in ({"pid": 234}, {"schema": "bad"}, {"pid": 123.0}, {"token": " "},
                       {"session_id": "other"}, {"runtime_process_instance_id": "other"},
                       {"rpc_endpoint": "http://127.0.0.1:34567"}, {"rpc_endpoint": "https://127.0.0.1:8787"}):
            with self.subTest(changed=next(iter(change))), self.assertRaises(TimeoutError) as raised:
                self.read_token(dict(self.key, **change))
            self.assertNotIn(self.secret, str(raised.exception))
        with self.assertRaises(TimeoutError):
            self.read_token(self.key, after=b"234")

    def test_never_uses_an_ambiguous_pid_as_a_filename(self):
        self.pid = b"123 456"
        with self.assertRaises(TimeoutError):
            self.read_token(self.key)

    def test_refuses_cleanup_of_pre_existing_apps_or_physical_devices(self):
        driver = harness("run-android-e2e")
        for checks in ([b"0"], [b"1", f"package:{PACKAGE}"]):
            with patch("subprocess.check_output", side_effect=checks), patch("subprocess.check_call") as call:
                with self.assertRaises(RuntimeError), driver.fresh_install(Path("debug.apk"), "x86_64"):
                    self.fail("should not touch an existing user installation")
                call.assert_not_called()

    def test_debuggable_release_or_disconnected_device_cannot_pass_smoke(self):
        driver = harness("run-android-e2e")
        for code, message in ((0, b"uid=10340"), (1, b"emulator disconnected")):
            with patch("subprocess.run", return_value=subprocess.CompletedProcess([], code, b"", message)), \
                    self.assertRaises(RuntimeError):
                driver.release_smoke("solid", Path("."), "digest")

    def test_apk_variant_check_covers_actual_abi_library_bytes(self):
        driver = harness("run-android-e2e")
        with tempfile.TemporaryDirectory() as tmp:
            def sample(name, data):
                apk = Path(tmp, name + ".apk")
                with zipfile.ZipFile(apk, "w") as archive:
                    archive.writestr("lib/x86_64/libcavetto_dev_host_android.so", android_library(extra=data))
                    archive.writestr("lib/x86_64/libc++_shared.so", android_library())
                return apk
            debug = sample("debug", b"host")
            release = sample("release", b"host")
            other = sample("other", b"changed")
            digest = driver.native_library(debug, "x86_64")
            self.assertEqual(digest, driver.native_library(release, "x86_64"))
            self.assertNotEqual(digest, driver.native_library(other, "x86_64"))
            with self.assertRaises(ValueError):
                driver.native_library(debug, "arm64-v8a")


class AndroidPackageAbiTests(unittest.TestCase):
    def libraries(self, *abis):
        return {f"lib/{abi}/{name}": android_library(machine={"x86_64": 62, "arm64-v8a": 183}[abi])
                for abi in abis for name in ("libcavetto_dev_host_android.so", "libc++_shared.so")}

    def check_apks(self, debug, release=None, *, abi="x86_64", declared=None):
        driver = harness("run-android-e2e")
        with tempfile.TemporaryDirectory() as tmp:
            def apk(name, members):
                path = Path(tmp, name + ".apk")
                with zipfile.ZipFile(path, "w") as archive:
                    for member, data in members.items():
                        archive.writestr(member, data)
                return str(path)

            argv = ["run-android-e2e", "--build-only", "--abi", abi, "--apk", apk("debug", debug),
                    "--out-dir", tmp, "--suite-dir", tmp]
            if declared is not None:
                argv.extend(["--package-abis", declared])
            if release is not None:
                argv.extend(["--all", "--release-apk", apk("release", release)])
            with patch.object(sys, "argv", argv), patch("builtins.print"):
                self.assertEqual(driver.main(), 0)

    def test_single_and_dual_abi_packages(self):
        for abi in ("arm64-v8a", "x86_64"):
            single = self.libraries(abi)
            self.check_apks(single, abi=abi)
            self.check_apks(single, single, abi=abi, declared=abi)
        dual = self.libraries("arm64-v8a", "x86_64")
        self.check_apks(dual, dual, declared="arm64-v8a,x86_64")
        self.check_apks(dual, dual, abi="arm64-v8a", declared="x86_64, arm64-v8a")
        self.check_apks(dual, dual)

    def test_missing_declared_or_selected_abi(self):
        with self.assertRaisesRegex(ValueError, "arm64-v8a"):
            self.check_apks(self.libraries("x86_64"), declared="arm64-v8a,x86_64")
        with self.assertRaisesRegex(ValueError, "x86_64"):
            self.check_apks(self.libraries("arm64-v8a"), declared="arm64-v8a")

    def test_secondary_abi_requires_both_valid_libraries_in_each_variant(self):
        dual = self.libraries("arm64-v8a", "x86_64")
        for name in ("libcavetto_dev_host_android.so", "libc++_shared.so"):
            broken = dual.copy()
            del broken[f"lib/arm64-v8a/{name}"]
            for debug, release in ((broken, dual), (dual, broken)):
                with self.subTest(name=name, variant="debug" if debug is broken else "release"):
                    with self.assertRaisesRegex(ValueError, "arm64-v8a"):
                        self.check_apks(debug, release, declared="arm64-v8a,x86_64")
        broken = dual.copy()
        broken["lib/arm64-v8a/libc++_shared.so"] = android_library(machine=62)
        with self.assertRaisesRegex(ValueError, "arm64-v8a"):
            self.check_apks(dual, broken, declared="arm64-v8a,x86_64")

    def test_secondary_host_must_match_between_variants(self):
        dual = self.libraries("arm64-v8a", "x86_64")
        release = dual.copy()
        release["lib/x86_64/libcavetto_dev_host_android.so"] = android_library(extra=b"changed")
        with self.assertRaisesRegex(RuntimeError, "x86_64"):
            self.check_apks(dual, release, abi="arm64-v8a", declared="arm64-v8a,x86_64")
