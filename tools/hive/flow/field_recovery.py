"""Recreate disposable outputs for unfinished fields, without replaying jobs."""
import json
import re
import subprocess as sp
import time
import uuid
from contextlib import contextmanager

from certify import check_tree
from delivery import verify
from graph import Halt
from ledger import snapshot


def receipts(field):
    pool = field.pool
    with snapshot(pool.db) as c:
        run = pool._run(c)
        if (run['revision'], run['base']) != (field.rev, pool.base) or run['state'] not in ('open', 'paused'):
            raise Halt('changed field revision')
        rows = c.execute("""SELECT id,role,state,result FROM job JOIN flow_node USING(id)
                            WHERE run=?""", (pool.run_id,)).fetchall()
    pending = {r['id'] for r in rows if r['role'] == 'measure' and r['state'] == 'ready'}
    if not any(pool.prefix + key in pending and kind in ('node', 'script')
               for key, (_, kind, _) in field.files.items()):
        return None
    def checked(ref):
        if not isinstance(ref, dict) or set(ref) != {'path', 'sha256'}:
            raise Halt('incomplete field evidence')
        path = verify(ref)
        if path.parent != field.folder or path.resolve() != path:
            raise Halt('foreign field evidence')
        return path

    build = None
    for row in rows:
        if row['state'] not in ('done', 'waiting'):
            continue
        data = json.loads(row['result'] or '{}')
        if not isinstance(data, dict):
            raise Halt('incomplete field evidence')
        if row['id'] == pool.prefix + 'build' and row['role'] == 'bundle':
            build = data
            continue
        checked(data.get('evidence'))
        for ref in data.get('extra', []):
            checked(ref)
        if row['role'] == 'measure' and row['id'] != pool.prefix + str(data.get('case')):
            raise Halt('wrong field case receipt')
    if (not build or build.get('source') != field.rev or
            not isinstance(build.get('evidence'), list) or len(build['evidence']) != 2):
        raise Halt('wrong field build receipt')
    # These are the pinned esbuild logs from Field.bundle, in profile order.
    targets = {}
    token = None
    for profile, ref in zip(('release', 'debug'), build['evidence']):
        path = checked(ref)
        stem, sep, tail = path.name.rpartition('-')
        if not sep or tail != profile + '.log' or (token is not None and stem != token):
            raise Halt('wrong field build profile')
        token = stem
        suffix = '.debug.js' if profile == 'debug' else '.js'
        names = re.findall(r'(?m)^\s*dist/([A-Za-z0-9_-]+)' + re.escape(suffix) + r'\s', path.read_text())
        targets[profile] = set(names)
    if (targets['release'] != targets['debug'] or
            not {'solid', 'settings-solid', 'staging-board'} <= targets['debug']):
        raise Halt('incomplete field build inventory')
    return targets


def missing(repo, targets):
    def absent(path):
        if path.resolve() != path or (path.exists() and not path.is_file()):
            raise Halt('unexpected generated file')
        return not path.is_file() or not path.stat().st_size

    result = {}
    for profile, names in targets.items():
        suffix = '.debug.js' if profile == 'debug' else '.js'
        parts = ('', '.manifest.json', '.map') if profile == 'debug' else ('', '.manifest.json')
        # Check all related paths even if the first file is missing. The builder
        # writes the manifest and source map alongside the JavaScript.
        result[profile] = {name for name in names
                           if any([absent(repo / 'dist' / (name + suffix + part)) for part in parts])}
    return result


@contextmanager
def hold_ready(pool):
    """Fence other attached dispatchers without holding SQLite during a build."""
    # A killed controller must not leave a permanent barrier. Preserve earlier
    # backoff values and never undo an independent pause or later rescheduling.
    until = time.time() + (pool.actions['bundle'].timeout or 510) + 30
    with pool.transaction() as c:
        rows = c.execute("""SELECT id,state,due FROM flow_node JOIN job USING(id)
                            WHERE run=?""", (pool.run_id,)).fetchall()
        if pool._run(c)['state'] == 'stale' or any(r['state'] == 'running' for r in rows):
            raise Halt('cannot restore an active or superseded field')
        held = [(r['due'], r['id']) for r in rows if r['state'] == 'ready' and r['due'] < until]
        c.executemany('UPDATE flow_node SET due=? WHERE id=?', [(until, key) for _, key in held])
    try:
        yield until
    finally:
        with pool.transaction() as c:
            c.executemany('UPDATE flow_node SET due=? WHERE id=? AND due=?',
                          [(due, key, until) for due, key in held])


def recover_bundle(field):
    """Caller holds the definition lock. Never replace a persisted result or log."""
    targets = receipts(field)
    if not targets:
        return
    needed = missing(field.repo, targets)
    if not any(needed.values()):
        return
    with hold_ready(field.pool) as until:
        check_tree(field.repo, field.rev)
        with (field.folder / ('restore-' + uuid.uuid4().hex + '.log')).open('xb') as log:
            for profile, names in needed.items():
                args = ['--all'] if names == targets[profile] else ['--target=' + n for n in sorted(names)]
                for option in args:
                    remaining = until - time.time() - 20
                    if remaining <= 0:
                        raise Halt('field recovery timeout')
                    cmd = ['node', 'tools/build.mjs', option, '--profile=' + profile]
                    sp.run(cmd, cwd=field.repo, stdout=log, stderr=sp.STDOUT,
                           timeout=min(215, remaining), check=True)
        check_tree(field.repo, field.rev)
        if receipts(field) != targets or any(missing(field.repo, targets).values()):
            raise Halt('incomplete field recovery')
