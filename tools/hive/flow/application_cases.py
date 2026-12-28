"""Application-side compiled tests and constrained additional regression proposals."""
from matrix import I, SLOTS, Pool, Job, git, task, digest, save, Invalid
import json, re, os, subprocess as sp
from pathlib import Path
APP_TESTS = """board-document board-files-selection board-files-share-receiver board-list-compiled board-list
book-search books-export clipboard files-cache files-picker-identity files-remote-save mounted-files
reader-body-selection reader-busy reader-find-focus reader-find-state reader-online-subscriptions
reader-opml-history reader-progress reader-read-save-source reader-subscription-cache reader-subscriptions
reader-viewport video-subtitle-selection web-books-import-formats""".split()

def app_source(case):
    if case not in APP_TESTS: raise ValueError("unregistered case")
    return "tests/ts/run-"+case+".ts"

def app_test(repo, case, log):
    with SLOTS, log.open('xb') as out:
        code=sp.run(['node','tools/run-ts.mjs',app_source(case)],cwd=repo,env=dict(os.environ,npm_lifecycle_event='test:ts'),stdout=out,stderr=sp.STDOUT,timeout=130).returncode
    return dict(case=case,sha256=digest(log.read_bytes()),exit=code,ok=code==0)

def application_cases():
    repo=I/'verified/source-guide'
    sha=git(repo,'rev-parse','HEAD')
    if sha!='dbbc0a35eabc4c61500ac69af2cf3ce30b184363' or git(repo,'status','--porcelain'):
        raise ValueError("changed checkout")
    if not all((repo/'dist'/(k+'.debug.js')).exists() for k in ('feed-reader','books','staging-board')):
        raise ValueError("build debug apps")
    tag='flowapps'
    folder=I/'logs'/tag
    folder.mkdir(exist_ok=True)
    def specs(case):
        name=tag+'-'+case
        def run(n):
            result=app_test(repo,case,folder/(case+'.log'))
            result.update(sha=sha,file=app_source(case))
            save(folder/(case+'.json'),result)
            print(case,result["exit"],flush=True)
            return result
        def propose(n):
            report=(folder/(case+'.json')).read_text()
            lines=(repo/app_source(case)).read_text().splitlines()
            info='\n'.join(f'{k+1} {v[:220]}' for k,v in enumerate(lines) if (k<15 or k>=len(lines)-70 or "function " in v))[-8800:]
            title=name+'-probe-'+str(n)
            reply=task(title,'develop','结合实际测试摘要，给出最有用户价值且可独立验证的一个增量。行号和原文必须来自材料。若现有覆盖充分，不要杜撰缺陷。只能给出追加断言或设计建议，保留现有断言和验收。禁止命令、外部访问或更改文件。输出 {"line":正整数,"quote":"原文子串","status":"covered|test|unknown","behavior":"已证实的能力","next":"未验收的增量","test":"可附加的简短TS断言或更适合的实际宿主验收"}，最多330汉字。',report+'\n'+info,repo,sha)
            if not reply: raise Invalid("missing proposal")
            return dict(response=title+'.json',sha=sha)
        return [Job(name,'application',run,attempts=1,version=sha),Job(name+'-plan','develop',propose,remote=True,after=(name,),priority=2,version=sha)]
    print(Pool(I/'dispatch.db',[j for key in APP_TESTS for j in specs(key)]).run())
if __name__=='__main__': application_cases()
