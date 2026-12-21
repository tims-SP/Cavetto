"""Cavetto's own Info.plist for unshipped iOS host and benchmark builds."""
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
        "UISupportedInterfaceOrientations": [
            "UIInterfaceOrientationPortrait", "UIInterfaceOrientationLandscapeLeft",
            "UIInterfaceOrientationLandscapeRight", "UIInterfaceOrientationPortraitUpsideDown",
        ],
    }
    (app / "Info.plist").write_bytes(plistlib.dumps(data))
