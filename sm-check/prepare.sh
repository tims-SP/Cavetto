set -eu
curl -fLsS --retry 3 https://static.crates.io/crates/mozjs/mozjs-0.29.1.crate -o mozjs.crate
python3 - <<'PY'
import hashlib,pathlib
assert hashlib.sha256(pathlib.Path('mozjs.crate').read_bytes()).hexdigest()==pathlib.Path('mozjs.sha256').read_text().split()[0]
PY
tar xf mozjs.crate
python3 - <<'PY'
import pathlib
p=pathlib.Path('mozjs-0.29.1/src/rust.rs')
s=p.read_text()
anchor='        InitSelfHostedCode(js_context'
assert s.count(anchor)==1
p.write_text(s.replace(anchor,'        assert!(crate::jsapi::UseInternalJobQueues(js_context.as_ptr()));\n'+anchor))
PY
