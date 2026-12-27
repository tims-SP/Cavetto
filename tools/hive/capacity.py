"""One local model-call budget across product work, queue readers and reviews."""
import contextlib, json, fcntl, time, re, os, tempfile, uuid
from pathlib import Path
ROOT = Path(__file__).resolve().parent
LIMIT = json.loads((ROOT / "capacity.json").read_text())["concurrency"]
if type(LIMIT) is not int or not 1 <= LIMIT <= 48:
    raise ValueError("Invalid worker budget")

@contextlib.contextmanager
def worker_slot():
    directory = ROOT / 'iteration' / 'locks'
    directory.mkdir(parents=True, exist_ok=True)
    while True:
        for n in range(LIMIT):
            with (directory / f'{n}.slot').open('a') as lock:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    continue
                yield n
                return
        time.sleep(.08)


class ProviderCallError(RuntimeError):
    """A worker process failed after admission."""


class ProviderPaused(RuntimeError):
    """Admission pauses do not cost an attempt. An actual timed-out job does."""
    def __init__(self, until, cause="429", *, shared=False, job_timeout=False):
        self.until = until
        self.cause = cause
        self.shared = shared
        self.job_timeout = job_timeout
        hint = time.strftime('%Y-%m-%d %H:%M:%S %Z',time.localtime(until))
        category = "HTTP 429 rate limited" if cause=="429" else "transport unavailable"
        super().__init__('Provider '+category+', retry window '+hint)

def temporary_outage(message):
    """Never retain diagnostics. Do not mislabel setup, quota, or request errors as outages."""
    if re.search(r'(?i)\b(?:400|401|402|403|404)\b|unauthoriz|forbidden|insufficient|not configured|API key|余额|额度',message):
        return False
    return bool(re.search(r'(?i)\b(?:502|503|504|520|521|522|523|524|529)\b|sending request|(?:network|connect(?:ion)?) (?:failed|error|unreachable|refused|reset|timeout)|timed out|broken pipe|socket hang up|temporary failure in name resolution|dns error|connectionerror|网络错误|连接失败|连接超时',message))


def suggested_delay(reason):
    """Extract only a provider's numeric delay. Never retain diagnostic text."""
    hint = re.search(r'(?i)\bretry-after:\s*(\d{1,7})\b', reason)
    if hint:
        return int(hint[1])
    hint = re.search(
        r'(?i)(?:resets? in|try again in|retry after)\s*'
        r'(?:(\d{1,4})\s*h(?:ours?)?\s*)?(?:(\d{1,4})\s*m(?:inutes?)?\s*)?'
        r'(?:(\d{1,6})\s*s(?:econds?)?)?',reason)
    if hint:
        return sum(int(v or 0)*n for v,n in zip(hint.groups(),(3600,60,1))) or None


class ProviderWindow:
    """One recovery probe shared across reviewing and job processes."""
    def __init__(self, directory):
        self.directory = Path(directory)
        self.record = self.directory / 'provider-window.json'

    @contextlib.contextmanager
    def _locked(self):
        self.directory.mkdir(exist_ok=True, parents=True)
        with (self.directory / 'provider.guard').open('a') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            try:
                state = json.loads(self.record.read_text())
            except FileNotFoundError:
                state = dict(epoch=0, failures=0, until=0, probe=None)
            previous = state.copy()
            yield state
            if previous != state:
                with tempfile.NamedTemporaryFile('w',dir=self.directory,delete=False) as temp:
                    json.dump(state,temp)
                os.replace(temp.name,self.record)

    def status(self):
        with self._locked() as state:
            return state.copy()

    def enter(self, now, *, login_probe=False):
        with self._locked() as state:
            # A person can verify a replacement login immediately. Only the fixed
            # connectivity check qualifies, never a job or a quota retry.
            recheck = login_probe and state.get('cause') == 'authentication' and not state['probe']
            if now < state['until'] and not recheck:
                raise ProviderPaused(state['until'],state.get('cause','429'),shared=True)
            if state['failures']:
                # Longer than the longest model process timeout. A killed
                # controller cannot strand all future runs.
                state.update(probe=uuid.uuid4().hex,until=max(state['until'],now+480))
            return (state['epoch'],state['probe'])

    def claim_meter(self,ticket,now):
        """One usage read per incident. No connection work under the lock."""
        with self._locked() as state:
            if (ticket[0]+1!=state['epoch'] or not state['failures'] or state.get('probe')
                or state.get('cause') not in ('credit','429') or state.get('until',0)<=now
                or state.get('usage_epoch')==state['epoch']):return None
            state['usage_epoch']=state['epoch']
            return state['epoch']

    def extend_meter(self,epoch,now,meters):
        """A documented subscription limit may extend a backoff, never cancel it."""
        with self._locked() as state:
            if (state['epoch']!=epoch or not state['failures'] or state.get('probe')
                or state.get('cause') not in ('credit','429') or state.get('until',0)<=now):return None
            limits={'rolling':21600,'weekly':691200,'monthly':2764800}
            valid={k:t for k,t in meters.items() if k in limits and type(t) in (float,int)
                   and now<t<=now+limits[k]}
            if not valid:return None
            meter=max(valid,key=valid.get)
            state.update(cause='429',meter=meter,reset_at=valid[meter],until=max(state['until'],valid[meter]+1))
            return state['until']

    @staticmethod
    def _backoff(state, now, suggested, cause):
        # Caller holds the window lock from the observation through the update.
        count = state['failures']
        state.pop('meter', None)
        state.pop('reset_at', None)
        delay = max(suggested or 0, min(900, 60 * (2**min(4, count))))
        state.update(epoch=state['epoch']+1, failures=count+1, probe=None,
                     until=now+delay, cause=cause)
        return state['until']

    def limited(self, ticket, now, suggested=None, *, cause='429'):
        with self._locked() as state:
            if ticket == (state['epoch'],state['probe']):
                return self._backoff(state, now, suggested, cause)
            elif suggested and ticket[0]+1==state['epoch'] and state['failures'] and not state['probe']:
                state['until'] = max(state['until'], now+suggested)
            return state['until']

    def timeout(self, ticket, now):
        # One slow request is a task failure. A cluster (or a failed probe)
        # gets one shared backoff. Never let an earlier epoch reset a new one.
        with self._locked() as state:
            if ticket != (state['epoch'],state['probe']):
                return state['until'] if state['until']>now else None
            last=state.get('timeout_at')
            recent=state.get('healthy_at')
            # A cluster of long jobs expiring among successful completions is
            # not evidence of an outage. Explicit server responses still win.
            if not ticket[1] and (last is None or now-last>30 or now<last or
                                  (recent is not None and 0<=now-recent<=15)):
                state['timeout_at']=now
                return None
            return self._backoff(state, now, None, 'network')

    def success(self, ticket, now=None):
        now=time.time() if now is None else now
        with self._locked() as state:
            if ticket != (state['epoch'],state['probe']):return
            state.update(healthy_at=now)
            state.pop('timeout_at',None)
            if ticket[1]:
                state.update(epoch=state['epoch']+1,failures=0,probe=None,until=0,recovered_at=now)
                state.pop('cause',None)
                state.pop('meter',None)
                state.pop('reset_at',None)


WINDOW = ProviderWindow(ROOT / 'iteration' / 'locks' / 'opencode-go')
