"""A separate, reproducible correction on top of the first rejected patch."""
from delivery import Halt,Invalid,I,replace,updated,regular,verify,proof
from ledger import snapshot
from agents import git,digest
import json,subprocess as sp
import feed_markup as prior
from feed_markup import REV,TARGET,PATHS,CHECKS,GOAL,CONTRACT,MSG,context

MORE_TEST='markup_preserves_disclosure_and_form_boundaries'
MORE=r'''    #[test]
    fn markup_preserves_disclosure_and_form_boundaries() {
        let body = "<details><summary>Que<i>stion</i></summary>Answer</details>\
                    <form><fieldset><legend>Name</legend>Ada</fieldset></form>\
                    <dialog>Next</dialog><hgroup>Tea</hgroup><search>Find</search>";
        let atom = format!("<feed><entry><content type='html'><![CDATA[{body}]]></content></entry></feed>");
        let rss = format!("<rss><channel><item><description><![CDATA[{body}]]></description></item></channel></rss>");
        let xhtml = format!(
            "<feed><entry><content type='xhtml'><div xmlns='http://www.w3.org/1999/xhtml'>{body}</div></content></entry></feed>"
        );
        for input in [atom, rss, xhtml] {
            let bytes = input.as_bytes();
            for feed in [read_local_feed(bytes), parse_foundation("local", bytes)] {
                assert_eq!(
                    feed.unwrap().stories[0].text,
                    "Question Answer Name Ada Next Tea Find"
                );
            }
        }
    }

'''
MORE_CHOICE=dict(disclosure='block',form='block',inside='preserve',reject=False)
def selected(original):
    with snapshot() as c:
        row=c.execute("SELECT result FROM job WHERE id='html-q1:candidate' AND state='done'").fetchone()
        denied=c.execute("SELECT result FROM job WHERE id='html-q1:review' AND state='blocked'").fetchone()
    if not row or not denied:raise Halt('missing first candidate')
    path=verify(json.loads(row[0])['candidate'])
    if json.loads(denied[0])['stop']!='repair request logs/flow-artifacts/html-q1/80de70ef2229493caa9781a249368ee1.json':raise Halt('missing independent feedback')
    source=prior.transform(original,prior.CHOICE)[TARGET]
    repo=I/'verified/html-q1'
    if git(repo,'rev-parse','HEAD')!=REV or regular(repo/TARGET,repo)!=source or path.read_bytes()!=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary','HEAD'],cwd=repo):raise Halt('first candidate drift')
    return replace(source,prior.FIXTURE,MORE+prior.FIXTURE)

def transform(original,decision):
    if any(decision.get(k)!=v for k,v in MORE_CHOICE.items()) or decision.get('reject') is not False:raise Invalid('block review unresolved')
    source=selected(original)
    return {TARGET:replace(source,'| "div" | "dl" | "dt" | "figcaption" | "figure" | "footer" | "h1" | "h2"','''| "details" | "dialog" | "div" | "dl" | "dt" | "fieldset" | "figcaption"
                        | "figure" | "footer" | "form" | "h1" | "h2" | "hgroup" | "legend"
                        | "search" | "summary"''')}

def trial(key):
    stage=I/'verified/html-q2'
    if git(stage,'status','--porcelain') or git(stage,'rev-parse','HEAD')!=REV:raise Halt('expected clean checkout')
    old=regular(stage/TARGET,stage)
    text=selected({TARGET:old}) if key=='red' else transform({TARGET:old},MORE_CHOICE)[TARGET]
    log=I/'logs'/('flow-disclosures-'+key+'.log')
    try:
        updated(stage/TARGET,text)
        with log.open('xb') as f:
            rc=sp.run(['cargo','test','--offline','--locked','-p','cavetto-host-feeds','--lib'],cwd=stage,stdout=f,stderr=sp.STDOUT,timeout=360).returncode
        if key=='red':
            if rc!=101:raise Halt('missing prior failure')
            print(baseline(None)['summary'])
        elif rc or '15 passed; 0 failed;' not in log.read_text():raise Halt('candidate still failing')
        else:print('ok',key)
    finally:
        if regular(stage/TARGET,stage)!=text:raise Halt('unexpected edits')
        updated(stage/TARGET,old)

def baseline(flow):
    prev=prior.baseline(flow)
    path=I/'logs/flow-disclosures-red.log'
    if not all(x in path.read_text() for x in ('QuestionAnswer','Question Answer',MORE_TEST+' ... FAILED','14 passed; 1 failed;')):raise Halt('missing counterexample')
    return dict(summary=prev['summary']+' 首轮候选独立复核要求补折叠标题及表单块。追加回归在该补丁上实际得到 QuestionAnswer，预期 Question Answer。',first=prev,red=proof(path),fixture=digest(MORE.encode()))

def proposal(flow,prev):
    return prev['summary']+'\n'+prior.PROJECTION+'\n'+MORE+'''
原候选的行内词与既有块分隔已在 175 次对读中核实。根据反例决定是否给折叠标题、对话框与表单块补充边界，并保留标点和内部文字。仅返回 {"disclosure":"block 或 inline","form":"block 或 inline","inside":"preserve 或 split","reject":false,"reason":"取舍"}。有阻塞才将 reject 设为 true。'''

def check(flow,ctx):
    result=prior.check(flow,ctx)
    if ctx.name!='compare':
        if MORE_TEST+' ... ok' not in verify(result['evidence'][0]).read_text():raise Halt('missing disclosure assertion')
        result['summary']['regression']=[*prior.TESTS,MORE_TEST]
    return result
