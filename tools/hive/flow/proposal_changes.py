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
        references = {}
        for part in ast.walk(value):
            if isinstance(part, ast.Name):
                references[part.id] = definitions[part.id]
            elif isinstance(part, ast.Constant) and isinstance(part.value, str):
                continue
            elif not isinstance(part, (ast.Tuple, ast.Starred, ast.BinOp, ast.Add, ast.Load)):
                raise ValueError('unsupported registry expression')
        return identity([ast.dump(value), references])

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
                owners[key] = literal(topic), signature(paths)
                goals[key] = signature(goal)
        elif name == 'CALLERS':
            if not isinstance(value, ast.Dict):
                raise ValueError('expected caller groups')
            for label, excerpts in zip(value.keys, value.values):
                key = literal(label)
                if key in callers:
                    raise ValueError('duplicate caller group')
                callers[key] = signature(excerpts)
        else:
            definitions[name] = signature(value)
    if not owners or 'CALLERS' not in declared or not callers.keys() <= owners.keys():
        raise ValueError('incomplete registry')
    return owners, {key: (goal, callers.get(key)) for key, goal in goals.items()}


def changed_inputs(repo, since, revision, groups):
    """Unrecognized registries and changes to topic availability require a full pass."""
    def read(commit):
        if blob_sizes(commit, {REGISTRY})[REGISTRY] > 128 * 1024:
            raise ValueError('oversized registry')
        data = subprocess.check_output(['git', 'cat-file', 'blob', commit + ':' + REGISTRY], cwd=repo)
        source = data.decode('utf-8')
        if any(re.search(r'coding[:=]', line) for line in source.splitlines()[:2]):
            raise ValueError('explicit registry encoding')
        return inputs(source)

    try:
        previous, before = read(since)
        current, after = read(revision)
    except (KeyError, ValueError, SyntaxError, RecursionError, OSError, subprocess.CalledProcessError):
        return set(groups)
    if previous != current or not groups.keys() <= current.keys():
        return set(groups)
    return {key for key in groups if before[key] != after[key]}
