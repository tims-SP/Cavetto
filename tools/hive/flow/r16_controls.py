"""Execute the exact compiled fixture alongside the source model, plus native capture fallback."""
from graph import I,Halt
from agents import N,git
from workshop import exclusive
from host_checks import ENTRY
from pathlib import Path
import subprocess as sp,tempfile
REV='7231c6eb4a016bb20d35185b676cb3763945c366'
SCRIPT=r'''export CARGO_INCREMENTAL=0
export CARGO_BUILD_JOBS=3
sha256sum tests/fixtures/board-document.runtime.js{,.json} > before.txt
node tools/run-ts.mjs tests/ts/run-board-document.ts
node tools/build-board-model-fixture.mjs
sha256sum -c before.txt
python3 -B - <<'PY'
from pathlib import Path
s=Path("tests/ts/run-board-document.ts").read_text()
a='const {BoardDocumentTransport} = await import("../../apps/foundation/board-document-transport.ts");'
b='const {exportSourceExcerpt, formatBookExport} = await import("../../apps/foundation/source-excerpt.ts");'
assert s.count(a)==s.count(b)==1
text=s.replace(a,'import {runInThisContext} from "node:vm"; import {readFileSync} from "node:fs"; const {BoardDocumentTransport, formatBookExport} = runInThisContext(readFileSync("tests/fixtures/board-document.runtime.js","utf8")+"\\n;cavettoBoardDocumentFixture");').replace(b,b.replace(', formatBookExport',''))
Path('tests/ts/run-real-compiled.ts').write_text(text)
PY
node tools/run-ts.mjs tests/ts/run-real-compiled.ts
echo BOARD_FIXTURE_TRANSPORT_CHECKED
cargo test --locked --release --offline -p cavetto-runtime --lib -- tests::slice5_capture_render_and_golden_workflow golden::tests:: --nocapture
'''
def run(name,script):
    if git(N,'rev-parse','HEAD')!=REV or git(N,'status','--porcelain'):raise Halt('revision changed')
    with exclusive('linux-cargo-check'),tempfile.TemporaryFile() as source:
        sp.run(['git','archive','--format=tar',REV],cwd=N,stdout=source,check=True)
        source.seek(0)
        log=I/'logs'/name
        with log.open('xb') as out:
            code=sp.run([I/'run','dx','bash','-ec',ENTRY+script,'--',REV],stdin=source,stdout=out,stderr=sp.STDOUT,timeout=1300).returncode
        text=log.read_text(errors='replace')
        if code or text.count('PASS source excerpt export:')!=2 or 'test tests::slice5_capture_render_and_golden_workflow ... ok' not in text or '0 failed;' not in text:
            raise Halt('review '+log.name)
if __name__=='__main__':run('r16-board-golden-linux.log',SCRIPT)
