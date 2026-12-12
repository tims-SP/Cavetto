from pathlib import Path
import hashlib, tarfile, subprocess
version="153.9.0-0"
crate="mozjs_sys-"+version
archive=Path(crate+".crate")
subprocess.run(["curl","-fsSL","--retry","3",f"https://static.crates.io/crates/mozjs_sys/{archive}","-o",str(archive)],check=True)
assert hashlib.sha256(archive.read_bytes()).hexdigest()=="19b4ff0a56583210227c1f036bea7101d4c0d11f3b1c18281ed5f0df8a90abde"
subprocess.run(["tar","xf",str(archive)],check=True)
def replace(path,old,new):
    p=Path(path)
    t=p.read_text()
    assert t.count(old)==1,path
    p.write_text(t.replace(old,new))
replace(crate+'/mozjs/js/moz.configure','@depends(target)\ndef has_apple_fast_wx(target):\n    return target.kernel', '''@depends(target, "--enable-jit")
def has_apple_fast_wx(target, jit_enabled):
    if not jit_enabled:
        return False
    return target.kernel''')
replace(crate+'/build.rs','let mut cmd = Command::new(&make);','let mut cmd = Command::new(&make);\n    cmd.env_remove("IPHONEOS_DEPLOYMENT_TARGET");')
replace('Cargo.toml','[patch.crates-io]','[patch.crates-io]\nmozjs_sys={path="'+crate+'"}')
replace('Cargo.lock','name = "mozjs_sys"\nversion = "'+version+'"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "19b4ff0a56583210227c1f036bea7101d4c0d11f3b1c18281ed5f0df8a90abde"','name = "mozjs_sys"\nversion = "'+version+'"')
