"""One local product candidate at a time. Only trusted, versioned recipe code can edit.
No model text is interpreted as code or an argument, including when tests or reviews fail.
"""
from tree_paths import checkout_root
import fcntl
import json
import os
import re
import subprocess as sp
from contextlib import contextmanager
from pathlib import Path

from graph import Action, Flow, Halt, I, Result, Spec, identity, label
from agents import N, digest, git, save, Invalid
from investigate import send
from engine import atomic


def regular(path,root):
    if not path.is_file() or path.is_symlink() or path.resolve()!=root.resolve()/path.relative_to(root) or path.stat().st_nlink!=1:
        raise Halt('unexpected workspace entry')
    return path.read_text()


def artifact(path):
    return dict(path=str(path.relative_to(I)),sha256=digest(path.read_bytes()))


def checked_log(record):
    path=I/record["path"]
    if not path.resolve().is_relative_to((I/"logs").resolve()) or artifact(path)!=record:
        raise Halt("artifact changed")
    return path.read_text(errors="replace")


@contextmanager
def exclusive(name):
    with (I/"locks"/(label(name)+".guard")).open("a") as f:
        fcntl.flock(f,fcntl.LOCK_EX)
        yield


class Workshop:
    def __init__(self,recipe,tag,stage,revision,base,*,local=False):
        self.tag=label(tag)
        self.r=recipe
        self.stage=checkout_root(I)/label(stage)
        self.folder=I/"logs"/self.tag
        self.folder.mkdir(exist_ok=True)
        self.revision,self.base,self.local=revision,base,local
        self.paths={recipe.CHECK,recipe.TARGET}
        for path in self.paths:
            if not re.fullmatch(r"(?:crates|apps|tests|packages|docs)/[a-zA-Z0-9_./-]+",path) or '..' in path:
                raise ValueError("unapproved destination")
        self.original={p:git(self.stage,'show',revision+':'+p)+'\n' for p in self.paths}
        self.test=self.r.regression(self.original[self.r.CHECK])
        version=identity([digest(Path(__file__).read_bytes()),digest(Path(recipe.__file__).read_bytes()),self.test,local,stage])
        def action(fn,*resources,remote=False):
            return Action(fn,remote=remote,resources=lambda _:tuple(resources),version=version)
        lock="stage:"+stage
        actions={'fixture':action(self.fixture,lock),
                 'fail':action(self.fail,lock,'cargo:mac'),
                 'implement':action(self.develop,remote=True),
                 'assemble':action(self.assemble,lock),
                 'test':action(self.green,'cargo:mac'),
                 'host':action(self.host,'docker:next'),
                 'audit':action(self.audit,'cargo:mac'),
                 'review':action(self.review,remote=True),
                 'handoff':action(self.handoff,lock,'product:local')}
        self.flow=Flow(I/'dispatch.db',tag,revision,base,actions,max_nodes=9)
        self.flow.add([Spec("fixture","fixture",risk=5,attempts=1),
                       Spec("red","fail",after=("fixture",),attempts=1),
                       Spec("develop","implement",after=("red",),attempts=3),
                       Spec("candidate","assemble",after=("develop",),attempts=1),
                       *[Spec(key,key,after=("candidate",),attempts=1) for key in ("test","host","audit")],
                       Spec("check","review",after=("candidate","red","test","host","audit"),risk=5),
                       Spec("receipt","handoff",after=("candidate","check","test","host","audit"),attempts=1,risk=5)])

    def assert_scope(self,ctx,expected=None):
        if not ctx.alive() or git(self.stage,'rev-parse','HEAD')!=self.revision:
            raise Halt('stale workspace')
        changed=set(git(self.stage,'diff','--name-only','HEAD').splitlines())
        if (not changed<=self.paths or git(self.stage,'ls-files','--others','--exclude-standard')
            or git(self.stage,'diff','--cached','--name-only')):
            raise Halt('outside declared files')
        for path in self.paths:
            regular(self.stage/path,self.stage)
        if expected and self.patch()!=expected:
            raise Halt('candidate drift')

    def patch(self):
        data=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary','HEAD','--',*sorted(self.paths)],cwd=self.stage)
        return digest(data)

    def execute(self,ctx,argv,timeout=360):
        log=self.folder/(ctx.name+"-"+ctx.token+".log")
        env=dict(os.environ,N=str(self.stage),BASE=self.base)
        with log.open('xb') as out:
            rc=sp.run(argv,cwd=self.stage,stdout=out,stderr=sp.STDOUT,env=env,timeout=timeout).returncode
        return rc,log

    def source(self,p,a,b):
        return p+"\n"+"\n".join((self.stage/p).read_text().splitlines()[a-1:b])+"\n"

    def fixture(self,ctx):
        self.assert_scope(ctx)
        pre=I/'plans'/('flow-'+self.r.CASE+'-worker')
        if ((pre/'work-sha').read_text().strip()!=self.revision or self.base not in (pre/'plan').read_text()
            or not (pre/'audit').read_text().strip() or (pre/'audit').read_text().startswith('FAIL')):
            raise Halt("successful baseline preflight required")
        if (self.stage/self.r.TARGET).read_text()!=self.original[self.r.TARGET]:
            raise Halt("unexpected production change")
        path=self.stage/self.r.CHECK
        if path.read_text() not in (self.original[self.r.CHECK],self.test):
            raise Halt("unexpected test change")
        if path.read_text()!=self.test:
            atomic(path,self.test)
        return Result(dict(patch=self.patch(),test=self.r.FILTER))

    def command(self):
        return ["cargo","test","--locked","-j","2","-p",self.r.PACKAGE,"--lib",self.r.FILTER,"--","--nocapture"]

    def fail(self,ctx):
        initial=ctx.inputs["fixture"]["patch"]
        self.assert_scope(ctx,initial)
        rc,log=self.execute(ctx,self.command(),720)
        text=log.read_text(errors="replace")
        if rc!=101 or self.r.RED not in text or self.r.FILTER not in text or "0 passed; 1 failed" not in text:
            raise Halt("regression not reproduced exactly, see "+log.name)
        self.assert_scope(ctx,initial)
        return Result(dict(red=artifact(log),patch=initial,reason=self.r.RED))

    def develop(self,ctx):
        self.assert_scope(ctx,ctx.inputs["red"]["patch"])
        checked_log(ctx.inputs["red"]["red"])
        prompt=self.r.proposal()+"\n首败断言 "+self.r.RED+"\n"+self.r.context(self.source)
        obj,stamp=send(ctx,self.stage,prompt,self.tag,"develop")
        candidate=self.r.implement(self.original[self.r.TARGET],obj)
        return Result(dict(decision=obj,body=digest(candidate.encode()),initial=ctx.inputs["red"]["patch"],**stamp))

    def assemble(self,ctx):
        dev=ctx.inputs["develop"]
        self.assert_scope(ctx,dev['initial'])
        target=self.stage/self.r.TARGET
        code=self.r.implement(self.original[self.r.TARGET],dev["decision"])
        if dev['body']!=digest(code.encode()) or target.read_text()!=self.original[self.r.TARGET]:
            raise Halt("unexpected proposal")
        atomic(target,code)
        self.assert_scope(ctx)
        git(self.stage,"diff","--check")
        data=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary','HEAD','--',*sorted(self.paths)],cwd=self.stage)
        p=self.folder/(ctx.token+".patch")
        with p.open('xb') as output:output.write(data)
        return Result(dict(patch=digest(data),candidate=artifact(p),producer=dev["receipt"],files=sorted(self.paths)))

    def green(self,ctx):
        vote=ctx.inputs["candidate"]["patch"]
        self.assert_scope(ctx,vote)
        rc,log=self.execute(ctx,self.command(),720)
        text=log.read_text(errors="replace")
        if rc or self.r.FILTER not in text or "1 passed; 0 failed" not in text:
            raise Halt("candidate failed regression "+log.name)
        self.assert_scope(ctx,vote)
        return Result(dict(patch=vote,mac=artifact(log)))

    def host(self,ctx):
        vote=ctx.inputs["candidate"]["patch"]
        self.assert_scope(ctx,vote)
        if self.r.PACKAGE!="cavetto-foundation-host":
            raise Halt("missing host runner")
        token=self.tag+'-'+ctx.token
        with exclusive("docker-next"):
            rc,log=self.execute(ctx,[I/'live-save',token],900)
        evidence=I/'logs'/(token+'.log')
        if rc or not evidence.is_file():
            raise Halt("linux failure "+log.name)
        text=evidence.read_text(errors="replace")
        counts=re.findall(r'test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;',text)
        if self.r.FILTER not in text or not counts or int(counts[-1])<171:
            raise Halt("incomplete Linux evidence")
        self.assert_scope(ctx,vote)
        return Result(dict(patch=vote,linux=artifact(evidence),passed=int(counts[-1])))

    def audit(self,ctx):
        vote=ctx.inputs["candidate"]["patch"]
        self.assert_scope(ctx,vote)
        rc,log=self.execute(ctx,[os.sys.executable,"-B","tools/architecture_check.py","audit","--base",self.base],600)
        notes=[l for l in log.read_text().splitlines() if l.startswith("review ")]
        if rc!=0 and not (rc==2 and notes and not re.search(r"(?im)^error ",log.read_text())):
            raise Halt("architecture failure "+log.name)
        self.assert_scope(ctx,vote)
        return Result(dict(patch=vote,audit=artifact(log),pending=len(notes),exit=rc))

    def review(self,ctx):
        inputs=ctx.inputs
        package=inputs["candidate"]
        self.assert_scope(ctx,package["patch"])
        diff=checked_log(package["candidate"])
        proofs=[]
        for k,evidence in [('red','red'),('test','mac'),('host','linux')]:
            proof=checked_log(inputs[k][evidence])
            proofs.append('\n'.join(x for x in proof.splitlines() if self.r.FILTER in x or 'test result:' in x or self.r.RED in x)[-840:])
        prompt="""你没有参与开发，独立复核以下局部差异。检查真实首败、原有测试断言不被削弱、调用方行为和回归。只裁决此补丁。外部评审及待验证范围置于 limits。发现具体阻塞代码问题 verdict=repair。返回 {"verdict":"pass 或 repair","blocking":[],"reason":"具体依据","limits":[]}。只使用以下材料。
""" +json.dumps(proofs,ensure_ascii=False)+"\n"+diff+"\n"+self.r.context(self.source)
        obj,stamp=send(ctx,self.stage,prompt,self.tag,"review")
        if obj.get("verdict")=="repair" and obj.get('blocking'):
            raise Halt("independent repair request "+stamp["receipt"])
        if obj.get("verdict")!="pass" or obj.get('blocking')!=[] or not obj.get('reason') or not isinstance(obj.get("limits"),list):
            raise Invalid("invalid assessment")
        self.assert_scope(ctx,package['patch'])
        return Result(dict(patch=package["patch"],review=obj,**stamp))

    def handoff(self,ctx):
        package=ctx.inputs["candidate"]
        patch=package['patch']
        self.assert_scope(ctx,patch)
        if (any(v['patch']!=patch for v in ctx.inputs.values()) or
            ctx.inputs['check']['receipt']==package['producer']):
            raise Halt("independent evidence mismatch")
        raw=checked_log(package['candidate']).encode()
        if digest(raw)!=patch: raise Halt("patch corruption")
        for k,field in (("host","linux"),("test","mac"),("audit","audit")):
            checked_log(ctx.inputs[k][field])
        receipt=dict(base=self.base,revision=self.revision,checks=ctx.inputs,merge=False)
        if self.local:
            with exclusive('product-local'):
                if (git(N,'rev-parse','HEAD')!=self.revision or git(N,'status','--porcelain')
                    or git(N,'branch','--show-current')!='iterate/20261224-resume' or not ctx.alive()):
                    raise Halt("product moved; revalidate")
                for path in self.paths:
                    if regular(N/path,N)!=self.original[path]: raise Halt("newer local changes")
                sp.run(["git","apply","--check","--index","-"],cwd=N,input=raw,check=True)
                sp.run(["git","apply","--index","-"],cwd=N,input=raw,check=True)
                if set(git(N,'diff','--cached','--name-only').splitlines())!=self.paths:
                    raise Halt("unexpected stage; inspect")
                git(N,'diff','--cached','--check')
                if not ctx.alive():raise Halt('lease changed at publish')
                git(N,'-c','user.name=Cavetto Local Swarm','-c','user.email=swarm@localhost',
                    'commit','--only','-m',self.r.MSG,'--',*sorted(self.paths))
                receipt['local_commit']=git(N,'rev-parse','HEAD')
        out=self.folder/(ctx.token+'-handoff.json')
        save(out,receipt)
        return Result(dict(summary=artifact(out),local=receipt.get('local_commit'),merge=False))

if __name__=="__main__":
    import admit
    from investigate import REV,BASE
    import sys
    if sys.argv[1:] not in ([],['--integrate-local']):raise SystemExit('unknown action')
    runner=Workshop(admit,'admit-v1','flow-admit',REV,BASE,local=len(sys.argv)>1)
    states=runner.flow.run()
    print(states)
    raise SystemExit(0 if all(v=='done' for v in states.values()) else 1)
