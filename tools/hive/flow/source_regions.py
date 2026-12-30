"""Explicit source-only ownership boundaries for long implementation units."""
from collections import defaultdict

from agents import Invalid
from graph import Halt
from proposals import SOURCE_BYTES


# Each exact line starts a region. A later occurrence of the same name gives
# that owner another disjoint interval, e.g. its Solid handlers and their UI.
# The unnamed Rust tail contains tests and is never editable.
REGIONS = {
    'board.workspace': ('apps/foundation/staging-board.tsx', (
        ('shared', None),
        ('article', '  const [query,setQuery]=createSignal("");'),
        ('shared', '      <Show when={state().fileSnapshotError}>'),
        ('article', '      <Show when={!state().unavailable} fallback={'),
    )),
    'files.manager': ('apps/foundation/file-manager.tsx', (
        ('result', None),
        ('browse', 'start<FileState>({ files: [] }, (state, request) => {'),
        ('action', '  function PreviewResult() {'),
        ('browse', '  function PreviewActions() {'),
        ('result', r'  const listing = () => state().listError || matches().join("\n") || (active() ? "" : "No saved files yet.");'),
        ('action', '  return (\n    <column id="files" data-files-local-check="reopen" minWidth={0} gap={14} flexShrink={0} width="full">'),
        ('result', '      <Show when={state().task}>'),
        ('action', '      <Show when={check()} keyed>'),
        ('browse', '      <row minWidth={0} gap={14} flexWrap={true} align="start">'),
    )),
    'workspace.apps': ('apps/foundation/workspace-apps.tsx', (
        ('installed', None),
        ('access', 'type BuiltIn = (typeof applications)[number];'),
        ('installed', 'function AppList(props: PaneProps) {'),
    )),
    'remount.motion': ('crates/cavetto-rune-host-renderer/src/motion.rs', (
        ('replay', None),
        ('owner', '    fn apply(&self, domain: &mut MotionDomain, node: Option<u64>, op: MotionOp) {'),
        (None, '#[cfg(test)]\nmod clip_tests;'),
    )),
}
PARENTS = {f'{key}.{name}': key for key, (_, marks) in REGIONS.items() for name, _ in marks if name}


def parent(key):
    return PARENTS.get(key, key)


def intervals(key, data):
    """Partition a pinned UTF-8 file. Missing, ambiguous or reordered marks fail closed."""
    lines = data.decode('utf-8').splitlines(keepends=True)
    text = [line.rstrip('\r\n') for line in lines]
    starts = []
    for name, mark in REGIONS[key][1]:
        if mark is None:
            starts.append((name, 0))
            continue
        block = mark.split('\n')
        hits = [i for i, line in enumerate(text) if line == block[0] and text[i:i + len(block)] == block]
        if len(hits) != 1 or hits[0] <= starts[-1][1]:
            raise Halt('missing, ambiguous or reordered implementation boundary in ' + key)
        starts.append((name, hits[0]))
    parts = defaultdict(list)
    for (name, start), (_, end) in zip(starts, starts[1:] + [(None, len(lines))]):
        if name:
            parts[f'{key}.{name}'].append((start + 1, end, ''.join(lines[start:end])))
    for child, spans in parts.items():
        if sum(len(body.encode()) for _, _, body in spans) > SOURCE_BYTES:
            raise Halt('oversized implementation region ' + child)
    return dict(parts)


class RegionSource(dict):
    """Expose the original file to exact_replacements and the inbox diff only."""

    def __init__(self, root, key, path, oid, data):
        item = root.resolve() / path
        if (path != REGIONS[parent(key)][0] or item.resolve() != item
                or not item.is_file() or item.read_bytes() != data):
            raise Halt('implementation file differs from the pinned region source')
        super().__init__({path: data.decode('utf-8')})
        self.path = path
        self.blob = oid.decode('ascii')
        self.parts = intervals(parent(key), data)[key]

    def ranges(self):
        return [[start, end] for start, end, _ in self.parts]

    def visible(self):
        header = f'可编辑文件 {self.path} blob {self.blob}。每次替换仅限下列一个区间，原文须在全文唯一。'
        return '\n'.join([header, *(f'第 {a}–{b} 行\n{text}' for a, b, text in self.parts)])

    def check(self, edits):
        # exact_replacements already proved each old string unique in the
        # evolving full file. Replay on separate pieces, never across a join.
        pieces = [text for _, _, text in self.parts]
        for edit in edits:
            old = edit['old']
            for index, piece in enumerate(pieces):
                if old in piece:
                    pieces[index] = piece.replace(old, edit['new'], 1)
                    break
            else:
                raise Invalid('outside the assigned implementation region')
