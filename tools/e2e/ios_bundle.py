"""Shared UIKit launch metadata for Cavetto's standalone Rune windows."""
from pathlib import Path
import plistlib
from xml.parsers.expat import ExpatError


MIN_IOS = "16.0"
SCENE_DELEGATE = "RuneIosSceneDelegate"


def check_launch(data: bytes, executable: str, identifier: str, *, device: bool) -> None:
    """Match the single Rune window registered by the standalone product."""
    try:
        info = plistlib.loads(data)
    except (plistlib.InvalidFileException, ExpatError, ValueError, TypeError) as exc:
        raise ValueError("Invalid iOS Info.plist") from exc
    expected = {
        "CFBundleExecutable": executable,
        "CFBundleIdentifier": identifier,
        "CFBundlePackageType": "APPL",
        "CFBundleSupportedPlatforms": ["iPhoneOS" if device else "iPhoneSimulator"],
        "MinimumOSVersion": MIN_IOS,
    }
    if not isinstance(info, dict) or any(info.get(k) != v for k, v in expected.items()):
        raise ValueError("Unexpected iOS launch identity or target")
    if (info.get("LSRequiresIPhoneOS") is not True
            or any(not isinstance(info.get(key), str) or not info[key].strip()
                   for key in ("CFBundleVersion", "CFBundleShortVersionString"))):
        raise ValueError("Missing iOS launch requirements or version")
    scenes = info.get("UIApplicationSceneManifest")
    if (not isinstance(scenes, dict) or scenes.get("UIApplicationSupportsMultipleScenes") is not False
            or info.get("UIApplicationSupportsIndirectInputEvents") is not True):
        raise ValueError("Unexpected iOS scene settings")
    configs = scenes.get("UISceneConfigurations")
    roles = configs.get("UIWindowSceneSessionRoleApplication") if isinstance(configs, dict) else None
    if (not isinstance(roles, list) or len(roles) != 1 or not isinstance(roles[0], dict)
            or roles[0].get("UISceneDelegateClassName") != SCENE_DELEGATE):
        raise ValueError("Unexpected iOS scene delegate")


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
        "MinimumOSVersion": MIN_IOS,
        "UIDeviceFamily": [1, 2],
        "UILaunchScreen": {},
        # Rune's standalone iOS entry registers this delegate before UIApplicationMain.
        # Hand one pending host to the scene that owns its window and lifecycle.
        "UIApplicationSceneManifest": {
            "UIApplicationSupportsMultipleScenes": False,
            "UISceneConfigurations": {
                "UIWindowSceneSessionRoleApplication": [{
                    "UISceneConfigurationName": "Default Configuration",
                    "UISceneDelegateClassName": SCENE_DELEGATE,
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
