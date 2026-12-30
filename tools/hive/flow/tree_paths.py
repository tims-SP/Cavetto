"""One private, durable checkout area per Cavetto working tree.

Leave notes, queue state and proofs in iteration. A second repository underneath
the product is visible to both the Cargo manifest walker and document checker,
even if Git ignores it. Neither product check should need exceptions for Hive.
"""
import hashlib
import os
import shutil
from pathlib import Path


def checkout_root(state: Path) -> Path:
    state = Path(state)
    # Standalone installations already keep the iteration area outside Cavetto.
    if state.parts[-3:] != ('tools', 'hive', 'iteration'):
        return state / 'verified'
    repo = state.parents[2].resolve()
    key = hashlib.sha256(os.fsencode(repo)).hexdigest()[:24]
    root = Path.home().resolve() / '.local/share/cavetto/hive' / key / 'verified'
    if root.resolve() != root or root.is_relative_to(repo):
        raise ValueError('expected a private worktree root outside the product')
    return root


def ensure_root(state: Path) -> Path:
    root = checkout_root(state)
    legacy = state / 'verified'
    if root != legacy and (legacy.is_symlink() or (legacy.exists() and any(legacy.iterdir()))):
        raise ValueError('move existing checkouts outside the product with git worktree move first')
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    if root.resolve() != root or root.stat().st_uid != os.getuid():
        raise ValueError('unexpected worktree directory')
    return root


def workspace_space(state: Path) -> int:
    """Both the queue volume and the private checkout volume need headroom."""
    root = checkout_root(state)
    while not root.exists():
        root = root.parent
    return min(shutil.disk_usage(root).free, shutil.disk_usage(state).free)


def has_workspace(state: Path, name: str) -> bool:
    # Even a partial pair can survive loss of the queue. Commit and
    # baseline alone cannot identify which files that earlier plan covered.
    plans = state / 'plans'
    return any(path.exists() or path.is_symlink() for path in (
        checkout_root(state) / name, state / 'verified' / name,
        plans / name, plans / (name + '-master'), plans / (name + '-worker'),
        plans / (name + '-field'), state / 'logs' / name))


if __name__ == '__main__':
    print(ensure_root(Path(__file__).resolve().parents[1] / 'iteration'))
