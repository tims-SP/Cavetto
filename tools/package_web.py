#!/usr/bin/env python3
"""Build the local-only Cavetto static Web distribution on a dedicated origin.

Spec: docs/specs/runtime-and-core.md, docs/specs/rune-backend.md
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib

if __package__:
    from . import build_han, build_paths
    from .rune_web_assets import HOST, copy_rune_assets, verify_binding, video_assets
else:
    import build_han
    import build_paths
    from rune_web_assets import HOST, copy_rune_assets, verify_binding, video_assets

ROOT = Path(__file__).resolve().parents[1]
APPS = ("shell", "shell-deck", "feed-reader", "staging-board", "file-manager",
        "home", "images", "books", "video")
WEB = ROOT / "platforms/web"
SITE = ("index.html", "site.css", "start.js", "application.js", "save-location.js", "files-webdav.js", "package-review.js", "app-catalog.js", "verify-app.js", "trial-view.js", "app-storage.js", "reader.js", "reader-feed.js", "reader-session.js", "_headers", "app.webmanifest")
MODULES = ("board-item-intake", "builtin-access", "foundation", "local-file", "spidermonkey", "spidermonkey-worker", "wasi",
           "video", "video-static", "video-worker")


def read_asset(path: Path) -> bytes:
    """Reject links and special files before copying an allowlisted asset."""
    if (path.is_symlink() or any(parent.is_symlink() for parent in path.parents)
            or not path.is_file() or not path.stat().st_size):
        raise ValueError(f"Missing or invalid Web resource: {path.name}")
    return path.read_bytes()


def unique_fields(fields: list[tuple[str, object]]) -> dict:
    result = dict(fields)
    if len(result) != len(fields):
        raise ValueError("Duplicate release field")
    return result


def integrity(data: bytes) -> str:
    return "sha256-" + base64.b64encode(hashlib.sha256(data).digest()).decode()


def stage_application(dist: Path, apps: Path, name: str) -> str:
    """Expose only the two fields consumed by the production WASI Worker."""
    if name not in APPS:
        raise ValueError("Unknown Web application")
    source = read_asset(dist / f"{name}.js")
    manifest = read_asset(dist / f"{name}.js.manifest.json").decode("utf-8")
    info = json.loads(manifest, object_pairs_hook=unique_fields)
    digest = hashlib.sha256(source).hexdigest()
    fields = {"artifact_id", "artifact_digest", "code_revision", "framework", "build_profile",
              "artifact_format", "sourcemap_file", "sourcemap_digest", "modules"}
    if not isinstance(info, dict) or set(info) != fields or (
        info["framework"] != name or info["code_revision"] != "rev-" + digest[:12]
        or not isinstance(info["modules"], list) or not info["modules"]
        or any(not isinstance(module, dict) or set(module) != {
            "module_id", "digest", "hmr_accepted", "state_policy"
        } for module in info["modules"]) or
        info.get("artifact_id") != f"{name}:release" or info.get("build_profile") != "release"
        or info.get("artifact_format") != "source_js" or info.get("sourcemap_file") is not None
        or info.get("sourcemap_digest") is not None or info.get("artifact_digest") != digest
    ):
        raise ValueError(f"Expected a matching release artifact for {name}")
    payload = {"source": source.decode("utf-8"), "manifest": manifest}
    data = json.dumps(payload, ensure_ascii=False).encode()
    (apps / f"{name}.js.json").write_bytes(data)
    return integrity(data)


def stage_review_font(site: Path) -> str:
    """Ship the signed-name font and its license only in the standalone site."""
    assets = {}
    for name, expected in ((build_han.FONT, build_han.OTF), ("OFL.txt", build_han.OFL)):
        data = read_asset(build_han.asset(name))
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"Changed Web font asset: {name}")
        assets[name] = data
    fonts = site / "fonts"
    fonts.mkdir()
    for name, data in assets.items():
        (fonts / name).write_bytes(data)
    # Reuse the exact subset rather than making every non-ASCII name depend on Han.
    ranges = []
    for cp in sorted(build_han.CHARS):
        if ranges and ranges[-1][1] + 1 == cp:
            ranges[-1][1] = cp
        else:
            ranges.append([cp, cp])
    pin = {"url": "/fonts/" + build_han.FONT, "ranges": ranges,
           "integrity": integrity(assets[build_han.FONT])}
    return "export const reviewFont = Object.freeze(" + json.dumps(pin) + ");\n"


def stage_applications(dist: Path, apps: Path, verifier: Path) -> None:
    """Pin only the built-in releases. No SDK identity can become a URL."""
    wasm = read_asset(verifier)
    if not wasm.startswith(b"\x00asm\x01\x00\x00\x00"):
        raise ValueError("Missing Core application verifier")
    (apps.parent / "pkg/cavetto_web_verify_app.wasm").write_bytes(wasm)
    apps.mkdir()
    pins = {name + ".js": stage_application(dist, apps, name) for name in APPS}
    # Values are SRI hashes and keys come exclusively from APPS.
    (apps / "releases.js").write_text(
        "export default Object.freeze(" + json.dumps(pins, sort_keys=True) + ");\n"
        + "export const verifierIntegrity = " + json.dumps(integrity(wasm)) + ";\n"
        + stage_review_font(apps.parent), encoding="utf-8"
    )


def write_offline_worker(site: Path) -> None:
    """Pin the entire served generation, including generated Rune imports."""
    entries = {}
    for path in sorted(site.rglob("*")):
        if path.is_dir() or path.name == "_headers":
            continue
        resource = "/" + path.relative_to(site).as_posix()
        if resource == "/v1/apps" or resource.startswith("/v1/apps/"):
            raise ValueError("The application catalog and packages cannot be release assets")
        entries[resource] = integrity(read_asset(path))
    if "/feed.xml" in entries:
        raise ValueError("The current subscription feed cannot be a release asset")
    script = read_asset(WEB / "site/offline.js")
    assets = json.dumps(entries, sort_keys=True).encode()
    version = hashlib.sha256(assets + script).hexdigest()
    prefix = f'const CACHE = "cavetto-web-v1-{version}";\nconst ASSETS = '.encode()
    (site / "offline.js").write_bytes(prefix + assets + b";\n" + script)


def stage_runtime_assets(source: Path, dest: Path) -> None:
    """Preview and static sites both boot the staged SpiderMonkey command."""
    copy_rune_assets(source, dest)
    check = ('import {readFileSync} from "node:fs";'
             'import {verifyWorkerABI} from "./tools/web-abi.mjs";'
             'verifyWorkerABI(readFileSync(process.argv[1]));')
    try:
        subprocess.run(["node", "--input-type=module", "-e", check, str((dest / "cavetto_spidermonkey.wasm").absolute())],
                       cwd=ROOT, capture_output=True, check=True, timeout=60)
    except (OSError, subprocess.SubprocessError) as error:
        raise ValueError("Cannot verify the staged SpiderMonkey Worker") from error


def stage(pkg: Path, site: Path, *, webdav: bool = False, reader_feed: bool = False,
          app_catalog: bool = False) -> None:
    with (ROOT / "Cargo.toml").open("rb") as stream:
        revision = tomllib.load(stream)["workspace"]["dependencies"]["rune"]["rev"]
    verify_binding(pkg, revision)
    if not video_assets(pkg):
        raise ValueError("Missing Web video decoder and notices")
    if b"export function parse_local_feed(" not in read_asset(pkg / f"{HOST}.js"):
        raise ValueError("Expected a static-web Rune host")
    stage_runtime_assets(pkg, site / "pkg")
    # Keep the existing shared Host ABI checks. The Preview UI itself is
    # never copied into the site or executed during packaging.
    subprocess.run(["node", "tools/verify-web-abi.mjs",
                    f"--wasm={site / 'pkg' / (HOST + '_bg.wasm')}",
                    f"--binding={site / 'pkg' / (HOST + '.js')}",
                    f"--video={site / 'pkg/cavetto_video.wasm'}"], check=True, cwd=ROOT)
    for name in SITE:
        (site / name).write_bytes(read_asset(WEB / "site" / name))
    if webdav or reader_feed or app_catalog:
        index = site / "index.html"
        html = index.read_text(encoding="utf-8")
        settings = []
        if webdav:
            settings.append('<meta name="cavetto-webdav" content="/dav/">')
        if reader_feed:
            settings.append('<meta name="cavetto-reader-feed" content="/feed.xml">')
        if app_catalog:
            settings.append('<meta name="cavetto-app-catalog" content="/v1/apps">')
        entry = "\n  ".join(settings)
        if html.count("</head>") != 1:
            raise ValueError("Cannot configure the site resources")
        index.write_text(html.replace("</head>", f"  {entry}\n</head>"), encoding="utf-8")
    for module in MODULES:
        name = f"cavetto-{module}.js"
        (site / name).write_bytes(read_asset(WEB / name))
    (site / "article-webdav.js").write_bytes(article_webdav_module())
    (site / "cavetto-image-sharing.js").write_bytes(bundle_module(WEB / "cavetto-image-sharing.ts"))
    (site / "cavetto-files-sharing.js").write_bytes(bundle_module(WEB / "cavetto-files-sharing.ts"))
    icon = ROOT / "assets/brand/cavetto/app-icons/cavetto-app-icon-dark-1024.svg"
    (site / "cavetto.svg").write_bytes(read_asset(icon))
    (site / "welcome.xml").write_bytes(read_asset(ROOT / "apps/foundation/welcome.xml"))
    stage_applications(ROOT / "dist", site / "apps", pkg.parent / "web_verify_app.wasm")
    bundle_workers(site)
    write_offline_worker(site)


def bundle_module(source: Path) -> bytes:
    read_asset(source)
    pipeline = (
        'import {build} from "esbuild";'
        'import {dirname} from "node:path";'
        'const result = await build({entryPoints:[process.argv[1]], absWorkingDir:dirname(process.argv[1]),'
        'bundle:true, write:false, metafile:true,'
        'format:"esm", platform:"browser", target:"es2022"});'
        'const outputs = Object.values(result.metafile.outputs);'
        'if (outputs.length !== 1 || outputs[0].imports.length) throw Error("Incomplete Web module");'
        'process.stdout.write(result.outputFiles[0].contents);'
    )
    bundled = subprocess.run(["node", "--input-type=module", "-e", pipeline, str(source.absolute())],
                             cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout
    if not bundled:
        raise ValueError(f"Missing generated Web module: {source.name}")
    return bundled


def article_webdav_module() -> bytes:
    """Bundle the Files policy into the trusted browser adapter before offline hashing."""
    read_asset(ROOT / "apps/foundation/files-webdav.ts")
    return bundle_module(WEB / "site/article-webdav.js")


def bundle_workers(site: Path) -> None:
    # Nested module fetches from dedicated workers can bypass the service
    # worker on WebKit. Bundle staged JS only, after generating the release
    # pins and bindings and before hashing the final bytes for offline use.
    for name in ("cavetto-spidermonkey-worker.js", "cavetto-video-worker.js",
                 "reader.js", "verify-app.js"):
        path = site / name
        path.write_bytes(bundle_module(path))


def build(pkg: Path) -> None:
    """Use separate generated outputs so a Preview never inherits this Host."""
    # Match build-core-web.sh for empty values and resolve relative paths in
    # the checkout, just like the commands that produce the artifacts.
    configured = os.environ.get("CARGO_TARGET_DIR")
    target = ROOT / (configured or "target")
    # Cargo releases its lock before wasm-bindgen or copyfile reads the
    # output. Keep reusable intermediates separate from each run's binaries.
    cache = target / "wasm32-wasip1" / "cavetto-static-worker"
    cache.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="build-", dir=cache) as directory:
        # Cargo can reuse dependencies across wrapper changes. Keep older
        # objects with unmodified build paths out of the remapped cache.
        _build(pkg, Path(directory), cache / "intermediates-v2")


def _build(pkg: Path, target: Path, cache: Path) -> None:
    paths = build_paths.build_paths(ROOT, ROOT / (os.environ.get("CARGO_TARGET_DIR") or "target"),
                                    wasi=ROOT / os.environ["WASI_SDK_PATH"],
                                    build=target, intermediates=cache)
    base = {**os.environ, "CARGO_TARGET_DIR": str(target), "CARGO_BUILD_BUILD_DIR": str(cache)}
    rust = base.copy()
    build_paths.remap_build_paths(rust, target, paths)

    def run(*command: str, **settings: str) -> None:
        env = {**(rust if command[0] in ("cargo", "bash") else base), **settings}
        subprocess.run(command, cwd=ROOT, env=env, check=True)

    run("node", "tools/build.mjs", "--all", "--profile=release")
    run("cargo", "build", "--locked", "-p", "cavetto-rune-web-host", "--features", "static-web",
        "--target", "wasm32-unknown-unknown", "--release")
    run("wasm-bindgen", "--target", "web", "--out-dir", str(pkg),
        str(target / f"wasm32-unknown-unknown/release/{HOST}.wasm"))
    run("node", "tools/verify-web-abi.mjs", f"--stage-fonts-only={pkg}")
    # Keep the signed SDK verifier outside Preview's generated Rune bindings.
    wasi = Path(os.environ["WASI_SDK_PATH"]) / "bin"
    run("cargo", "build", "--locked", "-p", "cavetto-core", "--example", "web_verify_app",
        "--target", "wasm32-wasip1", "--release",
        CC_wasm32_wasip1=str(wasi / "clang"), AR_wasm32_wasip1=str(wasi / "llvm-ar"))
    shutil.copyfile(target / "wasm32-wasip1/release/examples/web_verify_app.wasm",
                    pkg.parent / "web_verify_app.wasm")
    run("bash", "tools/build-core-web.sh", "web", "--compile-only",
        CAVETTO_WEB_DEVTOOLS="0", CAVETTO_NODE_WEB="0", CARGO_PROFILE_DEV_OPT_LEVEL="2", CARGO_PROFILE_DEV_DEBUG="0")
    shutil.copyfile(target / "wasm32-wasip1/debug/examples/web.wasm",
                    pkg / "cavetto_spidermonkey.wasm")
    run(sys.executable, "tools/build_media.py", "wasm", "--out", str(pkg / "cavetto_video.wasm"))


def package(out: Path, *, webdav: bool = False, reader_feed: bool = False,
            app_catalog: bool = False) -> None:
    if out.exists() or out.is_symlink():
        raise ValueError("Choose a new output directory")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".cavetto-web-", dir=out.parent) as staging:
        pkg = Path(staging) / "pkg"
        site = Path(staging) / "site"
        site.mkdir()
        build(pkg)
        stage(pkg, site, webdav=webdav, reader_feed=reader_feed, app_catalog=app_catalog)
        site.rename(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--webdav", action="store_true",
                        help="Offer a same-origin /dav/ directory with conditional creation (requires user consent)")
    parser.add_argument("--reader-feed", action="store_true",
                        help="Offer manual Reader refreshes of the same HTTPS site's /feed.xml after explicit consent")
    parser.add_argument("--app-catalog", action="store_true",
                        help="Offer user-initiated access to the same HTTPS site's public /v1/apps catalog")
    args = parser.parse_args()
    try:
        package(args.out.absolute(), webdav=args.webdav, reader_feed=args.reader_feed,
                app_catalog=args.app_catalog)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    print(f"Built a local static site in {args.out}. Serve the directory at / with the supplied _headers.")
