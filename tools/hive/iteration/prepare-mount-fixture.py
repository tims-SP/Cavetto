"""Compile an isolated test provisioner with this exact build's Cargo artifacts."""
from pathlib import Path
import subprocess as sp, json, os
manifest=Path('crates/cavetto-dev-host/src/desktop/save_mounts/tests.rs')
unit=manifest.read_text().split('#[test]')[0]
unit=unit.replace('use super::*;', 'use std::{fs, path::{Path, PathBuf}};\nuse anyhow::Result;\nuse cavetto_core::{storage::StorageSpaces, package::Source};')
unit=unit.replace('use cavetto_foundation::Workspace;', '').replace('use cavetto_scene_mutation::ui_backend::NullUiBackend;', '').replace('use std::sync::Arc;', '')
unit=unit.replace('../../../../../dist/', str(Path.cwd()/'dist')+'/')
unit=unit.replace('let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());', 'let root = PathBuf::from(std::env::args().nth(1).unwrap());')
unit=unit[:unit.index('impl Drop for Fixture')] + unit[unit.index('fn sign('):]
unit+="""
fn main() -> Result<()> {
    let fx = Fixture::new()?;
    let profile = fx.root.join("profile");
    let spaces = StorageSpaces::from_roots(profile.join("system"),profile.join("sandboxes"),profile.join("apps/foundation")).map_err(anyhow::Error::msg)?;
    let mut core = Core::open_spaces(spaces).map_err(anyhow::Error::msg)?;
    for pin in std::iter::once(&fx.pins["board"]).chain(fx.pins["receivers"].as_array().unwrap()) {
        let bytes=fs::read(fx.root.join(pin["archive"].as_str().unwrap()))?;
        let (envelope,sig)=bytes.split_at(bytes.len()-cavetto_install::SIGNATURE_LEN);
        let key=fs::read(fx.root.join(pin["public_key"].as_str().unwrap()))?;
        let trust=Source::Ed25519{publisher:pin["publisher"].as_str().unwrap(),public_key:&key,signature:sig};
        core.import_from(envelope,trust).map_err(anyhow::Error::msg)?;
    }
    assert_eq!(core.installations()?.len(),3);
    Ok(())
}
"""
target=Path('/tmp/cavetto-pins-tools')
target.mkdir(exist_ok=True)
source=target/'make-profile.rs'
source.write_text(unit)
artifacts={}
paths=set()
cmd=['cargo','build','--locked','-p','cavetto-dev-host','--no-default-features','--features','bundled-desktop','--bin','cavetto','--message-format','json']
for line in sp.check_output(cmd, text=True).splitlines():
 item=json.loads(line)
 if item.get('reason')=='compiler-artifact': paths.update(str(Path(x).parent) for x in item['filenames'] if x.endswith(('.rlib','.so')))
 if item.get('reason')=='compiler-artifact' and item['target']['name'] in {'cavetto_install','cavetto_core','serde_json','anyhow'}:
  for path in item['filenames']:
   if path.endswith('.rlib'):artifacts[item['target']['name']]=path
assert len(artifacts)==4
args=['rustc','--edition=2021','-L','dependency='+str(Path.cwd()/'target/debug/deps'),'-C','debuginfo=0','-o',str(target/'make-profile'),str(source)]
for folder in sorted(paths): args.extend(['-L','dependency='+folder])
for key,path in artifacts.items():args.extend(['--extern',key+'='+path])
sp.run(args,check=True)
print('profile provisioner compiled')
