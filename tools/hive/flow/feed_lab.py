"""Turn bounded agent-designed examples into real, non-executable parser fixtures."""
from graph import Flow,Spec,Action,Result,Halt,I,identity,label
from investigate import BASE,send
from delivery import proof,verify
from agents import git,save,Invalid,digest
from pathlib import Path
import sys,os,json,re,subprocess as sp,html
from model_session import provider as session

REV='f7012e7475ff1a1cad8b43ccbea28ec6762edd96'
PATH='crates/cavetto-host-feeds/src/lib.rs'
REPO=I/'verified/focus-r8'
CASES={
 'heading':('h2','h3'),'paragraph':('p','p'),'section':('section','section'),
 'article':('article','article'),'aside':('aside','aside'),'address':('address','address'),
 'quote':('blockquote','blockquote'),'list':('li','li'),'definition':('dt','dd'),
 'figure':('figcaption','figcaption'),'header':('header','footer'),'main':('div','div'),
 'pre':('pre','pre'),'line':('br','br'),'rule':('hr','hr'),
 'table-heading':('th','th'),'table-cell':('td','td'),'table-mixed':('th','td'),
 'inline-cjk':('em','b'),'inline-name':('strong','i'),'inline-number':('span','small'),
 'inline-unit':('sub','sup'),'link-text':('a','span'),'code-label':('code','kbd'),
 'highlight':('mark','samp')
}
INLINE={'inline-cjk','inline-name','inline-number','inline-unit','link-text','code-label','highlight'}
RS=r'''
use cavetto_host_feeds::{read_local_feed,parse_foundation};
use std::io::{self,Read};
fn main(){
 let mut xml=String::new();
 io::stdin().take(8192).read_to_string(&mut xml).unwrap();
 let a=read_local_feed(xml.as_bytes()).unwrap();
 let b=parse_foundation("fixture",xml.as_bytes()).unwrap();
 assert_eq!((a.stories.len(),b.stories.len()),(1,1));
 for c in [a,b] { println!("{}",c.stories[0].text); }
}
'''
def render(case,v):
    a,b=CASES[case]
    left,mid,right=[v[k] for k in ('left','middle','right')]
    one=left+'<em>'+mid+'</em>'
    fragment=f'<{a}>{one}</{a}><{b}>{right}</{b}>'
    if a=='li':fragment='<ul>'+fragment+'</ul>'
    if a=='dt':fragment='<dl>'+fragment+'</dl>'
    if a=='figcaption':fragment=f'<figure><figcaption>{one}</figcaption></figure><figure><figcaption>{right}</figcaption></figure>'
    if a in ('br','hr'):fragment=f'{one}<{a}/>{right}'
    if a in ('td','th'):fragment='<table><tbody><tr>'+fragment+'</tr></tbody></table>'
    if case in INLINE:fragment='<p>'+fragment+'</p>'
    return fragment,left+mid+('' if case in INLINE else ' ')+right

def data(case,obj):
    keys={'left','middle','right'}
    if not isinstance(obj,dict) or set(obj)!=keys or any(not isinstance(s,str) or not re.fullmatch(r'[a-zA-Z0-9\u3400-\u9ffféàüαβ℃°]{1,15}',s) for s in obj.values()):
        raise Invalid('expected three short label fragments')
    return obj

def envelope(fragment,kind):
    if kind=='rss':return '<rss version="2.0"><channel><title>Feed</title><item><title>Body</title><description>'+html.escape(fragment)+'</description></item></channel></rss>'
    body=html.escape(fragment) if kind=='html' else '<div xmlns="http://www.w3.org/1999/xhtml">'+fragment+'</div>'
    return f'<feed xmlns="http://www.w3.org/2005/Atom"><title>Feed</title><entry><id>note</id><title>Body</title><content type="{kind}">{body}</content></entry></feed>'

def experiment(name):
    folder=I/'logs'/label(name)
    folder.mkdir(exist_ok=True)
    if git(REPO,'rev-parse','HEAD')!=REV or git(REPO,'status','--porcelain'):raise Halt('unexpected source snapshot')
    gate=I/'plans/flow-data-r10-worker'
    if (gate/'work-sha').read_text().strip()!=REV or BASE not in (gate/'plan').read_text():raise Halt('preflight required')
    if not (gate/'audit').stat().st_size:raise Halt('no audit')
    def compiler(ctx):
        tmp=folder/ctx.token
        (tmp/'src').mkdir(parents=True)
        (tmp/'Cargo.toml').write_text('[package]\nname = "cavetto-feed-observation"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\ncavetto-host-feeds = { path = '+json.dumps(str(REPO/'crates/cavetto-host-feeds'))+' }\n')
        (tmp/'src/main.rs').write_text(RS)
        (tmp/'Cargo.lock').write_bytes((REPO/'Cargo.lock').read_bytes())
        log=tmp/'build.log'
        with log.open('xb') as f:
            r=sp.run(['cargo','build','--offline','--message-format=json'],cwd=tmp,stdout=sp.PIPE,stderr=f,timeout=380)
        if r.returncode:raise Halt('offline build '+log.parent.name)
        paths=[o['executable'] for line in r.stdout.splitlines() if (o:=json.loads(line)).get('executable') and o['target']['name']=='cavetto-feed-observation']
        if len(paths)!=1:raise Halt('build product missing')
        binary=tmp/'local'
        binary.write_bytes(Path(paths[0]).read_bytes())
        binary.chmod(0o700)
        return Result({'binary':proof(binary),'source':proof(tmp/'src/main.rs'),'log':proof(log)})
    def design(ctx):
        k=ctx.spec.params['case']
        a,b=CASES[k]
        intent=('连续的词、名称或数字。left+middle+right 中间不加空格才有意义。' if k in INLINE else
          '一个完整短语和另一个独立字段。left+middle 连成第一个词，right 是第二个独立字段。')
        prompt=f"""作为 Reader 的数据用例设计者，构造一条能直观看出拼接错误的真实短例。场景 {k}，语义标签 {a} 与 {b}。{intent} 只回 {{"left":"片段1","middle":"片段2","right":"片段3"}}。三个字段都必须非空，只能中文汉字、英文字母或数字，每段不超过 12 字。不要标点、代码或标记。"""
        obj,stamp=send(ctx,REPO,prompt,name,'develop')
        return Result(dict(example=data(k,obj),**stamp))
    def exercise(ctx):
        k=ctx.spec.params['case']
        v=data(k,ctx.inputs['sample-'+k]['example'])
        fragment,expected=render(k,v)
        binary=verify(ctx.inputs['build']['binary'])
        if not binary.resolve().is_relative_to(folder.resolve()) or binary.name!='local':raise Halt('wrong test artifact')
        results={}
        for kind in ['html','xhtml','rss']:
            value=sp.check_output([binary],input=envelope(fragment,kind),text=True,timeout=7).splitlines()
            if len(value)!=2 or value[0]!=value[1]:raise Halt('different local and subscribed output')
            results[kind]=value[0]
        mismatches=[kind for kind,r in results.items() if r!=expected]
        receipt=folder/(ctx.token+'.json')
        save(receipt,dict(case=k,source=REV,fragment=fragment,expected=expected,results=results,mismatches=mismatches))
        return Result(dict(case=k,mismatches=mismatches,test=proof(receipt)))
    def collect(ctx):
        gaps={v['case']:v['mismatches'] for v in ctx.inputs.values() if v['mismatches']}
        return Result(dict(counts={'matched':len(ctx.inputs)-len(gaps),'investigate':len(gaps)},failed=[],skipped=[],candidates=gaps,verifications=len(ctx.inputs)*6))
    version=identity([Path(__file__).read_text(),REV,CASES,RS])
    actions={'compiler':Action(compiler,resources=lambda s:('cargo:mac',),version=version),
             'fixture':Action(design,True,version=version),'observe':Action(exercise,version=version),'aggregate':Action(collect,version=version)}
    pool=Flow(I/'dispatch.db',name,REV,BASE,actions,max_nodes=2*len(CASES)+2)
    specs=[Spec('build','compiler',risk=5,attempts=1)]
    for k in CASES:
        specs.append(Spec('sample-'+k,'fixture',{'case':k},risk=4))
        specs.append(Spec('observe-'+k,'observe',{'case':k},after=('build','sample-'+k),risk=4,attempts=1))
    pool.add([*specs,Spec('summary','aggregate',after=tuple('observe-'+k for k in CASES))])
    return pool

if __name__=='__main__':
    session.unlock()
    try:
        from collections import Counter
        from station import Station
        from live import connect_delivery
        from cli import publish
        s=Station()
        connect_delivery(s,experiment(sys.argv[1]),True)
        done=s.run(publish=publish)
        print({n:x['counts'] for n,x in done['batches'].items()})
        raise SystemExit(int(not done['finished']))
    except Exception as exc:
        print(type(exc).__name__)
        raise SystemExit(2)
    finally:session.close()
