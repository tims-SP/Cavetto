"""Portable file fixtures only: never execute Mach-O or claim macOS acceptance."""
import hashlib
import json
import os
from pathlib import Path
import plistlib
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from tools import package_core, package_interactive, verify_package
from tools import verify_macos_package as macos


def build_version(platform=1):
    return struct.pack("<6I", 0x32, 24, platform, 0x0E0000, 0x0F0000, 0)


def macho(cpu, *commands):
    commands = commands or (build_version(),)
    data = b"".join(commands)
    return struct.pack("<8I", 0xFEEDFACF, cpu, 0, 2, len(commands), len(data), 0, 0) + data


def universal(platform=1, wide=False, *, first_slice=None):
    x86 = first_slice or macho(0x01000007, struct.pack("<4I", 0x24, 16, 0x0A0E00, 0x0B0000))
    arm = macho(0x0100000C, build_version(platform))
    first = 72 if wide else 48
    fmt = ">IIQQI4x" if wide else ">5I"
    return (struct.pack(">II", 0xCAFEBABF if wide else 0xCAFEBABE, 2)
            + struct.pack(fmt, 0x01000007, 0, first, len(x86), 3)
            + struct.pack(fmt, 0x0100000C, 0, first + len(x86), len(arm), 3)
            + x86 + arm)


class MacOSPackageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=Path(__file__).resolve().parents[2], prefix='.macos-fixture-')
        self.addCleanup(self.temp.cleanup)
        self.base = Path(self.temp.name)
        self.source = self.base / '构建 source'
        self.source.mkdir()
        for profile in ('debug', 'release'):
            for name in ('cavetto-dev', 'cavetto-dev-host'):
                self.put(self.source / f'target/{profile}/{name}', macho(0x0100000C), 0o755)
        self.put(self.source / 'apps/foundation/welcome.xml', b'<rss/>')
        for app in macos.CORE_APPS:
            self.js(app, debug=False)
        for app in package_interactive.APPS:
            self.js(app, debug=True)
        self.roots = {name: self.base / ('包 ' + name) for name in ('core', 'interactive', 'app')}
        self.roots['core'].mkdir()
        previous = Path.cwd()
        try:
            os.chdir(self.source)
            package_core.stage(self.roots['core'], 'macos')
        finally:
            os.chdir(previous)
        package_interactive.stage('macos', self.roots['interactive'], self.source)
        app = self.roots['app']
        self.put(app / 'Contents/MacOS/Cavetto', macho(0x0100000C), 0o755)
        self.put(app / 'Contents/Info.plist', plistlib.dumps({
            'CFBundleIdentifier': 'app.cavetto.desktop', 'CFBundleExecutable': 'Cavetto',
            'CFBundlePackageType': 'APPL', 'CFBundleShortVersionString': '0.1.0',
            'CFBundleVersion': '1', 'CFBundleSupportedPlatforms': ['MacOSX'],
        }))
        for name in macos.NOTICES:
            self.put(app / 'Contents/Resources' / name, b'notice fixture')

    def put(self, path, data, mode=0o644):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        path.chmod(mode)

    def js(self, app, debug):
        name = app + ('.debug' if debug else '')
        js = self.source / 'dist' / (name + '.js')
        self.put(js, f'console.log("{app}")'.encode())
        profile = 'debug' if debug else 'release'
        metadata = {'artifact_digest': hashlib.sha256(js.read_bytes()).hexdigest(),
                    'build_profile': profile, 'artifact_id': f'{app}:{profile}'}
        if debug:
            source_map = js.with_name(js.name + '.map')
            self.put(source_map, b'{"version":3}')
            metadata.update(sourcemap_file=source_map.name,
                            sourcemap_digest=hashlib.sha256(source_map.read_bytes()).hexdigest())
        self.put(js.with_name(js.name + '.manifest.json'), json.dumps(metadata).encode())

    def check(self, layout):
        return macos.verify(self.roots[layout], layout, ['arm64'])

    def cli(self, layout, root=None, *extra):
        return subprocess.run([sys.executable, str(Path(macos.__file__).resolve()), '--layout', layout,
                               '--path', str(root or self.roots[layout]), *extra],
                              cwd=self.base, capture_output=True, text=True, timeout=10)

    def test_valid_producer_directories_and_app_from_unrelated_cwd(self):
        for layout in self.roots:
            with self.subTest(layout=layout):
                report = self.check(layout)
                self.assertEqual(report['native_execution'], 'not-tested')
                self.assertEqual(report['signature'], 'unchecked')
                result = self.cli(layout)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(json.loads(result.stdout.split(':', 1)[1]), report)

    def test_app_checks_explicit_icon_file(self):
        self.assertEqual(self.check('app')['status'], 'PASS')
        path = self.roots['app'] / 'Contents/Info.plist'
        info = plistlib.loads(path.read_bytes())
        for name in ('Cavetto.icns', 'Cavetto'):
            with self.subTest(name=name):
                info['CFBundleIconFile'] = name
                path.write_bytes(plistlib.dumps(info))
                result = self.cli('app')
                self.assertEqual(result.returncode, 1)
                self.assertIn('CAVETTO_MACOS_PACKAGE_REJECTED:', result.stderr)
                self.assertIn('Contents/Resources/Cavetto.icns', result.stderr)
        info['CFBundleIconFile'] = '../MacOS/Cavetto'
        path.write_bytes(plistlib.dumps(info))
        with self.assertRaisesRegex(ValueError, 'Invalid macOS CFBundleIconFile'):
            self.check('app')

    def test_release_inspector_checks_declared_icon(self):
        root = self.roots['app']
        path = root / 'Contents/Info.plist'
        info = plistlib.loads(path.read_bytes())
        info['CFBundleIconFile'] = 'Cavetto'
        path.write_bytes(plistlib.dumps(info))
        icon = root / 'Contents/Resources/Cavetto.icns'
        with self.assertRaisesRegex(ValueError, 'Cavetto.icns'):
            verify_package.verify_desktop_dir(root, 'macos', ['arm64'])
        self.put(icon, b'icon fixture')
        self.assertEqual(verify_package.verify_desktop_dir(root, 'macos', ['arm64'])['arches'], ['arm64'])
        self.assertEqual(self.check('app')['status'], 'PASS')

    def test_segment_file_range_must_fit_its_own_slice(self):
        root = self.roots['app']
        path = root / 'Contents/MacOS/Cavetto'
        # 32-byte header + 24-byte build version + 72-byte LC_SEGMENT_64.
        segment = struct.pack('<II16s4Q4I', 0x19, 72, b'__LINKEDIT', 0, 4096, 128, 8, 1, 1, 0, 0)
        for fat in (False, True):
            cpu = 0x01000007 if fat else 0x0100000C
            arches = ['x86_64', 'arm64'] if fat else ['arm64']
            for complete in (True, False):
                data = macho(cpu, build_version(), segment) + (bytes(8) if complete else b'')
                # Even when the next slice provides enough bytes, it cannot supply this segment.
                path.write_bytes(universal(first_slice=data) if fat else data)
                for inspect in (lambda: verify_package.verify_desktop_dir(root, 'macos', arches),
                                lambda: macos.verify(root, 'app', arches)):
                    with self.subTest(fat=fat, complete=complete):
                        if complete:
                            self.assertEqual(inspect()['platform'], 'macos')
                        else:
                            with self.assertRaisesRegex(ValueError, 'segment'):
                                inspect()

    def test_every_required_file_missing_is_rejected(self):
        for layout, root in self.roots.items():
            for path in sorted(root.rglob('*')):
                if not path.is_file():
                    continue
                original = path.read_bytes()
                mode = path.stat().st_mode
                with self.subTest(layout=layout, missing=str(path.relative_to(root))):
                    path.unlink()
                    try:
                        with self.assertRaises(ValueError):
                            self.check(layout)
                    finally:
                        self.put(path, original, mode)

    def test_unreadable_empty_and_unexecutable_files(self):
        for layout, relative, executable in (
                ('core', 'bin/cavetto-dev-host', True),
                ('core', 'start.command', True), ('core', 'motion.command', True),
                ('core', 'apps/foundation/welcome.xml', False),
                ('interactive', 'cavetto-dev', True),
                ('interactive', 'run-interactive.command', True),
                ('interactive', 'dist/settings-solid.debug.js.map', False),
                ('app', 'Contents/MacOS/Cavetto', True),
                ('app', 'Contents/Resources/FFmpeg.LICENSE.txt', False)):
            path = self.roots[layout] / relative
            original, mode = path.read_bytes(), path.stat().st_mode
            for invalid_mode in ([0, 0o644] if executable else [0]):
                with self.subTest(layout=layout, path=relative, mode=invalid_mode):
                    path.chmod(invalid_mode)
                    try:
                        with self.assertRaises(ValueError):
                            self.check(layout)
                    finally:
                        path.chmod(mode)
            path.write_bytes(b'')
            try:
                with self.assertRaisesRegex(ValueError, 'Empty'):
                    self.check(layout)
            finally:
                path.write_bytes(original)

    def test_command_wrong_paths_or_extra_code_fail_without_execution(self):
        for layout, name in (('core', 'start.command'), ('core', 'motion.command'),
                             ('interactive', 'run-interactive.command')):
            path = self.roots[layout] / name
            original = path.read_bytes()
            for bad in (original.replace(b'./bin/', b'../bin/').replace(b'"dist/', b'"../dist/'),
                        original + b'\ntouch SHOULD_NOT_EXIST\n'):
                self.assertNotEqual(bad, original)
                path.write_bytes(bad)
                with self.subTest(layout=layout, name=name), self.assertRaisesRegex(ValueError, 'launch command'):
                    self.check(layout)
            path.write_bytes(original)
        self.assertFalse((self.base / 'SHOULD_NOT_EXIST').exists())

    def test_redirected_files_directories_and_package_roots(self):
        for layout, relative in (('core', 'bin/cavetto-dev-host'), ('core', 'dist'),
                                 ('interactive', 'dist/settings-solid.debug.js'),
                                 ('app', 'Contents/Resources')):
            root = self.roots[layout]
            path = root / relative
            saved = self.base / 'redirect target'
            path.rename(saved)
            path.symlink_to(saved, target_is_directory=saved.is_dir())
            try:
                with self.subTest(layout=layout, path=relative), self.assertRaises(ValueError):
                    self.check(layout)
            finally:
                path.unlink()
                saved.rename(path)
        alias = self.base / 'alias'
        alias.symlink_to(self.roots['core'], target_is_directory=True)
        with self.assertRaisesRegex(ValueError, 'Redirected'):
            macos.verify(alias, 'core', ['arm64'])

    def test_unsearchable_resources_directory(self):
        path = self.roots['app'] / 'Contents/Resources'
        path.chmod(0o600)
        try:
            with self.assertRaisesRegex(ValueError, 'unsearchable'):
                self.check('app')
        finally:
            path.chmod(0o755)

    def test_macho_architecture_truncation_and_universal(self):
        for layout, relative in (('core', 'bin/cavetto-dev-host'), ('interactive', 'cavetto-dev'),
                                 ('app', 'Contents/MacOS/Cavetto')):
            path = self.roots[layout] / relative
            original = path.read_bytes()
            for data in (macho(0x01000007), original[:12], b'not a Mach-O' * 8):
                path.write_bytes(data)
                with self.subTest(layout=layout), self.assertRaises(ValueError):
                    self.check(layout)
            path.write_bytes(original)
        path = self.roots['app'] / 'Contents/MacOS/Cavetto'
        path.write_bytes(universal())
        report = macos.verify(self.roots['app'], 'app', ['arm64', 'x86_64'])
        self.assertEqual(report['arches'], ['arm64', 'x86_64'])

    def test_platform_is_checked_in_every_slice(self):
        path = self.roots['app'] / 'Contents/MacOS/Cavetto'
        for wide in (False, True):
            with self.subTest(wide=wide):
                path.write_bytes(universal(wide=wide))
                macos.verify(self.roots['app'], 'app', ['arm64', 'x86_64'])
                path.write_bytes(universal(platform=2, wide=wide))
                with self.assertRaisesRegex(ValueError, 'macOS'):
                    macos.verify(self.roots['app'], 'app', ['arm64', 'x86_64'])

    def test_foreign_or_malformed_commands_cannot_launch(self):
        for layout, relative in (('app', 'Contents/MacOS/Cavetto'), ('core', 'bin/cavetto-dev-host'),
                                 ('interactive', 'cavetto-dev')):
            path = self.roots[layout] / relative
            for commands in [(build_version(2),), (build_version(7),),
                             (struct.pack('<4I', 0x25, 16, 0, 0), build_version()),
                             (struct.pack('<II', 0x32, 8),), (struct.pack('<II', 1, 0),),
                             (struct.pack('<II', 1, 80),), (struct.pack('<II', 1, 8),)]:
                with self.subTest(layout=layout, commands=commands):
                    path.write_bytes(macho(0x0100000C, *commands))
                    with self.assertRaises(ValueError):
                        self.check(layout)

    def test_swapped_release_slots_are_rejected_despite_matching_digests(self):
        dist = self.roots['core'] / 'dist'
        for suffix in ('.js', '.js.manifest.json'):
            shell, reader = (dist / (role + suffix) for role in ('shell', 'feed-reader'))
            first, second = shell.read_bytes(), reader.read_bytes()
            shell.write_bytes(second)
            reader.write_bytes(first)
        with self.assertRaisesRegex(ValueError, 'release bundle: shell'):
            self.check('core')

    def test_release_digest_and_forbidden_map(self):
        dist = self.roots['core'] / 'dist'
        script = dist / 'shell.js'
        script.write_bytes(b'changed')
        with self.assertRaisesRegex(ValueError, 'digest'):
            self.check('core')
        manifest = dist / 'shell.js.manifest.json'
        info = json.loads(manifest.read_bytes())
        info.update(artifact_digest=hashlib.sha256(script.read_bytes()).hexdigest(),
                    sourcemap_file='shell.js.map', sourcemap_digest='0' * 64)
        manifest.write_text(json.dumps(info))
        read = Path.read_bytes

        def guarded(path):
            self.assertNotEqual(path, dist / 'shell.js.map')
            return read(path)

        with patch.object(Path, 'read_bytes', guarded), self.assertRaisesRegex(ValueError, 'release bundle'):
            self.check('core')

    def test_truncated_plist_is_a_structured_cli_rejection(self):
        path = self.roots['app'] / 'Contents/Info.plist'
        path.write_bytes(path.read_bytes().split(b'</dict>')[0])
        result = self.cli('app')
        self.assertEqual(result.returncode, 1)
        self.assertIn('CAVETTO_MACOS_PACKAGE_REJECTED:', result.stderr)
        self.assertNotIn('Traceback', result.stderr)
        self.assertNotIn('VERIFIED', result.stdout)

    def test_stale_js_map_and_unsafe_manifest_path(self):
        root = self.roots['interactive']
        for relative in ('dist/settings-solid.debug.js', 'dist/settings-solid.debug.js.map'):
            path = root / relative
            original = path.read_bytes()
            path.write_bytes(original + b'changed')
            with self.assertRaisesRegex(ValueError, 'digest'):
                self.check('interactive')
            path.write_bytes(original)
        manifest = root / 'dist/settings-solid.debug.js.manifest.json'
        metadata = json.loads(manifest.read_bytes())
        metadata['sourcemap_file'] = '../outside.map'
        manifest.write_text(json.dumps(metadata))
        with self.assertRaisesRegex(ValueError, 'source map path'):
            self.check('interactive')

    def test_app_identity_and_required_resource_path(self):
        path = self.roots['app'] / 'Contents/Info.plist'
        info = plistlib.loads(path.read_bytes())
        info['CFBundleExecutable'] = '../Cavetto'
        path.write_bytes(plistlib.dumps(info))
        with self.assertRaisesRegex(ValueError, 'Info.plist'):
            self.check('app')
        info['CFBundleExecutable'] = 'Cavetto'
        path.write_bytes(plistlib.dumps(info))
        resources = self.roots['app'] / 'Contents/Resources'
        resources.rename(self.roots['app'] / 'Resources')
        with self.assertRaisesRegex(ValueError, 'Resources'):
            self.check('app')

    def test_cli_rejects_missing_launcher_and_missing_app_resources(self):
        for layout, relative in (('core', 'start.command'), ('interactive', 'run-interactive.command'),
                                 ('app', 'Contents/Resources/README.txt')):
            (self.roots[layout] / relative).unlink()
            result = self.cli(layout)
            self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
            self.assertIn('CAVETTO_MACOS_PACKAGE_REJECTED:', result.stderr)
            self.assertNotIn('VERIFIED', result.stdout)

    def test_invalid_arches_and_layout(self):
        for arches in ([], ['arm64', 'arm64'], ['aarch64'], ['']):
            with self.subTest(arches=arches), self.assertRaises(ValueError):
                macos.verify(self.roots['core'], 'core', arches)
        with self.assertRaises(ValueError):
            macos.verify(self.roots['core'], 'unknown', ['arm64'])


if __name__ == '__main__':
    unittest.main()
