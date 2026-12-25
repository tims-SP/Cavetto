"""Retire installations created by our private npm ci jobs. Keep even rejected source trees intact."""
from tree_paths import checkout_root
import re,subprocess as sp,shutil,json,sys
from graph import I,Halt,label
from ledger import snapshot
from workshop import exclusive
from agents import git
SESSION=frozenset('books-q1 books-q2 books-q3 books-sim books-trial bridge-q1 kit-4f49 palette-q1 palette-trial preview-q1 preview-q2 preview-q3 reader-q1 catalog-q1 html-q2 settings-q1 response-q1'.split())

SESSION=SESSION.union(('redux-q1','resize-q1','feed-q1','html-q1','exports-q1','blur-q1','intent-q1','intent-q2'))
SESSION=SESSION.union(('receipt-q1','receipt-q2','attachment-q1'))
SESSION=SESSION.union(('attachment-q2','project-q1','registration-lab','reader-session-lab'))
SESSION=SESSION.union(('feed-text-lab','feed-stream-lab','save-routes-lab'))
SHARED={'exports-q1':'exports-q2','intent-q2':'intent-q3','receipt-q1':'receipt-q2','receipt-q2':'receipt-q2'}
SHARED['attachment-q2']='attachment-q2'
SHARED['project-q1']='project-q1'

def retire(name):
    if label(name) not in SESSION:raise Halt('unregistered cache')
    with exclusive('definition-'+name),exclusive('checkout-'+name):
        path=checkout_root(I)/name
        if path.resolve()!=path or not (path/'.git').is_file():raise Halt('unexpected checkout')
        cache=path/'node_modules'
        if not cache.exists():return
        with snapshot() as c:
            if name in SHARED and not c.execute("""SELECT 1 FROM flow_node n JOIN job j USING(id)
                       WHERE n.run=? AND j.role='handoff' AND j.state='done'""",(SHARED[name],)).fetchone():
                raise Halt('recheck in progress')
            if c.execute("""SELECT 1 FROM flow_node n JOIN job j USING(id)
                WHERE n.run=? AND j.state IN ('running','ready','waiting')""",(name,)).fetchone():raise Halt('active work')
        revision=(I/'plans'/(name+'-worker')/'work-sha').read_text().strip()
        if git(path,'rev-parse','HEAD')!=revision or not sp.run(['git','symbolic-ref','-q','HEAD'],cwd=path,capture_output=True).returncode:
            raise Halt('checkout changed')
        lock=cache/'.package-lock.json'
        source=path/'package-lock.json'
        log=I/'logs'/(name+'-npm.log')
        if name=='registration-lab' and (I/'logs/registration-lab-restored-npm.log').is_file():
            log=I/'logs/registration-lab-restored-npm.log'
        if (cache.resolve()!=cache or lock.resolve()!=lock or not lock.is_file() or log.resolve()!=log
            or abs(log.stat().st_mtime-lock.stat().st_mtime)>1 or not re.search(r'(?m)^added \d+ packages in ',log.read_text())
            or git(path,'diff','--name-only','HEAD','--','package*.json') or git(path,'ls-files','--','node_modules')):
            raise Halt('unknown installation')
        sp.run(['git','check-ignore','-q','node_modules'],cwd=path,check=True)
        data=json.loads(source.read_text())['packages']
        for key,info in json.loads(lock.read_text())['packages'].items():
            if key not in data or data[key].get('version')!=info.get('version'):raise Halt('dependency mismatch')
        shutil.rmtree(cache)
        print(name,revision,'npm ci',flush=True)
if __name__=='__main__':
    for name in sys.argv[1:]:retire(name)
