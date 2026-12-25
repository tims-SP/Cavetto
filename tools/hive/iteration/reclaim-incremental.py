"""Remove only idle rustc incremental caches in this session's two build targets."""
import shutil,sys,subprocess as sp,re,os
from pathlib import Path
if any(sp.run(['pgrep','-x',name],stdout=sp.DEVNULL).returncode!=1 for name in ('rustc','cargo')):raise RuntimeError('active compiler')
root=Path(sys.argv[1])
if root.resolve()!=root or not (str(root)=='/next/target/debug/incremental' or root==Path(__file__).resolve().parents[2]/'Cavetto-delivery/target/debug/incremental'):raise RuntimeError('unexpected directory')
removed=amount=0
for unit in root.iterdir():
 if unit.is_symlink() or not unit.is_dir() or not re.fullmatch(r'cavetto_[a-z0-9_]+-[a-z0-9]+',unit.name):continue
 for directory in unit.iterdir():
  if not directory.is_dir() or directory.is_symlink() or not re.fullmatch('s-[a-z0-9]+-[0-9a-z]+-[a-z0-9]+',directory.name):continue
  if not (directory/'dep-graph.bin').is_file() or not (directory/'query-cache.bin').is_file():continue
  if not all(f.is_file() and not f.is_symlink() and f.suffix in ('.bin','.o','.rmeta','.bc') for f in directory.iterdir()):continue
  amount+=sum(f.stat().st_size for f in directory.iterdir())
  shutil.rmtree(directory)
  removed+=1
print(removed,amount//2**20,'MiB of generated object cache')
