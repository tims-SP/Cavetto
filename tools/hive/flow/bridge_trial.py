"""Exercise both staging operations while obtaining architecture from the shipped bridge."""
from delivery import replace,Halt,I,git
from pathlib import Path
import subprocess as sp
CORE='tools/package_core.py'
INTERACTIVE='tools/package_interactive.py'
TEST='tools/tests/test_package_interactive.py'
PATHS=(CORE,INTERACTIVE,TEST)
OLD='4f49412e95e3f00062237fe2ee8db9bc84bd2856'
REV='d680ce6e30b23d901c4596b00697cb90a7e966e6'

def fixtures(text):
    before='    def test_missing_manifest_or_corrupt_assets_never_publish_a_partial_package(self):'
    return replace(text,before,r'''    def test_web_instructions_follow_the_staged_bridge(self):
        bridge = self.root / "target/release/cavetto-web-bridge"
        for machine, platform in ((183, "Linux aarch64"), (62, "Linux x86_64"), (0, "Linux")):
            with self.subTest(platform=platform):
                # Staging reads the platform hint only. It never executes this fixture.
                bridge.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + machine.to_bytes(2, "little"))
                out = self.root / f"Web Preview {machine}"
                stage("web", out, self.root)
                self.assertEqual((out / bridge.name).read_bytes(), bridge.read_bytes())
                readme = (out / "README.txt").read_text(encoding="utf-8")
                self.assertIn(f"Web Preview for {platform}.", readme)
                self.assertIn("python3 serve-web.py", readme)
                launcher = (out / "serve-web.py").read_text(encoding="utf-8")
                self.assertIn(f"Run the {platform} Web Preview bridge on loopback.", launcher)
                self.assertIn("127.0.0.1", launcher)
                compile(launcher, "serve-web.py", "exec")

'''+before)
def core(text):
    where='def stage(root, target):'
    return replace(replace(text,where,'''def web_bridge_platform(bridge: Path) -> str:
    """Describe the bundled executable, independent of the packaging machine."""
    if __package__:
        from .verify_package import inspect_elf
    else:
        from verify_package import inspect_elf

    with bridge.open("rb") as source:
        header = source.read(20)
    try:
        return "Linux " + inspect_elf(header)
    except ValueError:
        # The label is advisory. Keep the existing staging requirements.
        return "Linux"


'''+where),'''    hint = ("After startup open http://127.0.0.1:8788/ in a local browser. Keep the Linux x86_64 bridge running.\\n"''',
'''    hint = ("After startup open http://127.0.0.1:8788/ in a local browser. "
            f"Keep the {web_bridge_platform(root / 'bin' / host)} bridge running.\\n"''')

def interactive(text):
    init='DESKTOP, WEB_ASSETS, stage_web_assets, verified_bundle'
    if text.count(init)!=2:raise Halt('imports moved')
    text=text.replace(init,init+', web_bridge_platform')
    text=replace(text,'Run the Linux x86_64 Web Preview bridge on loopback.','Run the @PLATFORM@ Web Preview bridge on loopback.')
    text=replace(text,'''            filename, text = "serve-web.py", WEB
            hint = ("Web Preview for Linux x86_64. Run python3 serve-web.py [port] and open the printed URL.\\n"
                    "Keep the local bridge running. Static file hosting alone cannot serve this preview.\\n")
''','')
    return replace(text,'        launcher = root / filename','''        if target == "web":
            platform = web_bridge_platform(root / "cavetto-web-bridge")
            filename, text = "serve-web.py", WEB.replace("@PLATFORM@", platform)
            hint = (f"Web Preview for {platform}. Run python3 serve-web.py [port] and open the printed URL.\\n"
                    "Keep the local bridge running. Static file hosting alone cannot serve this preview.\\n")
        launcher = root / filename''')

def revised(original):
    return {CORE:core(original[CORE]),INTERACTIVE:interactive(original[INTERACTIVE]),TEST:fixtures(original[TEST])}

def simulate():
    repo=I/'verified/kit-4f49'
    if git(repo,'rev-parse','HEAD')!=OLD or git(repo,'status','--porcelain'):raise Halt('source changed')
    src={p:(repo/p).read_text() for p in PATHS}
    dest=revised(src)
    for case,paths in [('red',[TEST]),('green',[CORE,INTERACTIVE])]:
        for p in paths:(repo/p).write_text(dest[p])
        with (I/'logs'/('kit-doc-'+case+'.log')).open('xb') as log:
            rc=sp.run(['python3','-B','-m','unittest','-v','tools.tests.test_package_interactive','tools.tests.test_package_core'],cwd=repo,stdout=log,stderr=sp.STDOUT,timeout=130).returncode
        print(case,rc,flush=True)
        if (case=='red')!=(rc!=0):raise Halt('unexpected staging test outcome')
