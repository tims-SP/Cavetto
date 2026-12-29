"""Compare implementation inputs in two pinned registries without importing the older one."""
import ast
import re
import subprocess

from graph import identity
from proposals import blob_sizes


REGISTRY = 'tools/hive/flow/proposal_scopes.py'


def literal(node):
    if isinstance(node, ast.Constant) and isinstance(node.value, str) and node.value:
        return node.value
    raise ValueError('expected a literal registry name')


def inputs(source):
    """Fingerprint references transitively without evaluating or expanding tuple aliases."""
    definitions, owners, goals, callers = {}, {}, {}, {}
    declared = set()

    def signature(value):
        # Reuse shapes and digests by reference. Even nested aliases and spreads
        # never expand into a historical value or a new executable expression.
        if isinstance(value, ast.Name):
            return definitions[value.id]
        if isinstance(value, ast.Constant) and isinstance(value.value, str):
            return str, identity(value.value)
        if isinstance(value, ast.BinOp) and isinstance(value.op, ast.Add):
            return str, identity(['+', text(value.left), text(value.right)])
        if not isinstance(value, ast.Tuple):
            raise ValueError('unsupported registry expression')
        kinds, digests = [], []
        for item in value.elts:
            if isinstance(item, ast.Starred):
                kind, digest = '*', identity(['*', excerpts(item.value)])
            else:
                kind, digest = signature(item)
            kinds.append(kind)
            digests.append(digest)
        return tuple(kinds), identity(digests)

    def text(value):
        kind, digest = signature(value)
        if kind is not str:
            raise ValueError('expected registry text')
        return digest

    def excerpts(value):
        kind, digest = signature(value)
        pair = (str, str)
        if not isinstance(kind, tuple) or any(item not in (pair, (str, pair), '*') for item in kind):
            raise ValueError('invalid caller excerpts')
        return digest

    for index, statement in enumerate(ast.parse(source).body):
        if not index and isinstance(statement, ast.Expr):
            literal(statement.value)
            continue
        if not isinstance(statement, ast.Assign) or len(statement.targets) != 1:
            raise ValueError('expected a registry assignment')
        target, value = statement.targets[0], statement.value
        if not isinstance(target, ast.Name) or not re.fullmatch('[A-Z][A-Z_0-9]*', target.id):
            raise ValueError('invalid registry assignment')
        name = target.id
        if name in declared:
            raise ValueError('duplicate registry assignment')
        declared.add(name)
        if name == 'IMPLEMENTATION':
            if not isinstance(value, ast.Tuple):
                raise ValueError('expected implementation groups')
            for row in value.elts:
                if not isinstance(row, ast.Tuple) or len(row.elts) != 4:
                    raise ValueError('invalid implementation row')
                topic, label, goal, paths = row.elts
                key = literal(label)
                if key in owners:
                    raise ValueError('duplicate implementation group')
                shape, digest = signature(paths)
                if not isinstance(shape, tuple) or not shape or any(item is not str for item in shape):
                    raise ValueError('invalid implementation paths')
                owners[key] = literal(topic), digest
                goals[key] = text(goal)
        elif name == 'CALLERS':
            if not isinstance(value, ast.Dict):
                raise ValueError('expected caller groups')
            for label, entries in zip(value.keys, value.values):
                key = literal(label)
                if key in callers:
                    raise ValueError('duplicate caller group')
                callers[key] = excerpts(entries)
        else:
            definitions[name] = signature(value)
    if not owners or 'CALLERS' not in declared or not callers.keys() <= owners.keys():
        raise ValueError('incomplete registry')
    return owners, {key: (goal, callers.get(key)) for key, goal in goals.items()}


def changed_inputs(repo, since, revision, groups, *, visited=False, parse_registry=None):
    """Compare registered inputs and account for changes in topic availability."""
    def read(commit):
        if blob_sizes(commit, {REGISTRY})[REGISTRY] > 128 * 1024:
            raise ValueError('oversized registry')
        data = subprocess.check_output(['git', 'cat-file', 'blob', commit + ':' + REGISTRY], cwd=repo)
        source = data.decode('utf-8')
        if any(re.search(r'coding[:=]', line) for line in source.splitlines()[:2]):
            raise ValueError('explicit registry encoding')
        return (inputs if parse_registry is None else parse_registry)(source)

    try:
        previous, before = read(since)
        current, after = read(revision)
    except (KeyError, ValueError, SyntaxError, RecursionError, OSError, subprocess.CalledProcessError):
        return set(groups)
    if any(key not in current or current[key][0] != group[0] for key, group in groups.items()):
        return set(groups)
    # A reply for this group and task establishes its prior availability.
    # Changing a sibling's owner alone cannot invalidate that visit.
    if visited:
        return {key for key in groups if previous.get(key) != current[key] or before.get(key) != after[key]}
    # Source size and missing files block a whole topic. Moving a group or
    # changing its files can unblock its old siblings as well as its new ones.
    affected = set()
    for key in previous.keys() | current.keys():
        if previous.get(key) != current.get(key):
            for registry in (previous, current):
                if key in registry:
                    affected.add(registry[key][0])
    return {key for key in groups if current[key][0] in affected or before.get(key) != after[key]}
