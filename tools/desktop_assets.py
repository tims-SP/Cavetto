"""Foundation release inputs shared by the bundled desktops (FTR-PLT-001)."""
from pathlib import Path
import re
import sys

if __package__:
    from .build_media import digest
else:
    from build_media import digest


ROLES = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
         "home", "images", "books", "video")


def release_input(root, name):
    """Accept canonical project-relative files, including nested npm dependencies."""
    if not isinstance(name, str) or not name or re.search(r"[:\\\x00-\x1f\x7f]", name):
        raise ValueError(f"Invalid release input path: {name!r}")
    relative = Path(name)
    if relative.is_absolute() or relative.as_posix() != name or ".." in relative.parts:
        raise ValueError(f"Non-canonical release input path: {name!r}")
    path = root
    for part in relative.parts:
        path /= part
        if path.is_symlink():
            raise ValueError(f"Redirected release input: {name}")
    if path.resolve() != path:
        raise ValueError(f"Redirected release input: {name}")
    if not path.is_file():
        raise ValueError(f"Missing release input: {name}")
    return path


def verify_modules(root, role, modules, digests):
    """Check the original source bytes that app-build.mjs hashed before transformation."""
    if not isinstance(modules, list) or not modules:
        raise ValueError(f"Missing release modules for {role}")
    seen = set()
    for module in modules:
        name = module.get("module_id") if isinstance(module, dict) else None
        if not isinstance(name, str) or name in seen:
            raise ValueError(f"Invalid or duplicate release module in {role}: {name!r}")
        seen.add(name)
        if name not in digests:
            digests[name] = digest(release_input(root, name))
        if module.get("digest") != digests[name]:
            raise ValueError(f"Stale release module in {role}: {name}. Rebuild the desktop assets.")
    if f"apps/foundation/{role}.tsx" not in seen:
        raise ValueError(f"Missing release entry module for {role}")


def bundle_names(roles):
    for role in roles:
        script = f"dist/{role}.js"
        yield role, script, script + ".manifest.json"


def check_output(root, roles, out):
    # On macOS the default volume is case-insensitive, even for a not-yet
    # created output. WindowsPath already compares without case distinctions.
    def canonical(path):
        path = path.resolve()
        return Path(str(path).casefold()) if sys.platform in ("darwin", "win32") else path

    output = canonical(out)
    for _, script, manifest in bundle_names(roles):
        for name in (script, manifest):
            asset = canonical(root / name)
            if asset.is_relative_to(output) or output.is_relative_to(asset):
                raise ValueError("Desktop output overlaps the Foundation build")


def release_assets(root, roles, verified_bundle):
    """Verify one set of inputs and bind the byte checks in the packaged image."""
    paths = [release_input(root, "apps/foundation/welcome.xml")]
    slots = {}
    for role, script, manifest in bundle_names(roles):
        slots[role] = release_input(root, script), release_input(root, manifest)
        paths.extend(slots[role])
    if any(not p.stat().st_size for p in paths):
        raise ValueError("Missing or redirected desktop resources")
    assets = {p: digest(p) for p in paths}
    modules = {}
    for role, (source, expected_manifest) in slots.items():
        manifest, info = verified_bundle(source, manifest_digest=assets[expected_manifest])
        if manifest != expected_manifest or info.get("artifact_digest") != assets[source]:
            raise ValueError(f"Changed desktop release for {role}")
        for key, expected in (("build_profile", "release"), ("artifact_id", role + ":release"),
                              ("framework", role), ("artifact_format", "source_js"),
                              ("sourcemap_file", None), ("sourcemap_digest", None)):
            if info.get(key) != expected:
                raise ValueError(f"Invalid {key} in {manifest}")
        verify_modules(root, role, info.get("modules"), modules)
    if any(p.resolve() != p or digest(p) != original for p, original in assets.items()):
        raise ValueError("Changed desktop release inputs")
    return assets
