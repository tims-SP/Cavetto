from agents import *
from ready import Pool,Job
from pathlib import Path
import json,os,re,subprocess
path='crates/cavetto-core/src/install/first_install.rs'
t=N/path
sha=git(N,'rev-parse','HEAD')
base=git(N,'show',f'{sha}:{path}')+'\n'
ctx=source(path,1,39)+source(path,128,139)+source(path,335,359)+source(path,419,435)
subprocess.run([I/'prep','install-mode-worker',path],check=True)
goal='Linux Docker：默认 umask 0022 下首次安装 4 例失败，umask 0077 下全绿。私有目录对组及其他人不可访问。使用 tempfile::Builder 的创建时接口，Linux 下显式设置 mode，非 Linux 行为保持，步骤须在 tempdir_in 前。不允许 chmod、放宽断言、修改进程 umask 或权限兜底。仅输出 {"summary":"理由","method":"Builder方法名","mode":"0o开头的 Rust 八进制字符串","os":"Linux 目标 cfg 值","trait":"Unix trait 的名称"}。'
job='install-private'
def worker(n):
 out=I/'review'/f'{job}-{n}.json'
 if out.exists():
  return json.loads(out.read_text())
 last=I/'review'/f'{job}-{n-1}.json'
 extra='\n请复查此前方案，未通过创建时权限约束。'+last.read_text()[:400] if last.exists() else ''
 obj=task(f'{job}-{n}','develop' if n==1 else 'repair',goal+extra,ctx)
 if not obj or [obj.get(k) for k in ('method','mode','os','trait')]!=['permissions','0o700','linux','PermissionsExt']:
  raise Invalid('method, mode, os or trait mismatch')
 return obj
def tests(n):
 prompt='基于真实失败写最小 Rust 测试。只使用 Stage::prepare、fs::metadata、MetadataExt::mode，断言目录创建时仅所有者可读写执行，禁止用 chmod 或更改测试进程 umask。返回 {"summary":"简短理由","code":"Rust 测试"}。'
 result=task(f'{job}-tests-{n}','test',prompt,ctx)
 if not result:raise Invalid('no tests')
 return {'proposal':result.get('summary','')}
def develop(n):
 with pool.transaction() as c:
  response=json.loads(c.execute('select result from job where id=?',(job,)).fetchone()[0])
 assert [response[k] for k in ('method','mode','os','trait')]==['permissions','0o700','linux','PermissionsExt']
 if git(N,'rev-parse','HEAD')!=sha:raise Invalid('stale working copy')
 helper='''fn staging_directory(system: &Path, prefix: &str) -> io::Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    #[cfg(target_os = "OS")]
    {
        use std::os::unix::fs::TRAIT;
        // The fragment writer accepts only private directories. Apply the
        // mode at creation, independent of the caller's default umask.
        builder.METHOD(fs::Permissions::from_mode(MODE));
        // An unrecognized replacement must never be recursively removed.
        builder.disable_cleanup(true);
    }
    builder.prefix(prefix).tempdir_in(system)
}

'''.replace('OS',response['os']).replace('TRAIT',response['trait']).replace('METHOD',response['method']).replace('MODE',response['mode'])
 s=base.replace('impl Stage {',helper+'impl Stage {',1)
 a=s.index('        // The Linux staging namespace')
 b=s.index('        #[cfg(target_os = "linux")]',a)
 s=s[:a]+'        let temp = staging_directory(system, &prefix)?;\n'+s[b:]
 s,number=re.subn(r'tempfile::Builder::new\(\)\s*\.prefix\(&prefix\)\s*\.tempdir_in\((system|root)\)\?',r'staging_directory(\1, &prefix)?',s)
 if number!=3 or t.read_text() not in (base,s):raise Invalid('unrecognised worktree changes')
 t.write_text(s)
 return {'sha256':digest(s.encode())}
def run(n):
 file=I/'logs'/f'{job}-check{n}.log'
 def command(argv):
  with file.open('a') as log:subprocess.run(argv,check=True,cwd=N,stdout=log,stderr=subprocess.STDOUT)
 command(['cargo','rustc','--locked','-p','cavetto-core','--lib','--','-D','warnings'])
 command([I/'run','docker','cp',path,'cavetto-p0:/next/'+path])
 command([I/'run','dx','bash','-ec','for mask in 0022 0077 0000; do (umask "$mask"; cargo test --locked -p cavetto-core --lib install::first_install); done'])
 return {'log':file.name}
jobs=[Job(job,'develop',worker,remote=True,version=sha),Job(job+'-test','test',tests,remote=True,version=sha),Job(job+'-edit','write',develop,after=(job,),writes=(path,),attempts=1,version=sha),Job(job+'-check','test-run',run,after=(job+'-edit',),writes=('cargo-docker',),attempts=1,version=sha)]
pool=Pool(I/'dispatch.db', jobs)
print(pool.run())
