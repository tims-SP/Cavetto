"""Shared UIKit launch metadata for Cavetto's standalone Rune windows."""
from pathlib import Path
import plistlib


def write_plist(app: Path, executable: str, identifier: str, name: str, display: str, *, device: bool) -> None:
    if not (app / executable).is_file():
        raise FileNotFoundError(app / executable)
    data = {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleDisplayName": display,
        "CFBundleExecutable": executable,
        "CFBundleIdentifier": identifier,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": name,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": "0.1.0",
        "CFBundleVersion": "1",
        "CFBundleSupportedPlatforms": ["iPhoneOS" if device else "iPhoneSimulator"],
        "LSRequiresIPhoneOS": True,
        "MinimumOSVersion": "16.0",
        "UIDeviceFamily": [1, 2],
        "UILaunchScreen": {},
        # Rune's standalone iOS entry registers this delegate before UIApplicationMain.
        # Hand one pending host to the scene that owns its window and lifecycle.
        "UIApplicationSceneManifest": {
            "UIApplicationSupportsMultipleScenes": False,
            "UISceneConfigurations": {
                "UIWindowSceneSessionRoleApplication": [{
                    "UISceneConfigurationName": "Default Configuration",
                    "UISceneDelegateClassName": "RuneIosSceneDelegate",
                }],
            },
        },
        "UIApplicationSupportsIndirectInputEvents": True,
        "UISupportedInterfaceOrientations": [
            "UIInterfaceOrientationPortrait", "UIInterfaceOrientationLandscapeLeft",
            "UIInterfaceOrientationLandscapeRight", "UIInterfaceOrientationPortraitUpsideDown",
        ],
    }
    (app / "Info.plist").write_bytes(plistlib.dumps(data))
