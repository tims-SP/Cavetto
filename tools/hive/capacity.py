"""One local model-call budget across product work, queue readers and reviews."""
import contextlib, json, fcntl, time, re, os, tempfile, uuid
from pathlib import Path
from contextvars import ContextVar
ROOT = Path(__file__).resolve().parent
settings = json.loads((ROOT / "capacity.json").read_text())
LIMIT = settings["concurrency"]
ADAPTIVE_MAX = settings.get("adaptive_max", LIMIT)
if type(LIMIT) is not int or LIMIT < 1 or (
        ADAPTIVE_MAX != "auto" and (type(ADAPTIVE_MAX) is not int or ADAPTIVE_MAX < LIMIT)):
    raise ValueError("Invalid worker budget")


def executor_size():
    """One descriptor per live slot at a minimum. The pool creates threads lazily."""
    if ADAPTIVE_MAX != "auto":
        return ADAPTIVE_MAX
    return max(LIMIT, os.sysconf("SC_OPEN_MAX"))


INTERVAL = 3
TTL = 4 * INTERVAL


def install_votes(c):
    c.execute("""CREATE TABLE IF NOT EXISTS flow_capacity(
                 owner TEXT PRIMARY KEY, target INTEGER NOT NULL, expires REAL NOT NULL)""")
    c.execute("""CREATE TRIGGER IF NOT EXISTS release_model_limit AFTER DELETE ON flow_capacity
                 BEGIN DELETE FROM flow_model_limit WHERE owner=OLD.owner; END""")


def remote_limit(window,now,limit=LIMIT):
    if window['until']>now:return 0
    if window.get('failures'):return min(1,limit)
    # Following a rate-limit probe, avoid instantly repeating the same burst.
    recovered=window.get('recovered_at')
    if not recovered or now<recovered:return limit
    return min(limit,5+5*int((now-recovered)//8))


def current(c, now):
    """Ignore abandoned controllers. Use the most conservative live target."""
    if not c.execute("SELECT 1 FROM sqlite_master WHERE name='flow_capacity' AND type='table'").fetchone():
        return LIMIT
    row = c.execute("SELECT min(target) FROM flow_capacity WHERE expires>? AND expires<=?",
                    (now, now + TTL)).fetchone()
    target = row[0]
    return target if type(target) is int and 0 <= target <= executor_size() else LIMIT


def model_limit(c, now, total):
    """Only a live total vote can constrain its model subset."""
    if not c.execute("SELECT 1 FROM flow_model_limit LIMIT 1").fetchone():
        return total
    row = c.execute("""SELECT min(m.slots) FROM flow_model_limit m JOIN flow_capacity v USING(owner)
                       WHERE v.expires>? AND v.expires<=?""", (now, now + TTL)).fetchone()
    return total if row[0] is None else min(total, row[0])


# An allowance belongs to one admitted call, never an entire process.
_allowance = ContextVar("hive_model_allowance", default=LIMIT)
_validate = ContextVar("hive_lease_check", default=None)


@contextlib.contextmanager
def model_allowance(limit, check=None):
    if type(limit) is not int or not 1 <= limit <= executor_size():
        raise ValueError("Invalid model allowance")
    token = _allowance.set(limit)
    guard = _validate.set(check)
    try:
        yield
    finally:
        _validate.reset(guard)
        _allowance.reset(token)


def _claim_slot(directory, limit):
    """Count every still-held lock, even above the new limit, without scanning to a cap."""
    with (directory / 'admission.lock').open('a') as gate:
        fcntl.flock(gate, fcntl.LOCK_EX)
        held = set()
        for path in directory.iterdir():
            if not re.fullmatch(r'(?:0|[1-9][0-9]*)\.slot', path.name):
                continue
            with path.open('a') as probe:
                try:
                    fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    held.add(int(path.stem))
                    if len(held) >= limit:
                        return None
        free = 0
        while free in held:
            free += 1
        lock = (directory / f'{free}.slot').open('a')
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            lock.close()
            return None
        return free, lock


@contextlib.contextmanager
def worker_slot():
    directory = ROOT / 'iteration' / 'locks'
    directory.mkdir(parents=True, exist_ok=True)
    check = _validate.get()
    recheck = time.monotonic() + 1
    while True:
        claim = _claim_slot(directory, _allowance.get())
        if claim is not None:
            n, lock = claim
            with lock:
                if check is not None:
                    check()
                yield n
            return
        if check is not None and time.monotonic() >= recheck:
            check()
            recheck = time.monotonic() + 1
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
