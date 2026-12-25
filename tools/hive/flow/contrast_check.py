"""Rerun trusted application tests on unchanged source and independent temporary contrasts."""
from tree_paths import checkout_root
from graph import I,identity,Halt,label
from agents import git
from delivery import regular,verify,proof
from scenarios import Scenarios
from contrasts import RULES,SUITES,src,test
from example_delta import PATHS,patch
import os,sys,subprocess as sp,json
from pathlib import Path

def compare(repo,name,revision):
    if git(repo,'rev-parse','HEAD')!=revision:raise Halt('candidate changed')
    current={p:regular(repo/p,repo) for p in PATHS}
    original={p:sp.check_output(['git','show',revision+':'+p],cwd=repo).decode() for p in PATHS}
    if current!=patch(original):raise Halt('different candidate')
    overlay={test(mod):current[test(mod)] for mod in SUITES}
    checks=Scenarios(label(name),revision,overlay=overlay)
    states=checks.pool.run()
    if set(states.values())!={'done'}:raise Halt('missing contrast controls')
    summary=checks.summary()
    original_summary=I/'logs/contrast-r6b/163d258abc144657a88c922ecad0290f-summary.json'
    benchmark=verify(dict(path=str(original_summary.relative_to(I)),sha256='27d1878ac78785c366854f68628050e9560873f379bd7019fa6c41d0204ec28c'))
    baseline=json.loads(benchmark.read_text())
    now=json.loads(verify(summary['evidence']).read_text())
    if now['revision']!=revision or now['overlay']!=identity(overlay):raise Halt('unmatched experiment')
    keys=sorted(RULES)
    if sorted(now['cases'])!=keys or sorted(baseline['cases'])!=keys:raise Halt('contrast membership changed')
    for k in keys:
        before,after=baseline['cases'][k],now['cases'][k]
        if before['source']!=after['source']:raise Halt('different UI contrast '+k)
        verify(before['evidence']);verify(after['evidence'])
    before={k for k in keys if baseline['cases'][k]['verdict']=='detected'}
    after={k for k in keys if now['cases'][k]['verdict']=='detected'}
    extra=after-before
    if not before<=after:raise Halt('lost an original detection')
    return dict(passed=summary['passed'],controls=summary['controls'],original=len(before),detected=len(after),added=sorted(extra),
        unresolved=summary['failed'],survived=summary['candidates'],evidence=[proof(benchmark),summary['evidence']])

if __name__=='__main__':
    stage=checkout_root(I)/label(sys.argv[1])
    print(json.dumps(compare(stage,sys.argv[2],git(stage,'rev-parse','HEAD')),ensure_ascii=False,indent=2))
