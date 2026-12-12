#!/usr/bin/env python3
"""Select the same Android libc++ toolchain for Hermes and its APK consumers in CI."""

import json
import os
import subprocess
from pathlib import Path


def prepare_ndk(sdk: Path, version: str) -> Path:
    ndk = sdk / "ndk" / version
    properties = ndk / "source.properties"
    if not properties.is_file():
        subprocess.run(["sdkmanager", "--install", f"ndk;{version}"], check=True)
    metadata = {}
    for line in properties.read_text(encoding="utf-8").splitlines():
        key, _, value = line.partition("=")
        metadata[key.strip()] = value.strip()
    revision = metadata.get("Pkg.Revision")
    if revision != version:
        raise RuntimeError(f"Expected Android NDK {version} at {ndk}, found {revision}")
    print(f"Using Android NDK {revision} at {ndk}")
    return ndk


def main() -> None:
    spec = json.loads(Path(__file__).with_name("matrix_spec.json").read_text(encoding="utf-8"))
    sdk = Path(os.environ.get("ANDROID_SDK_ROOT") or os.environ["ANDROID_HOME"])
    ndk = prepare_ndk(sdk, spec["hermes_engine"]["android_ndk_version"])
    with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
        print(f"ANDROID_NDK_HOME={ndk}", file=env)
        print(f"ANDROID_NDK_ROOT={ndk}", file=env)


if __name__ == "__main__":
    main()
