"""Turn-scoped OpenCode credential for the read-only dsh-agent launcher.

Only this process and its read-only worker get the credential. The launcher reads
an anonymous pipe through its usual profile path in an isolated, ephemeral HOME.
No project, user or system profile is read, created or replaced with the key.
"""
import contextlib,json,os,re,sys,tempfile,termios,resource
from pathlib import Path

MODEL='deepseek-v4.1-flash'
PROVIDER='dsh-agent / OpenCode Go'
BASE='https://opencode.ai/inference/go/openai/v1'
_key=None

def unlock():
    global _key
    if _key is not None:raise RuntimeError('session already active')
    if not sys.stdin.isatty():raise RuntimeError('private terminal required')
    resource.setrlimit(resource.RLIMIT_CORE,(0,0))
    fd=sys.stdin.fileno()
    previous=termios.tcgetattr(fd)
    mode=termios.tcgetattr(fd)
    mode[3]&=~(termios.ECHO|termios.ECHONL)
    termios.tcsetattr(fd,termios.TCSAFLUSH,mode)
    try:
        print('OpenCode temporary session ready for private input',flush=True)
        value=sys.stdin.readline(256).strip()
        if not re.fullmatch(r'oc_sk_[A-Za-z0-9_-]{24,210}',value):
            raise RuntimeError('invalid session input')
        _key=value
    finally:termios.tcsetattr(fd,termios.TCSAFLUSH,previous)

def locked():
    return _key is None

def close():
    global _key
    _key=None

@contextlib.contextmanager
def profile(agent,wd):
    if locked():raise RuntimeError('session unavailable')
    home=Path.home()
    if Path(agent)!=home/'.local/bin/dsh-agent':raise RuntimeError('invalid agent')
    with tempfile.TemporaryDirectory(prefix='cavetto-open-') as path:
        root=Path(path)
        cfg=root/'.config/dsh-agent'
        cfg.mkdir(parents=True,mode=0o700)
        for child in ('.local/bin/dsh','.local/share/dsh-runtime'):
            file=root/child
            file.parent.mkdir(parents=True,exist_ok=True)
            file.symlink_to(home/child)
        desc,writer=os.pipe()
        try:
            try:
                payload=json.dumps(dict(url=BASE,model=MODEL,key=_key)).encode()
                if os.write(writer,payload)!=len(payload):raise RuntimeError('profile transfer failed')
            finally:os.close(writer)
            (cfg/'minimax.json').symlink_to('/dev/fd/'+str(desc))
            env={k:os.environ[k] for k in ('PATH','LANG','LC_ALL','LC_CTYPE','TERM','TZ','TMPDIR') if k in os.environ}
            env.update(HOME=str(root),DSH_HOME=str(root/'.dsh'),DSH_PERMISSION_MODE='read-only')
            yield dict(env=env,pass_fds=(desc,))
        finally:os.close(desc)

def call(run,wd,agent,timeout,stdin):
    if locked():return 78,'','OpenCode session not configured'
    if _key in stdin:raise ValueError('credential in prompt')
    with profile(agent,wd) as kwargs:
        rc,out,err=run(wd,[str(agent)],timeout=timeout,stdin=stdin,**kwargs)
    if _key in out or _key in err:return 77,'','credential redaction'
    return rc,out,err

def failure(rc,err):
    """Never surface provider bodies, headers, diagnostics or prompts."""
    if rc==78:return 'session'
    if rc==77:return 'redaction'
    if re.search(r'(?i)\bHTTP(?:/\d(?:\.\d)?)?[\s:]+429\b',err):return '429'
    for category,pattern in (
        ('privacy',r'privacy settings|region.*not allowed|data controls|region restrictions'),
        ('entitlement',r'EntitlementError|subscription required'),
        ('authentication',r'\b401\b|unauthoriz|invalid api.key'),
        ('credit',r'\b402\b|balance|insufficient (?:funds|credit)|billing|payment required'),
        ('forbidden',r'\b403\b|forbidden'),
        ('model',r'\b404\b|model not found|unknown model|model.*unavailable'),
        ('429',r'\b429\b|rate.limit'),
        ('network',r'connection|fetch failed|ECONN|timeout|network error|ENOTFOUND|TLS|socket|timed out'),
        ('bad-input',r'\b400\b|bad request'),
        ('runtime',r'No such file|not found|Permission denied|Traceback|ENOENT|ModuleNotFound'),
        ('upstream',r'\b50[0234]\b|server error'),
    ):
        if re.search(pattern,err,re.I):return category
    return 'unknown'

def quota_deadlines(response,now):
    """Return only validated future UTC deadlines from the official Go usage meters."""
    from datetime import datetime
    if not isinstance(response,dict) or not isinstance(response.get('usage'),dict):return {}
    deadlines={}
    for meter,maximum in (('rolling',6*3600),('weekly',8*86400),('monthly',32*86400)):
        row=response['usage'].get(meter)
        if not isinstance(row,dict) or row.get('status')!='rate-limited':continue
        raw=row.get('resetsAt')
        if not isinstance(raw,str) or len(raw)>40:continue
        try:
            when=datetime.fromisoformat(raw.replace('Z','+00:00'))
            if when.tzinfo is None:continue
            expires=when.timestamp()
        except (ValueError,OverflowError,OSError):continue
        if now<expires<=now+maximum:deadlines[meter]=expires
    return deadlines

def go_usage():
    """Read only the authorized Go route without disclosing response details."""
    if locked():return None
    import http.client,ssl
    conn=http.client.HTTPSConnection('opencode.ai',443,context=ssl.create_default_context(),timeout=15)
    try:
        conn.request('GET','/inference/go/v1/usage',headers={'Authorization':'Bearer '+_key})
        response=conn.getresponse()
        payload=response.read(32768)
        if response.status!=200:return None
        data=json.loads(payload)
        import time
        return quota_deadlines(data,time.time()) if isinstance(data,dict) and isinstance(data.get('usage'),dict) else None
    except Exception:return None
    finally:conn.close()

def check_go():
    import datetime as dt
    limits=go_usage()
    if limits is None:
        print('OpenCode Go status unavailable')
        return
    print('OpenCode Go restricted meters UTC', {key:dt.datetime.fromtimestamp(value,dt.timezone.utc).isoformat()
            for key,value in limits.items()})

def suspend(window,ticket,cause,retry_after=None):
    """Respect explicit backoff and known subscription resets across all workers."""
    import time
    if cause not in ('credit','429'):raise ValueError('unexpected limit')
    now=time.time()
    until=window.limited(ticket,now,retry_after,cause=cause)
    epoch=window.claim_meter(ticket,now)
    if epoch is not None:
        try:meters=go_usage()
        except Exception:meters=None
        expiry=window.extend_meter(epoch,time.time(),meters or {})
        if expiry is not None:return expiry
        if cause=='credit':
            return window.limited(ticket,time.time(),900,cause=cause)
    return until

def probe():
    import subprocess as sp
    sys.path.insert(0,str(Path(__file__).resolve().parent/'phase1'))
    from engine import run
    from tasks import AGENT
    import capacity
    unlock()
    try:
        if sys.argv[1:]==['go-status']:return check_go()
        with capacity.worker_slot():
            rc,out,err=call(run,Path.cwd(),AGENT,85,'只读连接测试。不要使用任何工具或读取文件。仅回复 {"ready":true}。\n')
        try:valid=json.loads(out.strip().removeprefix('```json').removesuffix('```').strip())=={'ready':True}
        except (ValueError,TypeError):valid=False
        print('OpenCode',MODEL,'connected' if rc==0 and valid else failure(rc,err) if rc else 'invalid shape',flush=True)
        raise SystemExit(0 if rc==0 and valid else 1)
    except sp.TimeoutExpired:raise SystemExit('timeout')
    finally:close()

if __name__=='__main__':probe()
