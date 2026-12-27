"""Offline entry points. Never authenticate, fetch packages or start a background worker."""
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from graph import Action, Flow, Result, Spec, I
from tree_paths import checkout_root, ensure_root
from capacity import LIMIT, ProviderWindow

ROOT = I.parent.parent.parent
BASE = (I / 'current-sha').read_text().strip()


def demo():
    """Run a split, dependency join and restart against a disposable real SQLite queue."""
    events = []
    def split(ctx):
        events.append(ctx.name)
        return Result({}, children=[Spec('build', 'local'), Spec('verify', 'local', after=('build',))])
    def record(ctx):
        events.append(ctx.name)
        return Result({'step': ctx.name})
    actions = {'split': Action(split, children=('local',)), 'local': Action(record)}
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)
        def queue():
            return Flow(path / 'queue.db', 'demo', 'a'*40, 'b'*40, actions,
                        parallel=min(2, LIMIT), window=ProviderWindow(path))
        flow = queue()
        flow.add([Spec('work','split'), Spec('review','local', after=('work',))])
        first = flow.run()
        before = events.copy()
        second = queue().run()
        if (before != ['work','work/build','work/verify','review'] or events != before
                or first != second or set(second.values()) != {'done'}):
            raise RuntimeError((first, second, events))
        print(' → '.join(events))
        print('PASS · 4 nodes complete · 0 replayed after reopening · no model calls')


def product():
    if not (ROOT / 'docs/product/catalog.json').is_file():
        sys.exit('Run this from the complete Cavetto working tree.')
    def git(*args):
        return subprocess.check_output(['git', *args], cwd=ROOT, text=True).strip()
    head = git('rev-parse','HEAD')
    if git('rev-parse','--show-toplevel') != str(ROOT):
        sys.exit('Unexpected Git root')
    return head


def initialize():
    from station import Registry
    from ledger import DB, catalog
    head = product()
    tasks = catalog(ROOT, head)
    ensure_root(I)
    for folder in ('logs','plans','locks','review','inputs','checkpoints'):
        (I/folder).mkdir(mode=0o700,exist_ok=True)
    Registry(DB)
    # A reserved empty run initializes the schema, and never claims jobs.
    Flow(DB, 'hive-init', BASE, BASE, {})
    print(f'Initialized {DB} · {len(tasks)} catalog items · existing queue retained')


def doctor():
    head=product()
    print(f'Python {sys.version.split()[0]} · {LIMIT} slots · HEAD {head}')
    print('Private worktrees:', checkout_root(I))
    print('Queue:', 'ready' if (I/'dispatch.db').is_file() else 'run ./hive init')
    for tool in ('git','node','npm','cargo','docker'):
        print(tool, 'found' if shutil.which(tool) else 'missing')
    from model_session import name, provider
    print('Provider:', provider.PROVIDER, provider.MODEL)
    if name == 'codex':
        print('codex', 'found' if shutil.which('codex') else 'missing')
    else:
        for path in ('.local/bin/dsh-agent','.local/bin/dsh','.local/share/dsh-runtime'):
            print(path, 'found' if (Path.home()/path).exists() else 'missing')
    check=subprocess.run(['git','merge-base','--is-ancestor',BASE,head],cwd=ROOT, capture_output=True)
    print('Base', BASE, 'available' if not check.returncode else 'missing or unrelated, check full history')
    print('No network, model, container or credential checks performed.')


if __name__ == '__main__':
    {'demo':demo, 'doctor':doctor, 'init':initialize}[sys.argv[1]]()
