"""Independent second delivery after the first review identified a UI-thread join."""
from registration_recipe import (REV,ANCHOR,PATHS,CREATES,PREVIOUS,AUTO_PREPARE,M,MOUNT,R,GOAL,MSG,CHECKS,context,
                                 Invalid,run,I,Halt,proof,digest)
from release_tail import change,with_test,FULL,green,broken
import registration_recipe as previous
import json

CONTRACT=previous.CONTRACT+' 工作区释放时也不得同步等待重试。后台只持有当前启动私有通道副本与最新一对数据，独立收尾。进程提前消失仍可能收不到登记，不承诺必达。'
REVIEW='logs/flow-artifacts/registration-q1/bb69d523434a4448b9fd8a051b39a2f4.json'
def baseline(flow):
    base=previous.baseline(flow)
    response=I/REVIEW
    if (digest(response.read_bytes())!='46c0a46ddd1cb3e932f7ac43dededf78907de7099b707dce18a6da67a1a41053'
        or json.loads(response.read_text()).get('verdict')!='repair'):raise Halt('unexpected earlier review')
    bad=I/'logs/registration-disposal-red-b-linux.log'
    good=I/'logs/registration-disposal-green-linux.log'
    broken(bad)
    result=green(good)
    for f,data in ((bad,with_test(flow.original)),(good,change(flow.original))):
        text=f.read_text()
        if not text.startswith('pinned-source='+ANCHOR+'\n') or any(digest(v.encode())+'  '+k+'\n' not in text for k,v in data.items()):
            raise Halt('disposal probe mismatch')
    return dict(summary=base['summary']+' 首次独立复核指出释放观察回调会 join。新增真实满队列对照，在释放后才允许读取，旧候选在预期位置失败。去掉同步等待后通过。'+str(result),
                evidence=base['evidence']+list(map(proof,[response,bad,good])))
def proposal(flow,prior):
    original=previous.proposal(flow,prior)
    return original.replace('{"normal":','{"drop":"detach_bounded 或 join","normal":')
def transform(original,obj):
    if type(obj)!=dict or obj.get('drop')!='detach_bounded':raise Invalid('disposal cannot wait on retries')
    previous.transform(original,{k:v for k,v in obj.items() if k!='drop'})
    return change(original)
def check(flow,ctx):
    if ctx.name=='linux':
        log=flow.folder/(ctx.token+'-registration.log')
        run(flow.stage,log,'registration',revision=flow.revision,allowed=(*PATHS,*CREATES),script=FULL)
        return dict(passed=True,summary=dict(green(log),platform='Linux, Xvfb and signed desktop Save',
             controls='receiver resumes after observer destruction, full queue, bounded expiry, supersession',
             limits=['abrupt process loss before send','macOS queue saturation']),evidence=[proof(log)])
    data=previous.check(flow,ctx)
    body=(flow.stage/R).read_text().split('#[cfg(test)]')[0]
    if 'impl Drop for Registration' in body or '.join(' in body:raise Halt('blocking disposal')
    data['summary']['disposal']='no join on the host path'
    return data
