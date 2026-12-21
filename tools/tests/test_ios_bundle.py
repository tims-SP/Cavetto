from pathlib import Path
import plistlib
import tempfile
import unittest

from tools.e2e.ios_bundle import write_plist


class TestIosBundle(unittest.TestCase):
    def test_plist_tracks_the_actual_executable_and_target(self):
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp)
            with self.assertRaises(FileNotFoundError):
                write_plist(app, "runner", "app.cavetto.bench", "Bench", "Cavetto Bench", device=False)
            (app / "runner").touch()
            for device, target in ((True, "iPhoneOS"), (False, "iPhoneSimulator")):
                with self.subTest(device=device):
                    write_plist(app, "runner", "app.cavetto.bench", "Bench", "Cavetto Bench", device=device)
                    info = plistlib.loads((app / "Info.plist").read_bytes())
                    self.assertEqual(info["CFBundleExecutable"], "runner")
                    self.assertEqual(info["CFBundleIdentifier"], "app.cavetto.bench")
                    self.assertEqual(info["CFBundleSupportedPlatforms"], [target])
                    self.assertEqual(info["CFBundlePackageType"], "APPL")
                    self.assertEqual(info["MinimumOSVersion"], "16.0")
                    scenes = info["UIApplicationSceneManifest"]
                    self.assertIs(scenes["UIApplicationSupportsMultipleScenes"], False)
                    role = scenes["UISceneConfigurations"]["UIWindowSceneSessionRoleApplication"]
                    self.assertEqual(len(role), 1)
                    self.assertEqual(role[0]["UISceneDelegateClassName"], "RuneIosSceneDelegate")
                    self.assertIs(info["UIApplicationSupportsIndirectInputEvents"], True)
