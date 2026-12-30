"""An implementation batch works on frozen product files without inventing a field."""
from contextlib import redirect_stderr, redirect_stdout
from dataclasses import replace
from io import StringIO
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import Mock, patch

import cli
import development as dev
import live
from agents import Invalid, digest
from capacity import ProviderWindow
from graph import Halt
from proposal_inbox import inspect_batch
from station import Plan, Registry


class RegisteredSources(TestCase):
    def test_history_batches_only_proven_first_parent_pairs(self):
        from test_development_summary import inbox
        old, middle, side, head = (key * 40 for key in 'abcd')
        chain = '\n'.join((head, middle, old))

        def select(*commits):
            with TemporaryDirectory() as root:
                files = []
                for i, commit in enumerate(commits):
                    row = inbox('prior'+str(i), ('A', 'unit', 'covered', 'covered'))
                    files.append(Path(root)/row['name'])
                    files[-1].write_text(json.dumps(dict(row, revision=commit)))
                return dev.select_inputs({}, head, [], None, files)

        def linear(repo, op, *args):
            return chain if op == 'rev-list' else args[-1]

        with patch.object(dev, 'git', side_effect=linear) as git:
            self.assertEqual(select(old, middle, middle), {})
        git.assert_called_once_with(dev.N, 'rev-list', '--first-parent', '--max-count=512', head, '--')
        for walk, tip in ((chain, side), (head, middle), (RuntimeError(), middle)):
            with self.subTest(walk=walk), patch.object(dev, 'git', side_effect=[walk, old, tip]) as git:
                self.assertEqual(select(old, tip), {})
                self.assertEqual([c.args[1:] for c in git.call_args_list[1:]],
                                 [('merge-base', tip, old), ('merge-base', head, tip)])
        with patch.object(dev, 'git', side_effect=[chain, old]), self.assertRaisesRegex(Halt, 'ancestor'):
            select(middle, old)

    def test_history_checks_whole_topics_only_for_compared_units(self):
        revision = dev.git(dev.N, 'rev-parse', 'HEAD')
        groups = [('A', 'unit', 'target', ('README.md',)),
                  ('A', 'sibling', 'same topic', ('AGENTS.md',)),
                  ('B', 'other', 'different topic', ('tools/hive/README.md',))]
        rows = [dict(id=topic, ready='ready', status='部分完成') for topic in ('A', 'B')]
        with patch.object(dev, 'IMPLEMENTATION', groups), patch.object(dev, 'blob_sizes', wraps=dev.blob_sizes) as sizes:
            compared = {'unit': dev.selected(rows, [])['unit']}
            self.assertEqual(dev.changed(compared, revision, rows, revision, visited=True), {})
            sizes.assert_called_once_with(revision, {'README.md', 'AGENTS.md'})
            groups[1] = ('A', 'sibling', 'same topic', ('app/missing-source.ts',))
            self.assertEqual(dev.changed(compared, revision, rows, revision, visited=True), compared)
            rows[0]['ready'] = 'dependencies'
            sizes.reset_mock()
            self.assertEqual(dev.changed(compared, revision, rows, revision, visited=True), compared)
            sizes.assert_not_called()

    def test_history_reads_changed_caller_pairs_in_one_batch(self):
        rows = [dict(id='A', ready='ready', status='部分完成')]
        groups = [('A', 'unit', 'target', ('app/unit.ts',))]
        callers = {'unit': tuple(('app/'+name, '') for name in ('add', 'drop', 'edit', 'link', 'same'))}
        old, new, zero = 'a'*40, 'b'*40, '0'*40
        raw = (f':000000 100644 {zero} {new} A\0app/add\0'
               f':100755 000000 {old} {zero} D\0app/drop\0'
               f':100644 100755 {old} {new} M\0app/edit\0'
               f':120000 120000 {old} {new} M\0app/link\0'
               f':100644 100644 {old} {new} M\0app/unrelated\0')
        with patch.object(dev, 'IMPLEMENTATION', groups), patch.object(dev, 'CALLERS', callers), \
                patch.object(dev, 'blob_sizes', return_value={'app/unit.ts': 1}), \
                patch.object(dev, 'git', side_effect=[old, raw]) as git, \
                patch.object(dev, 'read_blobs', side_effect=lambda index: index) as read:
            compared = dev.selected(rows, [])
            actual = dev.changed(compared, new, rows, old, visited=True)
            self.assertEqual(git.call_count, 2)
            self.assertEqual(actual, compared)
            read.assert_called_once_with({(1, 'app/add'): new.encode(), (0, 'app/drop'): old.encode(),
                                          (0, 'app/edit'): old.encode(), (1, 'app/edit'): new.encode()})
        for bad in (raw[:-1], raw + 'missing-path\0', raw.replace(new, 'short'), raw + raw):
            with patch.object(dev, 'git', side_effect=[old, bad]), self.assertRaises(Halt):
                dev.changed(compared, new, rows, old, visited=True)

    def test_unreadable_registry_replans_all_groups_and_checks_both_sizes_before_bodies(self):
        old, new = 'a'*40, 'b'*40
        groups = {'one': ('A', 'first', ('a.ts',)), 'two': ('B', 'other', ('b.ts',))}
        first = old.encode() + b' blob 1\n'
        second = new.encode() + b' blob 1\n'
        sizes = first + second
        for modes, replies in (
                ('000000 100644', []), ('100644 120000', []),
                ('100644 100755', [first + second.replace(b'1\n', b'131073\n')]),
                ('100644 100644', [first + second.replace(b'blob', b'tree')]),
                ('100644 100644', [second + first]), ('100644 100644', [first]),
                ('100644 100644', [sizes + b'extra']), ('100644 100644', [OSError()]),
                ('100644 100644', [sizes, first + b'x\n' + second + b'y']),
                ('100644 100644', [sizes, subprocess.CalledProcessError(1, 'git')])):
            raw = f':{modes} {old} {new} M\0{dev.proposal_changes.REGISTRY}\0'
            with self.subTest(modes=modes, replies=replies), patch.object(dev, 'git', side_effect=[old, raw]), \
                    patch.object(subprocess, 'check_output', side_effect=replies) as read:
                self.assertEqual(dev.changed(groups, new, [], old), groups)
                commands = [c.args[0][2] for c in read.call_args_list]
                self.assertEqual(commands, ['--batch-check', '--batch'][:len(replies)])

    def test_history_isolates_an_oversized_registry_and_never_reads_link_targets(self):
        old, large, link, head = (key * 40 for key in 'abcd')
        groups = [('A', 'unit', 'target', ('a.ts',))]
        rows = [dict(id='A', ready='ready', status='部分完成')]
        path = dev.proposal_changes.REGISTRY
        registry = f'IMPLEMENTATION = {tuple(groups)!r}\nCALLERS = {{}}\n'.encode()
        requests = []

        def read(index, *, limit=None):
            if not index:
                return {}
            self.assertEqual(limit, dev.proposal_changes.REGISTRY_BYTES)
            requests.append(tuple(index.values()))
            if large.encode() in index.values():
                raise Halt('invalid or oversized implementation blob')
            return {key: registry for key in index}

        diffs = []
        for commit, mode in ((old, '100644'), (large, '100755'), (link, '120000')):
            diffs.extend([commit, f':{mode} 100644 {commit} {head} M\0{path}\0'])
        with patch.object(dev, 'IMPLEMENTATION', groups), patch.object(dev, 'git', side_effect=diffs), \
                patch.object(dev, 'blob_sizes', return_value={'a.ts': 1}), patch.object(dev, 'read_blobs', read):
            unit = dev.selected(rows, [])
            visits = dict.fromkeys((old, large, link), unit)
            self.assertEqual(dict(dev.history_changes(visits, head, rows)), {old: {}, large: unit, link: unit})
        a, b, d = old.encode(), large.encode(), head.encode()
        self.assertEqual(requests, [(a, d, b), (a, d), (b, d)])

    def test_renderer_layout_split_keeps_one_unambiguous_style_owner(self):
        key = 'paint.renderer'
        path, marks = dev.regions.REGIONS[key]
        before, after = dict(marks)['style']
        source = (dev.N / path).read_text()
        for signature in (before, after):
            data = source.replace(before, signature).replace(after, signature).encode()
            parts = dev.regions.intervals(key, data)
            self.assertTrue(parts[key + '.style'][0][2].startswith(signature))
        with self.assertRaisesRegex(Halt, 'ambiguous'):
            dev.regions.intervals(key, data.replace(after.encode(), (before + '\n' + after).encode()))

    def test_registered_files_keep_one_owner_and_never_exceed_their_source_budget(self):
        owners = {}
        keys = set()
        for topic, key, _, paths in dev.IMPLEMENTATION:
            with self.subTest(topic=topic, key=key):
                self.assertNotIn(key, keys)
                keys.add(key)
                self.assertTrue(paths)
                for path in paths:
                    self.assertNotIn(path, owners)
                    owners[path] = key
                if key not in dev.regions.REGIONS:
                    self.assertEqual(set(dev.read_source(dev.N, paths)), set(paths))
                else:
                    path, marks = dev.regions.REGIONS[key]
                    self.assertEqual(paths, (path,))
                    data = (dev.N / path).read_bytes()
                    if len(data) > dev.SOURCE_BYTES:
                        with self.assertRaisesRegex(Halt, 'complete files exceed'):
                            dev.read_source(dev.N, paths)
                    else:
                        self.assertEqual(dev.read_source(dev.N, paths), {path: data.decode()})
                    parts = dev.regions.intervals(key, data)
                    expected = {key + '.' + name for name, _ in marks if name}
                    self.assertEqual(set(parts), expected)
                    spans = sorted(span for chunks in parts.values() for span in chunks)
                    source = data.decode()
                    for index in reversed(range(len(marks))):
                        owner, mark = marks[index]
                        if owner is None:
                            start = source.index(mark)
                            stop = source.index(marks[index+1][1], start) if index+1 < len(marks) else len(source)
                            source = source[:start] + source[stop:]
                    self.assertEqual(''.join(text for _, _, text in spans), source)
                    for chunks in parts.values():
                        self.assertLessEqual(sum(len(text.encode()) for _, _, text in chunks), dev.SOURCE_BYTES)
                self.assertFalse(set(paths).intersection(path for path, _ in dev.CALLERS.get(key, ())))
        self.assertTrue(keys)
        self.assertFalse(set(dev.CALLERS) - keys)
        self.assertFalse(set(dev.regions.REGIONS) - keys)
        self.assertEqual(dev.regions.GOALS.keys(), dev.regions.PARENTS.keys())
        self.assertEqual(dev.regions.REFERENCES.keys(), dev.regions.PARENTS.keys())


class ImplementationTests(TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.repo = self.root / 'repo'
        self.repo.mkdir()
        self.db = self.root / 'dispatch.db'
        self.registry = Registry(self.db)
        self.sources = {'app/list.ts':'const value = 1;\n', 'app/current.ts':'const current = 1;\n'}
        for path, text in self.sources.items():
            item = self.repo / path
            item.parent.mkdir(exist_ok=True)
            item.write_bytes(text.encode())

        def git(*args):
            return subprocess.check_output(['git', '-c', 'core.hooksPath=/dev/null', '-c', 'core.autocrlf=false',
                '-c', 'commit.gpgsign=false', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid',
                *args], cwd=self.repo).decode().strip()
        self.git = git
        git('init', '-q')
        git('add', '--', *self.sources)
        git('commit', '-qm', 'batch')
        self.rev = git('rev-parse', 'HEAD')
        self.rows = [dict(id='A', ready='ready', status='部分完成', risk=4, title='列表',
                          contract='切换', acceptance='保持选中项')]
        self.groups = [('A','list','列表与选中项保持一致', tuple(self.sources))]
        self.enterContext(patch.object(dev, 'IMPLEMENTATION', self.groups))
        self.enterContext(patch.object(dev, 'catalog', return_value=self.rows))
        self.enterContext(patch.object(dev, 'architecture_base', return_value='a'*40))
        for module in ('development','proposals','proposal_inbox'):
            self.enterContext(patch(module+'.N', self.repo))
        for module in ('development','investigate','delivery','workshop'):
            self.enterContext(patch(module+'.I', self.root))
        self.batch = dev.plan('series', self.rev, [])
        self.registry.put(self.batch)
        self.answer = dict(decision='implement', finding='private finding', check='private acceptance',
            edits=[dict(file=k,old=v,new=v.replace('1','2')) for k,v in self.sources.items()])

    def draft_registry(self):
        registry = Registry(self.root / 'drafts.db')
        self.groups[:] = [('A', 'list', '列表', ('app/list.ts',)),
                          ('A', 'current', '当前项', ('app/current.ts',))]
        registry.put(dev.plan('first', self.rev, ['A'], source_only=True, cases=['list']))
        (self.root / 'locks').mkdir(exist_ok=True)
        self.enterContext(patch('station.I', self.root))
        self.enterContext(patch('station.scoped', side_effect=dev.resolve))
        return registry

    def test_named_source_cases_reach_the_existing_development_feed(self):
        from routing import DevelopmentFeed
        registry = self.draft_registry()
        feed = DevelopmentFeed(registry, ['first'], ['next=current'], source_only=True)
        self.assertEqual(registry.pending(source_only=True), ['first'])
        feed.reserve_sources(registry)
        self.assertEqual(registry.pending(source_only=True), ['first', 'next'])
        self.assertEqual(registry.load('next').cases, ['current'])
        self.assertIsNotNone(feed.stamp(registry, ['first'], {}))
        self.assertEqual(feed.run(registry, ['first'], {}, discover=False, local_only=False), (('next',), {}))
        self.assertIsNone(feed.stamp(registry, ['first', 'next'], {}))
        with self.assertRaises(Halt):
            DevelopmentFeed(registry, ['first'], ['next=current'], source_only=True)
        resume = DevelopmentFeed(registry, ['first'], ['next'], source_only=True)
        resume.reserve_sources(registry)
        self.assertEqual(resume.follow, ('next',))

    def test_inline_conflict_rolls_back_the_entire_group_before_dispatch(self):
        registry = self.draft_registry()
        with patch('live.Registry', return_value=registry), patch('live.session'), patch('engine.probe_provider'), \
                patch('live.Station') as station, self.assertRaisesRegex(Halt, 'conflicting development scope'):
            live.main(['first', '--source-only', '--follow-develop', 'next=current',
                       '--follow-develop', 'collision=list'])
        station.assert_not_called()
        self.assertEqual(registry.pending(source_only=True), ['first'])

    def test_source_followup_does_not_take_a_peers_reservation(self):
        from routing import DevelopmentFeed
        registry = self.draft_registry()
        feed = DevelopmentFeed(registry, ['first'], ['next=current'], source_only=True)
        registry.put(dev.plan('peer', self.rev, ['A'], source_only=True, cases=['current']))
        with self.assertRaisesRegex(Halt, 'conflicting development scope'):
            feed.reserve_sources(registry)
        self.assertEqual(registry.pending(source_only=True), ['first', 'peer'])

    def test_paused_successor_keeps_its_scope_while_a_sibling_attaches(self):
        from graph import Flow
        from routing import DevelopmentFeed
        (self.repo / 'app/held.ts').write_text('const held = 1;\n')
        self.git('add', 'app/held.ts')
        self.git('commit', '-qm', 'third scope')
        self.rev = self.git('rev-parse', 'HEAD')
        registry = self.draft_registry()
        self.groups.append(('A', 'held', '保留项', ('app/held.ts',)))
        held = dev.plan('paused', self.rev, ['A'], source_only=True, cases=['held'])
        registry.put(held)
        pool = Flow(registry.db, held.name, held.revision, held.base, {})
        pool.pause()
        collision = DevelopmentFeed(registry, ['first'], ['paused', 'other=held'], source_only=True)
        with self.assertRaisesRegex(Halt, 'conflicting development scope'):
            collision.reserve_sources(registry)
        feed = DevelopmentFeed(registry, ['first'], ['paused', 'next=current'], source_only=True)
        feed.reserve_sources(registry)
        names = ['first']
        self.assertEqual(registry.pending(source_only=True), ['first', 'next'])
        feed.stamp(registry, names, {})
        self.assertEqual(feed.run(registry, names, {}, discover=False, local_only=False)[0], ('next',))
        pool.resume()
        names.append('next')
        feed.stamp(registry, names, {})
        self.assertEqual(feed.run(registry, names, {}, discover=False, local_only=False)[0], ('paused',))

    def test_source_regions_cannot_both_own_a_whole_file_and_a_subrange(self):
        from routing import overlaps_cases
        whole, tree, style = 'paint.renderer', 'paint.renderer.tree', 'paint.renderer.style'
        self.assertTrue(overlaps_cases([whole, tree]))
        self.assertTrue(overlaps_cases([whole], {tree}))
        self.assertTrue(overlaps_cases([style], {whole}))
        self.assertFalse(overlaps_cases([tree], {style}))

    def test_checkout_drift_during_reservation_rolls_back_before_dispatch(self):
        from routing import DevelopmentFeed
        registry = self.draft_registry()
        feed = DevelopmentFeed(registry, ['first'], ['next=current'], source_only=True)
        insert = registry.insert
        def moved(*args):
            result = insert(*args)
            (self.repo / 'app/current.ts').write_text('changed')
            return result
        with patch.object(registry, 'insert', side_effect=moved), self.assertRaisesRegex(Halt, 'clean current revision'):
            feed.reserve_sources(registry)
        self.assertEqual(registry.pending(source_only=True), ['first'])

    def test_inline_development_requires_an_explicit_unchanged_source_scope(self):
        from routing import DevelopmentFeed
        registry = self.draft_registry()
        for selected in (['next='], ['next=current,'], ['next=current', 'next'], ['first=current'],
                         ['next=paint.renderer,paint.renderer.tree']):
            with self.subTest(selected=selected), self.assertRaises((ValueError, Halt)):
                DevelopmentFeed(registry, ['first'], selected, source_only=True)
        with self.assertRaises(Halt):
            DevelopmentFeed(registry, ['first'], ['next=current'])
        feed = DevelopmentFeed(registry, ['first'], ['next=unregistered'], source_only=True)
        with self.assertRaises(Halt):
            feed.reserve_sources(registry)
        feed = DevelopmentFeed(registry, ['first'], ['next=current'], source_only=True)
        (self.repo / 'app/current.ts').write_text('changed')
        with self.assertRaises(Halt):
            feed.reserve_sources(registry)
        self.assertEqual(registry.pending(source_only=True), ['first'])

    def test_draft_names_unavailable_units_without_blocking_valid_siblings(self):
        self.groups[:] = [('A', 'absent', '缺件', ('app/gone.ts',)),
                          ('A', 'list', '当前列表', ('app/list.ts',)),
                          ('A', 'large', '超出预算', ('app/current.ts',))]
        with patch.object(dev, 'SOURCE_BYTES', len(self.sources['app/list.ts'].encode())):
            missing = {}
            batch = dev.plan('part', self.rev, [], source_only=True, unavailable=missing)
            self.assertEqual(batch.cases, ['list'])
            self.assertEqual(set(missing), {'absent', 'large'})
            self.assertIn('missing or invalid', missing['absent'])
            self.assertIn('oversized', missing['large'])
            self.assertEqual(list(dev.context(batch)), ['list'])
            dev.resolve(batch)
            self.assertEqual(dev.plan('part', self.rev, ['A'], source_only=True).record(), batch.record())
            for name in missing:
                for options in ({}, {'since': self.rev}):
                    with self.subTest(name=name, options=options), self.assertRaisesRegex(Halt, name):
                        dev.plan('named', self.rev, [], source_only=True, cases=['list', name], **options)
            with self.assertRaisesRegex(Halt, 'missing or invalid'):
                dev.plan('whole', self.rev, ['A'])
            self.groups.append(('A', 'second', '重复', ('app/list.ts',)))
            with self.assertRaisesRegex(Halt, 'distinct'):
                dev.plan('conflict', self.rev, [], source_only=True, cases=['list'])

    def test_only_source_mode_can_continue_a_registered_long_file(self):
        from test_development_summary import inbox
        key = 'workspace.apps'
        path, marks = dev.regions.REGIONS[key]
        owner, access = key + '.installed', key + '.access'
        first = 'const first = 1; // duplicate\n' + '界' * 5000 + '\n'
        middle = marks[1][1] + '\n' + 'const sibling = 3; // duplicate\n' + 'x' * 16000 + '\n'
        last = marks[2][1] + '\n  return first;\n}\n'
        original = first + middle + last
        item = self.repo / path
        item.parent.mkdir(parents=True)
        item.write_bytes(original.encode())
        self.git('add', path)
        self.git('commit', '-qm', 'install release and access controls')
        revision = self.git('rev-parse', 'HEAD')
        self.groups[:] = [('A', key, 'Apps', (path,)), ('A', 'keep', 'small', ('app/current.ts',))]
        with self.assertRaisesRegex(Halt, 'oversized'):
            dev.plan('whole', revision, ['A'])
        with self.assertRaisesRegex(Halt, 'oversized'):
            with patch.object(dev, 'IMPLEMENTATION', [('A', 'unknown', 'unregistered', (path,))]):
                dev.plan('unknown', revision, ['A'], source_only=True)
        batch = dev.plan('parts', revision, ['A'], source_only=True, cases=[key])
        self.assertEqual(batch.cases, sorted([owner, access]))
        dev.resolve(batch)
        one = dev.plan('one', revision, ['A'], source_only=True, cases=[owner])
        report = {}
        jobs = dev.context(one, coverage=report)
        self.assertEqual(list(jobs), [owner])
        source = jobs[owner][-1]
        self.assertEqual(source, {path: original})
        self.assertEqual(report[owner]['blob'], self.git('rev-parse', revision + ':' + path))
        self.assertEqual(report[owner]['editable_lines'], [[1, 2], [6, 8]])
        for compact in (True, False):
            prompt = dev.prompt(jobs[owner], compact=compact)
            self.assertIn(first, prompt)
            self.assertIn(last, prompt)
            self.assertNotIn('const sibling', prompt)

        def edits(*pairs):
            answer = dict(self.answer, edits=[dict(file=path, old=a, new=b) for a,b in pairs])
            return dev.checked_changes(answer, source)[path]

        self.assertEqual(edits(('first = 1', 'first = 12'), ('first = 12', 'first = 45'),
                              ('return first;', 'return 45;')),
                         original.replace('first = 1', 'first = 45').replace('return first;', 'return 45;'))
        for old in ('duplicate', 'const sibling', '界\n' + marks[1][1], '界\n' + marks[2][1]):
            with self.subTest(old=old), self.assertRaises(Invalid):
                edits((old, 'replacement'))
        for data in (first + last, first + middle + middle + last, last + middle + first,
                     first + middle + last + '界' * 6000):
            with self.assertRaises(Halt):
                dev.regions.intervals(key, data.encode())

        _, motion = dev.regions.REGIONS['remount.motion']
        tail = '// start\n' + '\n'.join(mark for _, mark in motion if mark) + '\n' + 'x' * dev.SOURCE_BYTES
        with self.assertRaisesRegex(Halt, 'oversized read-only region'):
            dev.regions.intervals('remount.motion', tail.encode())
        with self.assertRaisesRegex(Halt, 'expected registered implementation cases'):
            dev.plan('bad', revision, ['A'], source_only=True, cases=[[owner]])

        history = self.root / 'snapshot.json'
        history.write_text(json.dumps(dict(inbox('prior', ('A', owner, 'covered', 'covered'),
            ('A', 'keep', 'covered', 'covered')), revision=revision, source_only=True)))
        follow = dev.plan('resume', revision, ['A'], source_only=True, prior=[history])
        self.assertEqual(follow.cases, [access])
        dev.resolve(follow)
        with self.assertRaisesRegex(Halt, 'expected a public'):
            dev.select_inputs({}, revision, self.rows, None, [history])

    def test_direct_spec_links_are_pinned_read_only_and_never_split(self):
        spec = self.repo / 'docs/specs/list.md'
        spec.parent.mkdir(parents=True)
        rule = '保持顺序 [列表](../../app/list.ts::List) 与 [选中项](../../app/current.ts#Current)'
        spec.write_text(rule + '\n[直接引用](../../app/list.ts)\n[无关文件](../../app/list.tsx#List)\n[空锚点](../../app/list.ts#)\n')
        archive = self.repo / 'docs/old.md'
        archive.write_text('历史建议 [列表](../../app/list.ts)\n')
        self.git('add', 'docs')
        self.git('commit', '-qm', 'link current behavior')
        rev = self.git('rev-parse', 'HEAD')
        report = {}
        job = dev.context(dev.plan('linked', rev, []), coverage=report)['list']
        self.assertEqual((report['list']['spec_lines'], report['list']['spec_included']), (2, 2))
        body = dev.prompt(job)
        self.assertEqual(body.count(rule), 1)
        self.assertIn('直接引用', body)
        self.assertNotIn('无关文件', body)
        self.assertNotIn('空锚点', body)
        self.assertNotIn('历史建议', body)
        self.assertEqual(job[-1], self.sources)
        with self.assertRaises(Invalid):
            dev.validate(dict(self.answer, edits=[dict(file='docs/specs/list.md', old=rule, new='x')]), job[-1])

        spec.write_text(rule + '\n' + '界' * 12000 + ' [原文](../../app/list.ts)\n')
        groups = dev.selected(self.rows, [])
        self.assertEqual(len(dev.linked_contracts(rev, groups)['list']), 2)
        self.assertIn('直接引用', dev.linked_contracts(rev, groups)['list'][1])
        self.git('commit', '-qam', 'large linked specification')
        full = dev.plan('overflow', self.git('rev-parse', 'HEAD'), [])
        fallback = dev.context(full, coverage=report)['list']
        self.assertEqual((report['list']['spec_lines'], report['list']['spec_included']), (2, 0))
        self.assertNotIn(rule, dev.prompt(fallback))
        self.assertEqual(fallback[-1], self.sources)

    def test_batched_git_reads_bind_every_blob_and_preserve_embedded_newlines(self):
        hashes = {key: self.git('rev-parse', self.rev + ':' + key).encode() for key in self.sources}
        with patch('development.subprocess.check_output', wraps=subprocess.check_output) as check:
            self.assertEqual(dev.read_blobs(hashes), {k: v.encode() for k, v in self.sources.items()})
            check.assert_called_once()
        oid, other = hashes.values()
        first = oid + b' blob 4\na\nb\n\n'
        second = other + b' blob 0\n\n'
        for payload in (first, second + first, first + second[:-1], first + second + b'extra',
                        first + second.replace(b'blob', b'tree')):
            with patch('development.subprocess.check_output', return_value=payload), self.assertRaises(Halt):
                dev.read_blobs(hashes)
        sizes = oid + b' blob 3\n' + other + b' blob 0\n'
        with patch.object(subprocess, 'check_output', side_effect=[sizes, first + second]), self.assertRaises(Halt):
            dev.read_blobs(hashes, limit=4)
        with patch('development.subprocess.check_output', return_value=first + second):
            self.assertEqual(list(dev.read_blobs(hashes).values()), [b'a\nb\n', b''])

    def test_caller_comes_from_pinned_blob_without_expanding_editable_scope(self):
        path = 'app/host.ts'
        fragment = '  function dispatch() {\n    if (ok) {\n      choose();\n    }\n  }\n'
        host = self.repo / path
        host.write_text('earlier\n' + fragment + 'later\n')
        self.git('add', path)
        self.git('commit', '-qm', 'caller')
        rev = self.git('rev-parse', 'HEAD')
        with patch.object(dev, 'CALLERS', {'list': ((path, 'function dispatch('),)}):
            batch = dev.plan('withcaller', rev, [])
            job = dev.context(batch)['list']
            self.assertIn(fragment, job[2])
            self.assertNotIn('earlier', job[2])
            self.assertNotIn('later', job[2])
            self.assertEqual(job[-1], self.sources)
            editable = [line.removeprefix('可编辑文件 ') for line in dev.prompt(job).splitlines()
                        if line.startswith('可编辑文件 ')]
            self.assertEqual(editable, list(self.sources))
            outside = dict(file=path, old='choose()', new='replace()')
            with self.assertRaises(Invalid):
                dev.validate(dict(self.answer, edits=[outside]), job[-1])
            host.write_text('uncommitted')
            self.assertIn(fragment, dev.caller_text(rev, ['list'])[path])
            host.write_text('earlier\n' + fragment + 'later\n')
        with self.assertRaises(Halt):
            dev.resolve(batch)

    def test_caller_quotes_skip_ambiguous_incomplete_or_oversize_references(self):
        names = ['big', 'ambiguous', 'incomplete', 'link', 'small']
        unit = 'fn read() {\n    return 1;\n}\n'
        for name, data in [('big', 'x' * 36000), ('ambiguous', unit * 2),
                           ('incomplete', unit[:-2]), ('small', 'neighbor_data')]:
            (self.repo / name).write_text(data)
        (self.repo / 'link').symlink_to('small')
        self.git('add', *names)
        self.git('commit', '-qm', 'optional neighbors')
        rev = self.git('rev-parse', 'HEAD')
        refs = [('big', ''), ('ambiguous', 'fn read('), ('incomplete', 'fn read('),
                ('link', ''), ('removed', ''), ('app/list.ts', ''), ('small', '')]
        with patch.object(dev, 'CALLERS', {'list': refs}):
            batch = dev.plan('references', rev, [])
            report = {}
            job = dev.context(batch, coverage=report)['list']
            self.assertEqual(job, dev.context(batch)['list'])
            row = report['list']
            prompt = f"{dev.CONTRACT}\n基线 {batch.base} 候选 {rev}\n{dev.prompt(job)}"
            self.assertEqual(row['bytes_left'], 36000 - len(prompt.encode()))
            self.assertEqual((row['files'], row['callers'], row['callers_included']), (2, 7, 1))
            self.assertGreater(row['skipped'][0]['extra_bytes'], 0)
            self.assertEqual([(e['position'], e['path'], e['reason']) for e in row['skipped']],
                             [(i, refs[i-1][0], reason) for i, reason in
                              enumerate(['budget'] + 4*['unavailable'] + ['editable'], 1)])
            self.assertNotIn('neighbor_data', json.dumps(report))
            self.assertNotIn('fn read(', json.dumps(report))
            self.assertEqual(job[2].count('neighbor_data'), 1)
            self.assertNotIn('fn read(', job[2])
            self.assertNotIn('x' * 100, job[2])
            self.assertEqual(job[-1], self.sources)

    def test_caller_budget_shares_one_instruction_after_skips_and_keeps_per_file_labels(self):
        data = {'oversize': 'x' * 36000, 'one': '首段', 'two': 'second'}
        for path, text in data.items():
            (self.repo / path).write_text(text)
        self.git('add', *data)
        self.git('commit', '-qm', 'multiple callers')
        rev = self.git('rev-parse', 'HEAD')
        refs = [(path, '') for path in data]
        with patch.object(dev, 'CALLERS', {'list': refs}):
            batch = dev.plan('references', rev, [])
            report = {}
            job = dev.context(batch, coverage=report)['list']
            prompt = f"{dev.CONTRACT}\n基线 {batch.base} 候选 {rev}\n{dev.prompt(job)}"
            row = report['list']
            self.assertEqual(row['bytes_left'], 36000 - len(prompt.encode()))
            self.assertEqual(row['callers_included'], 2)
            self.assertEqual([e['path'] for e in row['skipped']], ['oversize'])
            self.assertEqual(prompt.count('相邻生产代码摘录'), 1)
            self.assertLess(prompt.index('相邻生产代码摘录'), prompt.index('只读 one'))
            self.assertIn('只读 one\n首段\n只读 two\nsecond', prompt)
            self.assertEqual(job[-1], self.sources)

    def test_consecutive_excerpts_name_the_last_visible_file_across_skips(self):
        first, second = 'apps/first-view.ts', 'apps/second-view.ts'
        data = {first: 'function start() {\n}\nfunction stop() {\n}\n',
                second: 'function load() {\n}\nfunction huge() {\n' + 'x' * 36000 + '\n}\n'}
        (self.repo / 'apps').mkdir()
        for path, text in data.items():
            (self.repo / path).write_text(text)
        self.git('add', *data)
        self.git('commit', '-qm', 'repeated references')
        rev = self.git('rev-parse', 'HEAD')
        refs = [(first, 'function start('), (second, 'function huge('), (first, 'function stop('),
                (second, 'function load('), (first, 'function start(')]
        with patch.object(dev, 'CALLERS', {'list': refs}):
            batch = dev.plan('references', rev, [])
            report = {}
            job = dev.context(batch, coverage=report)['list']
            prompt = f"{dev.CONTRACT}\n基线 {batch.base} 候选 {rev}\n{dev.prompt(job)}"
            row = report['list']
            self.assertEqual(row['bytes_left'], 36000 - len(prompt.encode()))
            self.assertEqual([x['position'] for x in row['skipped']], [2])
            self.assertEqual(row['callers_included'], 4)
            self.assertEqual(prompt.count('同文件摘录'), 1)
            self.assertIn('同文件摘录\nfunction stop(', prompt)
            self.assertIn(f'只读 {second}\nfunction load(', prompt)
            self.assertEqual(prompt.count(f'只读 {first}\nfunction start('), 2)
            self.assertNotIn('function huge(', prompt)

    def test_incremental_units_are_frozen_and_never_inherit_previous_results(self):
        self.groups[:] = [('A','list','列表',('app/list.ts',)), ('A','keep','不变',('app/current.ts',))]
        path = self.repo/'app/list.ts'
        path.write_text('const value = 3;\n')
        self.git('commit','-qam','change only the list')
        head = self.git('rev-parse','HEAD')
        work = {}
        batch = dev.plan('delta',head,['A'],since=self.rev,workload=work)
        self.assertEqual(work, dict(groups=1, tasks=1, by_task={'A': {'groups':1}}))
        self.registry.put(batch)
        stored = self.registry.load('delta')
        self.assertEqual(stored.since, self.rev)
        dev.resolve(stored)
        self.assertEqual(list(dev.context(stored)), ['list'])
        self.assertEqual(set(dev.context(dev.plan('full',head,['A']))), {'list','keep'})
        self.assertNotIn('since', json.loads(self.batch.record()))
        with self.assertRaises(Halt):
            dev.resolve(replace(stored,since=None))
        with self.assertRaises(ValueError):
            Plan('regression',head,since=self.rev).record()
        with patch('field_intake.preflight') as prepare:
            flow = dev.Development(stored,self.registry).flow
            self.assertEqual(flow.states(), {'list':'ready'})
            self.assertEqual(prepare.call_args.args[-1], {'app/list.ts'})
        report = inspect_batch('delta',db=self.db,root=self.root)
        self.assertEqual(report['since'], self.rev)
        self.assertEqual(report['next_counts'], {'await-developer':1})
        self.assertEqual(report['receipts'], dict(received=0, complete_tasks=[], missing={'A':['list']}, preview={}))
        with patch('cli.declare') as declare, patch('cli.N',self.repo):
            for args in (['queue','new','--since',self.rev], ['plan','--since',self.rev],
                         ['queue','new','--develop','--since',head]):
                with self.assertRaises(Halt):
                    cli.main(args)
            declare.assert_not_called()
        for since in ('', 'HEAD', self.rev[:9], 'e'*40, head):
            with self.subTest(since=since), self.assertRaises(Halt):
                dev.plan('empty',head,[],since=since)
        self.git('checkout','-q','--detach',self.rev)
        with self.assertRaisesRegex(Halt,'ancestor'):
            dev.plan('reverse',self.rev,[],since=head)

    def test_incremental_comparison_uses_linked_specs_and_pinned_caller_fragments(self):
        self.groups[:] = [('A','list','列表',('app/list.ts',)), ('A','keep','选中',('app/current.ts',))]
        self.enterContext(patch.object(dev,'CALLERS',{'list':(('app/other.ts','function read('),)}))
        def update(path, text):
            file = self.repo/path
            file.parent.mkdir(parents=True,exist_ok=True)
            file.write_text(text)
            self.git('add',path)
            self.git('commit','-qm',path)
            return self.git('rev-parse','HEAD')
        caller = 'function read() {\n  return 1\n}\n'
        first = update('app/other.ts',caller)
        self.assertEqual(list(dev.context(dev.plan('caller',first,[],since=self.rev))),['list'])
        second = update('app/other.ts',caller+'// unrelated\n')
        with patch.object(dev,'CALLERS',{'list':(('app/other.ts','function read('),
                                                ('app/current.ts','const current ='))}):
            with patch.object(dev,'read_blobs',wraps=dev.read_blobs) as read:
                with self.assertRaisesRegex(Halt,'no changed'):
                    dev.plan('skip',second,[],since=first)
                read.assert_called_once_with({
                    (0, 'app/other.ts'): self.git('rev-parse', first + ':app/other.ts').encode(),
                    (1, 'app/other.ts'): self.git('rev-parse', second + ':app/other.ts').encode(),
                })
            full = dev.caller_text(second,['list'])
            self.assertEqual(set(full), {'app/other.ts','app/current.ts'})
        linked = update('docs/specs/input.md','[选择](../../app/current.ts#Current)\n')
        self.assertEqual(list(dev.context(dev.plan('spec',linked,[],since=second))),['keep'])
        changed = update('docs/specs/input.md','[更新选择](../../app/current.ts#Current)\n')
        fresh = dev.context(dev.plan('change',changed,[],since=linked))
        self.assertEqual(list(fresh),['keep'])
        self.assertIn('更新选择',fresh['keep'][2])
        removed = update('docs/specs/input.md','[别处](../../app/other.ts)\n')
        self.assertEqual(list(dev.context(dev.plan('spec2',removed,[],since=changed))),['keep'])
        registry = update('tools/hive/flow/proposal_scopes.py','raise AssertionError\n')
        self.assertEqual(set(dev.context(dev.plan('whole',registry,[],since=removed))),{'list','keep'})

    def test_ownership_replans_both_topics_without_repeating_an_unrelated_topic(self):
        self.rows.extend(dict(self.rows[0], id=topic) for topic in ('B', 'C'))
        self.groups[:] = [('A', 'list', '列表', ('app/list.ts',)),
                          ('B', 'keep', '选择', ('app/current.ts',)),
                          ('B', 'move', '迁移', ('app/move.ts',)),
                          ('C', 'other', '独立', ('app/other.ts',))]
        for key in ('move', 'other'):
            (self.repo / f'app/{key}.ts').write_text('export const item = 1;')
        registry = self.repo / dev.proposal_changes.REGISTRY
        registry.parent.mkdir(parents=True)

        def update(groups):
            registry.write_text(f'IMPLEMENTATION = {tuple(groups)!r}\nCALLERS = {{}}\n')
            self.git('add', '.')
            self.git('commit', '-qm', 'implementation owners')
            return self.git('rev-parse', 'HEAD')

        prior = list(self.groups)
        prior[2] = ('A', *prior[2][1:])
        first = update(prior)
        moved = update(self.groups)
        self.assertEqual(set(dev.context(dev.plan('move', moved, [], since=first))), {'list', 'keep', 'move'})
        self.assertEqual(set(dev.context(dev.plan('only', moved, ['A'], since=first))), {'list'})

        from test_development_summary import inbox
        history = self.root / 'earlier.json'
        history.write_text(json.dumps(dict(inbox('earlier', ('A', 'list', 'covered', 'covered'),
                                                  ('A', 'move', 'implement', 'assemble'),
                                                  ('B', 'keep', 'blocked', 'blocked'),
                                                  ('C', 'other', None, 'blocked')), revision=first)))
        unchanged = {}
        batch = dev.plan('changed', moved, [], prior=[history], unchanged=unchanged)
        self.assertEqual(batch.cases, ['move', 'other'])
        self.assertEqual(set(unchanged), {'list', 'keep'})
        (self.repo / 'app/current.ts').write_text('export const current = 2;')
        modified = update(self.groups)
        self.assertEqual(dev.plan('edited', modified, [], prior=[history]).cases, ['keep', 'move', 'other'])
        removed = update([*self.groups[:2], self.groups[3]])
        (self.repo / 'app/other.ts').write_text('export const item = 2;')
        restored = update(self.groups)
        self.assertEqual(set(dev.context(dev.plan('add', restored, [], since=removed))), {'keep', 'move', 'other'})

    def test_registry_comparison_tracks_aliases_goals_and_source_changes_together(self):
        self.groups[:] = [('A','list','列表',('app/list.ts',)), ('A','keep','选中',('app/current.ts',))]
        self.enterContext(patch.object(dev,'CALLERS',{'list':(('app/other.ts','function read('),)}))
        registry = self.repo / 'tools/hive/flow/proposal_scopes.py'
        registry.parent.mkdir(parents=True)
        source = """APP = 'app/'
ANCHOR = 'function read('
INPUT = (APP+'other.ts', ANCHOR)
SOURCES = (INPUT,)
IMPLEMENTATION = (('A','list','列表',(APP+'list.ts',)),('A','keep','选中',(APP+'current.ts',)))
CALLERS = {'list': (*SOURCES,)}
"""
        def update(text):
            registry.write_text(text)
            self.git('add','.')
            self.git('commit','-qm','change inputs')
            return self.git('rev-parse','HEAD')

        def cases(before, after):
            return set(dev.context(dev.plan('delta',after,[],since=before)))

        first = update(source.replace('read(', 'lookup('))
        same = update(source + '# comment\n')
        self.assertEqual(cases(first, same), {'list'})
        with self.assertRaisesRegex(Halt, 'within the selected scope'):
            dev.plan('filtered',same,[],since=first,cases=['keep'])
        last = update(source)
        with self.assertRaisesRegex(Halt, 'no changed'):
            dev.plan('skip',last,[],since=same)
        renamed = update(source.replace('APP', 'PREFIX'))
        with self.assertRaisesRegex(Halt, 'no changed'):
            dev.plan('alias',renamed,[],since=last)
        marker = self.root / 'unexpected-execution'
        for old, expected in (
                (source.replace('选中','行选择'), {'keep'}),
                (source.replace("'list': (*SOURCES,)", ''), {'list'}),
                (source.replace("APP = 'app/'", "APP = 'src/'"), {'list','keep'}),
                (source.replace("'keep'", "'renamed'"), {'list','keep'}),
                (source + "ANCHOR = 'function other('", {'list','keep'}),
                (source + f"open({str(marker)!r}, 'w')", {'list','keep'}),
                (source.replace("(*SOURCES,)", "compute()"), {'list','keep'}),
                (source.replace("(*SOURCES,)", "('invalid',)"), {'list','keep'}),
                (source + "UNUSED = APP + ('wrong',)", {'list','keep'}),
                (source.replace("ANCHOR = 'function read('", "ANCHOR = UNKNOWN"), {'list','keep'}),
                (source.replace("('A','list'", "('B','list'"), {'list','keep'}),
                (source.replace("'list': (*SOURCES,)", "'list': (), 'list': ()"), {'list','keep'}),
                ('# coding: utf-8\n'+source, {'list','keep'}),
                (source + '#'*131072, {'list','keep'})):
            with self.subTest(previous=old[:60]):
                prior = update(old)
                self.assertEqual(cases(prior,update(source)), expected)
        self.assertFalse(marker.exists())
        changed = update(source.replace('read(', 'lookup('))
        (self.repo/'app/current.ts').write_text('const current = 2;')
        self.assertEqual(cases(changed, update(source)), {'list','keep'})

    def test_python_caller_is_one_complete_definition_without_importing_the_module(self):
        anchor = 'def bundle('
        body = '@check\ndef bundle(\n    path,\n):\n    return path.with_suffix(".json")\n'
        adjacent = 'class Other:\n    def bundle(self): pass\n'
        module = 'raise RuntimeError()\nlabel = "def bundle("\n' + body + adjacent
        self.assertEqual(dev.excerpt(module, anchor), body)
        self.assertEqual(dev.excerpt(module + 'async def bundle(): pass\n', anchor), '')
        self.assertEqual(dev.excerpt(adjacent, anchor), '')
        self.assertEqual(dev.excerpt(module + 'def missing(', anchor), '')

    def test_python_branch_includes_every_cli_arm_but_ignores_strings_and_ambiguous_routes(self):
        anchor = 'if args.dev_kit:'
        body = ('    if args.dev_kit:\n        development()\n'
                '    elif args.release:\n        release(standalone)\n'
                '    else:\n        local()\n')
        script = ('raise RuntimeError()\nlabel = """\nif args.dev_kit:\n"""\n'
                  'if __name__ == "__main__":\n' + body + '    cleanup()\n')
        self.assertEqual(dev.excerpt(script, anchor), body)
        self.assertEqual(dev.excerpt(script + body, anchor), '')
        self.assertEqual(dev.excerpt(script + 'if incomplete:', anchor), '')
        self.assertEqual(dev.excerpt(script, 'if args.release:'), '')

    def test_markup_caller_requires_the_full_aligned_block_and_tracks_only_its_body(self):
        path = 'app/other.ts'
        marks = ('<Show when={choice()} keyed>', '</Show>')
        self.enterContext(patch.object(dev, 'CALLERS', {'list': ((path, marks),)}))

        def update(text):
            (self.repo / path).write_text(text)
            self.git('add', path)
            self.git('commit', '-qm', 'update view')
            return self.git('rev-parse', 'HEAD')

        block = '  <Show when={choice()} keyed>\n    <Show when={nested()}>\n      {view()}\n    </Show>\n  </Show>\n'
        first = update('before\n' + block + 'after\n')
        job = dev.context(dev.plan('first', first, [], since=self.rev))['list']
        self.assertIn(block, job[2])
        self.assertNotIn(path, job[-1])
        next_rev = update(block + '<Other />\n')
        with self.assertRaisesRegex(Halt, 'no changed'):
            dev.plan('outside', next_rev, [], since=first)
        changed = block.replace('view()', 'edit()')
        current = update(changed)
        fresh = dev.context(dev.plan('changed', current, [], since=next_rev))
        self.assertEqual(list(fresh), ['list'])
        self.assertIn(changed, fresh['list'][2])
        for incomplete in (block + block, block.removesuffix('  </Show>\n'),
                           block.removesuffix('  </Show>\n') + '  <Other />\n  </Show>\n',
                           block.replace('  <Show when={choice()}', '  // <Show when={choice()}')):
            self.assertEqual(dev.excerpt(incomplete, marks), '')

    def test_incremental_selection_tracks_full_task_records_without_reassigning_neighbors(self):
        from ledger import catalog
        self.groups[:] = [('A','list','列表',('app/list.ts',)), ('B','keep','不变',('app/current.ts',))]
        doc = self.repo/'docs/product/catalog.json'
        doc.parent.mkdir(parents=True)
        task = dict(id='A', title='列表', priority='P0', dependencies=[], status='部分完成',
                    next='翻页', acceptance='保留选择', requirement='保存', platforms='Web',
                    feature='FTR-EXAMPLE', limits='首版', value='可继续', source='设计', evidence=[])
        def write():
            doc.write_text(json.dumps(dict(delivery=dict(tasks=[task, other], resume={}),features=[])))
            self.git('add','docs')
            self.git('commit','-qm','catalog')
            return self.git('rev-parse','HEAD')
        other = dict(task, id='B')
        before = write()
        with patch.object(dev, 'catalog', catalog):
            for field in ('limits','source','value','evidence','requirement'):
                task[field] = ['实测'] if field == 'evidence' else '新范围'
                head = write()
                with self.subTest(field=field):
                    batch = dev.plan('delta', head, [], since=before)
                    self.assertEqual(batch.topics, ['A'])
                    self.assertEqual(list(dev.context(batch)), ['list'])
                    with self.assertRaisesRegex(Halt,'no changed'):
                        dev.plan('other', head, ['B'], since=before)
                before = head

    def test_selection_waits_for_dependencies_and_respects_source_ownership(self):
        for ready, status in [('dependencies','部分完成'),('environment','部分完成'),
                              ('ready','待验证'),('ready','验收失败'),('ready','待分析')]:
            with self.subTest(status=status, ready=ready), self.assertRaises(Halt):
                dev.selected([dict(self.rows[0],ready=ready,status=status)],['A'])
        with self.assertRaises(Halt):
            dev.plan('extra',self.rev,['A','B'])
        with patch.object(dev, 'SOURCE_BYTES', 34), self.assertRaises(Halt):
            dev.plan('overflow',self.rev,['A'])
        self.groups.append(('A','second','不得重复派工',('app/list.ts',)))
        with self.assertRaises(Halt):
            dev.plan('overlap',self.rev,[])

    def test_invalid_group_does_not_block_planning_other_topics(self):
        self.rows.append(dict(self.rows[0],id='B'))
        self.groups.append(('B','missing','缺少文件',('app/gone.ts',)))
        groups, issues = dev.available(self.rev,self.rows)
        self.assertEqual(set(issues), {'B'})
        self.assertEqual(set(groups), {'list'})
        self.assertEqual(dev.plan('other',self.rev,[]).topics, ['A'])
        with self.assertRaises(Halt):
            dev.plan('mixed',self.rev,['A','B'])

    def test_registry_reuse_is_by_content_and_limited_to_one_history_selection(self):
        from test_development_summary import inbox
        self.groups[:] = [('A', 'list', '列表', ('app/list.ts',)), ('A', 'keep', '选中', ('app/current.ts',))]
        registry = self.repo / dev.proposal_changes.REGISTRY
        registry.parent.mkdir(parents=True)
        original = f'IMPLEMENTATION = {tuple(self.groups)!r}\nCALLERS = {{}}\n'
        registry.write_text(original)
        self.git('add', '.')
        history = []
        for case in ('list', 'keep'):
            self.git('commit', '-qm', case, '--allow-empty')
            path = self.root / (case + '.json')
            path.write_text(json.dumps(dict(inbox(case, ('A', case, 'covered', 'covered')),
                                            revision=self.git('rev-parse', 'HEAD'))))
            history.append(path)
        updated = original.replace('列表', '新列表')
        registry.write_text(updated)
        self.git('commit', '-qam', 'change only the list goal')
        head = self.git('rev-parse', 'HEAD')
        pair = b''.join(self.git('rev-parse', rev + ':' + dev.proposal_changes.REGISTRY).encode() + b'\n'
                        for rev in (head + '~', head))
        with patch.object(dev.proposal_changes, 'inputs', wraps=dev.proposal_changes.inputs) as parse, \
                patch.object(subprocess, 'check_output', wraps=subprocess.check_output) as git:
            for name in ('first', 'again'):
                self.assertEqual(dev.plan(name, head, [], prior=history).cases, ['list'])
            self.assertEqual([call.args[0] for call in parse.call_args_list], [original, updated] * 2)
        reads = [(c.args[0][2], c.kwargs.get('input')) for c in git.call_args_list
                 if c.args[0][:2] == ['git', 'cat-file']]
        self.assertEqual(reads, [('--batch-check', pair), ('--batch', pair)] * 2)

    def test_history_keeps_changes_since_each_visit_and_freezes_only_the_selected_names(self):
        from test_development_summary import inbox
        self.groups[:] = [('A','list','列表',('app/list.ts',)), ('A','keep','选中',('app/current.ts',))]
        first, second = self.root/'earlier.json', self.root/'later.json'
        first.write_text(json.dumps(dict(inbox('earlier',('A','list','covered','covered'),
                                               ('A','keep','implement','assemble')), revision=self.rev)))
        (self.repo/'app/list.ts').write_text('const value = 3;\n')
        self.git('commit','-qam','list changed between visits')
        middle = self.git('rev-parse','HEAD')
        second.write_text(json.dumps(dict(inbox('later',('A','keep','blocked','blocked')), revision=middle)))
        self.git('commit','-q','--allow-empty','-m','no production change')
        head = self.git('rev-parse','HEAD')
        args = ['--prior-inbox',str(first),'--prior-inbox',str(second)]
        with patch('cli.declare', side_effect=self.registry.put), patch('cli.N',self.repo), \
                patch('cli.Registry',return_value=self.registry), patch('cli.display') as output:
            cli.main(['queue','history','--develop',*args])
        selection = output.call_args.args[0]
        self.assertEqual(selection['unchanged'], {
            'keep':dict(name='later', task='A', develop='blocked', revision=middle)})
        self.assertEqual(selection['cases'], ['list'])
        self.assertEqual(selection['workload']['groups'], 1)
        with patch('cli.declare') as declare, patch('cli.N',self.repo):
            for command in (['plan', *args], ['queue','bad',*args],
                            ['queue','bad','--develop','--since',self.rev,*args],
                            ['queue','bad','--develop','--case','keep',*args]):
                with self.assertRaises(Halt):
                    cli.main(command)
            declare.assert_not_called()
        for invalid in ([second, first], [first, first]):
            with self.assertRaises(Halt):
                dev.plan('invalid',head,[],prior=invalid)
        first.unlink()
        second.unlink()
        batch = self.registry.load('history')
        dev.resolve(batch)
        self.assertEqual(list(dev.context(batch)), ['list'])
        self.assertNotIn('earlier',batch.record())
        self.assertEqual(inspect_batch('history',db=self.db,root=self.root,summary=True)['receipts']['received'],0)

    def test_prior_reply_must_match_the_owner_and_cannot_hide_a_missing_retry(self):
        from test_development_summary import inbox
        first, second = self.root/'first.json', self.root/'second.json'
        def put(path, task, decision, step):
            row = inbox(path.stem,(task,'list',decision,step))
            path.write_text(json.dumps(dict(row,revision=self.rev)))
        put(first,'A','implement','assemble')
        with self.assertRaisesRegex(Halt,'no changed'):
            dev.plan('unchanged',self.rev,[],prior=[first])
        put(second,'A',None,'blocked')
        self.assertEqual(dev.plan('retry',self.rev,[],prior=[first,second]).cases,['list'])
        put(second,'B','covered','covered')
        self.assertEqual(dev.plan('renamed',self.rev,[],prior=[second]).cases,['list'])
        self.assertEqual(dev.plan('unknown',self.rev,[],cases=['list']).cases,['list'])
        second.write_text('{"untrusted_drafts":[]}')
        with self.assertRaises(Halt):
            dev.plan('bad',self.rev,[],prior=[second])

    def test_named_retry_keeps_whole_topic_checks_and_only_prepares_its_own_source(self):
        self.groups[:] = [('A','list','列表',('app/list.ts',)), ('A','keep','不变',('app/current.ts',))]
        with patch('cli.declare', side_effect=self.registry.put), patch('cli.N', self.repo), \
                patch('cli.Registry', return_value=self.registry), patch('cli.display') as output:
            cli.main(['queue','retry','--develop','--case','keep','--case','keep'])
        registration = output.call_args.args[0]
        self.assertEqual(registration['cases'], ['keep'])
        self.assertNotIn('master_check', registration)
        self.assertGreaterEqual(registration['queue_seconds'], 0)
        self.assertEqual(output.call_args.args[0]['workload'], dict(groups=1,tasks=1,by_task={'A':{'groups':1}}))
        batch = self.registry.load('retry')
        self.assertNotIn('cases', json.loads(self.batch.record()))
        self.assertEqual(batch.cases, ['keep'])
        dev.resolve(batch)
        for changed in ((), ('list',), ('list','keep')):
            with self.subTest(changed=changed), self.assertRaises(Halt):
                dev.resolve(replace(batch, cases=changed))
        with patch('field_intake.preflight') as prepare:
            flow = dev.Development(batch,self.registry).flow
            self.assertEqual(flow.states(), {'keep':'ready'})
            self.assertEqual(prepare.call_args.args[-1], {'app/current.ts'})
        report = inspect_batch('retry',db=self.db,root=self.root)
        self.assertEqual(report['cases'], ['keep'])
        self.assertEqual([row['case'] for row in report['items']], ['keep'])
        self.groups[0] = ('A','list','缺少文件',('app/gone.ts',))
        with self.assertRaises(Halt):
            dev.plan('missing',self.rev,[],cases=['keep'])

    def test_named_retry_never_expands_or_silently_drops_an_invalid_selection(self):
        self.rows.append(dict(self.rows[0],id='B'))
        self.groups[:] = [('A','list','列表',('app/list.ts',)), ('B','keep','不变',('app/current.ts',))]
        (self.repo/'app/list.ts').write_text('const value = 4;\n')
        self.git('commit','-qam','one changed group')
        head = self.git('rev-parse','HEAD')
        full = dev.plan('both',head,[],cases=['list','keep'])
        self.assertEqual(full.cases, ['keep','list'])
        self.assertEqual(full.topics, ['A','B'])
        with self.assertRaises(Halt):
            dev.resolve(replace(full,cases=()))
        delta = dev.plan('delta',head,[],since=self.rev,cases=['list'])
        self.assertEqual(list(dev.context(delta)), ['list'])
        for options in (dict(cases=['list','absent']), dict(cases=['app/list.ts']),
                        dict(cases=['list','keep'],since=self.rev), dict(cases='list')):
            with self.subTest(options=options), self.assertRaises(Halt):
                dev.plan('invalid',head,[],**options)
        with self.assertRaises(Halt):
            dev.plan('outside',head,['A'],cases=['keep'])
        with self.assertRaises(Halt):
            cli.main(['queue','other','--case','list'])
        with self.assertRaises(ValueError):
            Plan('regression',head,cases=['list']).record()

    def test_pinned_contract_and_no_approval_authority(self):
        dev.resolve(self.batch)
        self.assertEqual(self.batch.topics, ['A'])
        with self.assertRaises(Halt):
            self.registry.put(Plan('downstream',self.rev,after=[self.batch.name]))
        for change in (dict(linux=True),dict(observation='field'),dict(topics=[]),
                       dict(after=['field']),dict(workers=2),dict(contract='')):
            with self.subTest(change=change), self.assertRaises(ValueError):
                replace(self.batch,**change).record()
        with patch.object(dev, 'architecture_base', return_value='c'*40), self.assertRaises(Halt):
            dev.resolve(self.batch)
        self.groups[0] = ('A','list','changed goal',tuple(self.sources))
        with self.assertRaises(Halt):
            dev.resolve(self.batch)

    def test_no_tests_commands_or_unmatched_changes(self):
        edit = self.answer['edits'][0]
        for change in (dict(decision='test'), dict(decision='covered'), dict(command='ignored'),
                       dict(edits=[]), dict(edits=[dict(edit,old='absent')]),
                       dict(edits=[dict(edit,new=edit['old'])]), dict(edits=[dict(edit,file='test.ts')]),
                       dict(edits=[dict(edit,extra='ignored')])):
            with self.subTest(change=change), self.assertRaises(Invalid):
                dev.validate(dict(self.answer,**change),self.sources)

    def inspect(self, key=None, **options):
        return inspect_batch(self.batch.name,key,db=self.db,root=self.root,**options)

    def test_preview_only_shows_final_changes_and_preserves_utf8_and_missing_newlines(self):
        from proposal_inbox import preview
        source = {'a.ts':'中文\r\nold', 'b.ts':'unchanged'}
        edits = [dict(file='a.ts', old='old', new='intermediate'),
                 dict(file='b.ts', old='unchanged', new='placeholder'),
                 dict(file='a.ts', old='intermediate', new='final'),
                 dict(file='b.ts', old='placeholder', new='unchanged')]
        proposal = dict(self.answer, edits=edits)
        changes = dev.checked_changes(proposal, source)
        result = preview(proposal, source, changes)
        self.assertEqual(result['files'], [dict(path='a.ts', before_sha256=digest('中文\r\nold'.encode()),
            after_sha256=digest('中文\r\nfinal'.encode()), lines=['@@ -1,2 +1,2 @@\n',' 中文\r\n','-old','+final'])])
        self.assertEqual(source, {'a.ts':'中文\r\nold', 'b.ts':'unchanged'})
        for decision in ('blocked','covered'):
            other = dict(decision=decision, finding='why', check='how')
            self.assertEqual(preview(other, source, dev.checked_changes(other, source)),
                             dict(finding='why', check='how', files=[]))

    def test_overlapping_anchor_and_total_response_budget(self):
        anchor = dict(file='demo',old='aa',new='b')
        with self.assertRaises(Invalid):
            dev.validate(dict(self.answer,edits=[anchor]),{'demo':'aaa'})
        edits = [dict(file='demo',old=k*1850,new=k*1849) for k in ('x','y')]
        material = {'demo': ''.join(e['old'] for e in edits)}
        with self.assertRaises(Invalid):
            dev.validate(dict(self.answer,edits=edits),material)
        body = dev.prompt(dev.context(self.batch)['list'])
        self.assertIn(str(dev.DRAFT_LIMIT),body)

    def test_mixed_results_never_hide_valid_receipts_or_publish_scheduler_errors(self):
        from proposal_inbox import checked_answer
        for state, value in [('ready',dict(type='Exception',reason='private')),
                             ('running',dict(type='RuntimeError',reason='Invalid')),
                             ('blocked',dict(stop='private')), ('stale',{})]:
            row = dict(role='develop',state=state,result=json.dumps(value))
            self.assertIsNone(checked_answer(row,self.batch,'list',set(),self.root))
            with self.assertRaises(Halt):
                checked_answer(dict(row,state='done'),self.batch,'list',set(),self.root)
            with self.assertRaises(Halt):
                checked_answer(dict(row,result='{"receipt":"fake"}'),self.batch,'list',set(),self.root)

    def test_named_development_reserves_only_idle_preparation_threads(self):
        from station import Station
        from adaptive import Admission
        from types import SimpleNamespace
        import threading

        for enabled, resume, busy in ((True,False,False), (True,True,False), (False,False,False),
                                      (True,False,True)):
            station = Station(self.registry)
            if enabled:
                station.fleet.admission = Admission()
            sample = SimpleNamespace(idle_cores=3., process_room=10,
                                     read=Mock(return_value=(.91 if busy else .1, 3 << 30)))
            reserved = enabled and not resume
            clock = iter([1, 1.25, 4, 6.5] if reserved else [4, 6.5])
            out, log = StringIO(), StringIO()
            picked = []
            def stop_before_dispatch(*args, paired, recheck):
                self.assertEqual(paired is not None, reserved)
                self.assertEqual(callable(recheck), reserved and busy)
                picked.append(paired is not None and recheck is None)
                if paired:
                    self.assertNotEqual(threading.get_ident(), paired.submit(threading.get_ident).result(3))
                raise Halt('no model work in the test')
            with self.subTest(enabled=enabled,resume=resume,busy=busy), \
                    patch('model_session.provider.locked', return_value=False), \
                    patch('station.scoped'), patch('station.Registry', return_value=self.registry), \
                    patch('station.exclusive'), patch('field_intake.preflight', side_effect=stop_before_dispatch), \
                    patch('load_sample.Sampler', return_value=sample), \
                    patch.object(dev, 'time', SimpleNamespace(monotonic=lambda: next(clock))), \
                    redirect_stdout(out), redirect_stderr(log):
                with self.assertRaisesRegex(Halt, 'no model work'):
                    station.run([self.batch.name], resume=resume, seconds=8)
                self.assertEqual(picked, [enabled and not resume and not busy])
                self.assertFalse(station.checks)
                self.assertEqual(sample.read.call_count, 2 if reserved else 0)
                self.assertEqual(out.getvalue(), '')
                expected = dict(mode='parallel' if picked[0] else 'serial', state='failed', seconds=2.5,
                                blocked_by=['not_reserved'] if not reserved else ['cpu'] if busy else [],
                                sample=dict(seconds=.25, cpu=.91 if busy else .1, idle_cores=3.,
                                            available_bytes=3 << 30, process_room=10) if reserved else None)
                line, = log.getvalue().splitlines()
                self.assertTrue(line.startswith('development preflight '))
                self.assertEqual(json.loads(line.removeprefix('development preflight ')), expected)

    def test_busy_preflight_can_recover_on_a_fresh_interval_without_losing_the_first_sample(self):
        from types import SimpleNamespace
        from adaptive import TTL
        sample = SimpleNamespace(idle_cores=2., process_room=10, read=Mock(side_effect=[
            None, (.95, 3 << 30), (.10, 3 << 30), (.22, 1 << 30), (.47, 3 << 30)]))
        clock = iter([1, 1.25, 2, 2+TTL, 5+TTL, 8+TTL, 12+TTL])
        def check(*args, paired, recheck):
            self.assertIsNotNone(paired)
            self.assertFalse(recheck(lambda: False), "an old idle sample cannot admit the worker")
            self.assertFalse(recheck(lambda: False), "a fresh low-memory sample must keep the worker waiting")
            self.assertTrue(recheck(lambda: False))
            return {"master": {"report": "generated"}, "worker": {"report": "generated"}}
        log = StringIO()
        with patch('field_intake.preflight', side_effect=check), patch('load_sample.Sampler', return_value=sample), \
                patch.object(dev, 'time', SimpleNamespace(monotonic=lambda: next(clock))), redirect_stderr(log):
            flow = dev.Development(self.batch, self.registry, paired=object()).flow
        self.assertEqual(flow.states(), {'list':'ready'})
        row = json.loads(log.getvalue().removeprefix('development preflight '))
        self.assertEqual(row['mode'], 'staggered')
        self.assertEqual(row['blocked_by'], ['cpu'])
        self.assertEqual(row['sample']['cpu'], .95)
        self.assertEqual(row['resample'], dict(count=3, blocked_by=[],
            sample=dict(seconds=3, cpu=.47, idle_cores=2., available_bytes=3 << 30, process_room=10)))

    def test_recovery_during_master_completion_does_not_report_an_early_worker(self):
        from types import SimpleNamespace
        clock = iter([1, 1.25, 2, 5, 6])
        sample = SimpleNamespace(idle_cores=2., process_room=10, read=Mock(side_effect=[
            None, (.95, 3 << 30), (.10, 3 << 30)]))
        def check(*args, paired, recheck):
            self.assertFalse(recheck(lambda: True))
            raise Halt('failed master')
        log = StringIO()
        with patch('field_intake.preflight', side_effect=check), patch('load_sample.Sampler', return_value=sample), \
                patch.object(dev, 'time', SimpleNamespace(monotonic=lambda: next(clock))), redirect_stderr(log):
            with self.assertRaisesRegex(Halt, 'failed master'):
                dev.Development(self.batch, self.registry, paired=object())
        row = json.loads(log.getvalue().removeprefix('development preflight '))
        self.assertEqual((row['mode'], row['state']), ('serial', 'failed'))
        self.assertEqual(row['resample']['blocked_by'], [])

    def test_preflight_log_is_not_an_approval_or_a_dependency(self):
        with patch('field_intake.preflight'), redirect_stderr(StringIO()) as log:
            flow = dev.Development(self.batch, self.registry).flow
            self.assertEqual(flow.states(), {'list':'ready'})
        note = json.loads(log.getvalue().removeprefix('development preflight '))
        self.assertEqual(note['state'], 'returned')
        self.assertGreaterEqual(note['seconds'], 0)
        self.assertEqual(set(note['context']), {'list'})
        self.assertEqual(note['context']['list']['files'], 2)
        self.assertNotIn('const value', log.getvalue())
        with patch('field_intake.preflight'), redirect_stderr(StringIO()) as log, \
                patch.object(dev, 'snapshot', side_effect=[None, Halt('moved')]), patch.object(dev, 'Flow') as pool:
            with self.assertRaisesRegex(Halt, 'moved'):
                dev.Development(self.batch, self.registry)
            pool.assert_not_called()
            self.assertEqual(json.loads(log.getvalue().removeprefix('development preflight '))['state'], 'returned')
        with patch('field_intake.preflight', side_effect=Halt('first failure')), \
                redirect_stderr(Mock(write=Mock(side_effect=BrokenPipeError))):
            with self.assertRaisesRegex(Halt,'first failure'):
                dev.Development(self.batch,self.registry)

    def test_development_prefers_serial_on_incomplete_or_stale_resource_samples(self):
        from types import SimpleNamespace
        from adaptive import TTL
        def decide(*, reading=(.50, 2 << 30), idle=2, room=2, age=1, blocked=None, observation=None):
            sample = SimpleNamespace(idle_cores=idle, process_room=room, read=lambda now: reading)
            with patch('development.time.monotonic', return_value=age):
                return dev.paired_checks(sample, 0, blocked=blocked, observation=observation)
        self.assertTrue(decide())
        for condition in (dict(reading=None), dict(reading=(.71, 4 << 30)), dict(reading=(.2, (2 << 30)-1)),
                          dict(idle=1.99), dict(room=1), dict(room=None), dict(age=TTL), dict(age=0)):
            with self.subTest(**condition):
                self.assertFalse(decide(**condition))
        for condition, expected, observed in (
                (dict(reading=None), ['missing_sample'], dict(seconds=1)),
                (dict(age=TTL), ['sample_age'], dict(seconds=TTL)),
                (dict(reading=(.8,0), idle=1, room=0), ['cpu','idle_cores','memory','process_room'],
                 dict(seconds=1, cpu=.8, idle_cores=1, available_bytes=0, process_room=0)),
                (dict(reading=(.70000001,0), idle=1, room=None), ['cpu','idle_cores','memory','process_room'],
                 dict(seconds=1, cpu=.70000001, idle_cores=1, available_bytes=0, process_room=None))):
            blocked = []
            observation = {}
            self.assertFalse(decide(**condition, blocked=blocked, observation=observation))
            self.assertEqual(blocked, expected)
            self.assertEqual(observation, observed)

    def prepare_registration(self):
        from ledger import snapshot
        (self.root / 'locks').mkdir(exist_ok=True)
        for module in ('station', 'assessment_gate', 'prepare_ahead'):
            self.enterContext(patch(module+'.I', self.root))
        self.enterContext(patch('station.Registry', return_value=self.registry))
        self.enterContext(patch('station.snapshot', lambda db=self.db: snapshot(db)))
        self.enterContext(patch('station.scoped', side_effect=dev.resolve))
        self.enterContext(patch('cli.N', self.repo))
        self.enterContext(patch('cli.Registry', return_value=self.registry))

    def record_check(self, cmd, *, cwd, env, out, timeout):
        _, seat, *paths = cmd
        self.assertEqual(cwd, self.repo)
        self.assertEqual(env['BASE'], 'a'*40)
        self.assertEqual(paths, [*sorted(self.sources), 'docs/product/catalog.json'])
        folder = self.root/'plans'/seat
        folder.mkdir(parents=True)
        data = dict.fromkeys(('direct','consumers','components','contracts','features','tasks'), [])
        (folder/'work-sha').write_text(self.rev)
        (folder/'plan').write_text('plan '+env['BASE']+' -> worktree  0.1s\n'+json.dumps(data))
        (folder/'audit').write_text('工作树 '+self.rev+' 基线 '+env['BASE']+' 0.1s\n本次检查退出码 2')
        reports = {k:digest((folder/k).read_bytes()) for k in ('plan','audit')}
        (folder/'scope').write_text(json.dumps(dict(seat=seat,paths=paths,reports=reports)))
        return 0

    def test_queue_master_is_scoped_and_worker_remains_independent_on_resume(self):
        self.prepare_registration()
        with patch('matrix.run_logged', side_effect=self.record_check) as check, redirect_stdout(StringIO()) as output:
            with self.assertRaisesRegex(Halt, 'requires queue --develop'):
                cli.main(['queue', 'early', '--prepare-master'])
            cli.main(['queue', 'early', '--develop', '--prepare-master'])
            result = json.loads(output.getvalue())
            self.assertTrue(result['master_prepared'])
            master = result['master_check']
            self.assertEqual(master['report'], 'generated')
            self.assertEqual(master['report_seconds'], {'plan': .1, 'audit': .1})
            self.assertGreaterEqual(master['seconds'], 0)
            self.assertGreaterEqual(result['queue_seconds'], master['seconds'])
            self.assertEqual(result['workload'], dict(groups=1,tasks=1,by_task={'A':{'groups':1}}))
            self.assertEqual(set(result['context']), {'list'})
            self.assertEqual(result['context']['list']['files'], len(self.sources))
            self.assertGreater(result['context']['list']['bytes_left'], 0)
            self.assertEqual(check.call_count, 1)
            self.assertEqual(check.call_args.args[0][1], 'early-master')
            self.assertEqual(check.call_args.kwargs['out'], 2)
            with self.assertRaisesRegex(Halt, 'fresh batch'):
                cli.main(['queue','early','--develop','--prepare-master'])
            self.assertEqual(check.call_count, 1)
        batch = self.registry.load('early')
        from prepare_ahead import single_development
        self.assertEqual(single_development(self.registry, ['series']), 'series')
        self.assertIsNone(single_development(self.registry, ['early']))
        with patch('matrix.run_logged', return_value=1) as fail, patch.object(dev, 'Flow') as build:
            with self.assertRaises(subprocess.CalledProcessError):
                dev.Development(batch, self.registry)
            self.assertEqual(fail.call_args.args[0][1], 'early-worker')
            build.assert_not_called()
        def reports():
            with redirect_stderr(StringIO()) as log:
                dev.Development(batch, self.registry)
            note = json.loads(log.getvalue().removeprefix('development preflight '))
            self.assertEqual(note['context'], result['context'])
            seats = note['seats']
            self.assertEqual(set(seats), {'master', 'worker'})
            self.assertTrue(all(row['seconds'] >= 0 for row in seats.values()))
            for seat in seats.values():
                self.assertEqual(seat['report_seconds'], {'plan': .1, 'audit': .1})
            return [seats[k]['report'] for k in ('master', 'worker')]

        with patch('matrix.run_logged', side_effect=self.record_check) as check:
            self.assertEqual(reports(), ['reused', 'generated'])
            self.assertEqual(reports(), ['reused', 'reused'])
            self.assertEqual([c.args[0][1] for c in check.call_args_list], ['early-worker'])
            for i, text in enumerate(('wrong-path', 'early-worker'), 1):
                marker = self.root/'plans/early-master/scope'
                marker.write_bytes(marker.read_bytes().replace(b'app/list.ts' if i==1 else b'early-master', text.encode()))
                self.assertIsNone(single_development(self.registry, ['early']))
                self.assertEqual(reports(), ['generated', 'reused'])
                self.assertEqual(check.call_args.args[0][1], 'early-master')
                saved = self.root/'logs/preflight-retries/early-master'/str(i)/'scope'
                self.assertIn(text.encode(), saved.read_bytes())
            self.assertEqual(check.call_count, 3)
            for report in ('plan','audit'):
                # A different timing still passes all format and version checks.
                path = self.root/'plans/early-master'/report
                path.write_bytes(path.read_bytes().replace(b'0.1s', b'0.2s'))
                dev.Development(batch, self.registry)
                self.assertEqual(check.call_args.args[0][1], 'early-master')
            self.assertEqual(check.call_count, 5)

    def test_queue_never_publishes_failed_or_superseded_master_inputs(self):
        from station import declare
        self.prepare_registration()
        for mode in ('failed', 'changed'):
            plan = replace(self.batch, name=mode)
            def prepare(*args, **kw):
                self.record_check(*args, **kw)
                if mode == 'failed':
                    return 1
                self.groups[0] = ('A', 'list', 'other goal', tuple(self.sources))
                return 0
            with patch('matrix.run_logged', side_effect=prepare):
                with self.assertRaises(subprocess.CalledProcessError if mode == 'failed' else Halt):
                    declare(plan, prepare_master=True)
            with self.assertRaisesRegex(Halt, 'unknown plan'):
                self.registry.load(mode)
            self.assertTrue((self.root/'plans'/(mode+'-master')/'audit').is_file())
            self.assertFalse((self.root/'plans'/(mode+'-worker')).exists())
        self.groups[0] = ('A','list','列表与选中项保持一致',tuple(self.sources))
        with self.assertRaisesRegex(Halt, 'fresh batch'):
            declare(replace(self.batch, name='failed'))

    def test_only_registered_implementation_can_resume_with_existing_preflight(self):
        from ledger import snapshot
        from station import declare
        (self.root / 'locks').mkdir(exist_ok=True)
        other = replace(self.batch, name='unclaimed')
        for plan in (self.batch, other):
            (self.root / 'plans' / (plan.name + '-worker')).mkdir(parents=True)
        with patch('station.I', self.root), patch('station.Registry', return_value=self.registry), \
                patch('station.scoped'), patch('station.snapshot', lambda: snapshot(self.db)):
            declare(self.batch)
            with self.assertRaisesRegex(Halt, 'fresh batch'):
                declare(other)
            declare(replace(other, name='unclaimed-new'))
        self.assertEqual(self.registry.load(self.batch.name).record(), self.batch.record())

    def test_registered_and_running_summary_use_the_same_selection(self):
        (self.repo/'app/list.ts').write_text('const value = 2;\n')
        self.git('commit','-qam','change selection')
        head = self.git('rev-parse','HEAD')
        batch = dev.plan('filtered',head,[],since=self.rev,cases=['list'])
        self.registry.put(batch)
        for step in ('registered','open'):
            if step == 'open':
                with patch('field_intake.preflight'):
                    dev.Development(batch,self.registry)
            view = inspect_batch('filtered',db=self.db,root=self.root,summary=True)
            self.assertEqual(view['state'],step)
            self.assertEqual(view['since'],self.rev)
            self.assertEqual(view['cases'],['list'])

    def test_registered_summary_precedes_dispatch_without_creating_a_run(self):
        from development_summary import render, summarize
        from ledger import snapshot
        def counts():
            with snapshot(self.db) as db:
                return {table:db.execute('SELECT count(*) FROM '+table).fetchone()[0]
                        for table in ('flow_run','flow_node','job','event') if db.execute(
                            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", (table,)).fetchone()}
        before = counts()
        with patch('field_intake.preflight') as prepare, patch('development.send') as send:
            registered = self.inspect(summary=True)
        self.assertEqual(counts(), before)
        prepare.assert_not_called()
        send.assert_not_called()
        self.assertEqual(registered['state'],'registered')
        self.assertEqual(registered['next_counts'], {'await-dispatch':1})
        self.assertIsNone(registered['timing'])
        with patch('development_summary.catalog_progress',return_value=dict(verified=1,total=2,pending=1)):
            result = summarize(registered,[])
        self.assertIn('尚未派发',render(result))
        self.assertEqual(result['totals']['received'],0)
        self.assertEqual(result['receipts']['missing'], {'A':['list']})
        self.assertEqual(result['totals']['registered'],1)
        for kw in ({}, {'diffs':True}, {'drafts':True}, {'summary':True,'key':'list'}):
            self.assertRaises(Halt,self.inspect,**kw)
        (self.repo/'app/list.ts').write_text('changed')
        self.assertRaises(Halt,self.inspect,summary=True)
        self.git('restore','app/list.ts')
        with patch('field_intake.preflight'):
            dev.Development(self.batch,self.registry)
        live = self.inspect(summary=True)
        self.assertEqual(live,self.inspect())
        self.assertEqual(live['state'],'open')
        self.assertEqual(live['next_counts'], {'await-developer':1})
        with self.registry.pool.transaction() as db:
            db.execute("DELETE FROM flow_run WHERE name=?", (self.batch.name,))
        self.assertRaises(Halt,self.inspect,summary=True)

    def test_receipts_group_only_complete_selected_tasks_before_the_slowest_reply(self):
        from proposal_inbox import receipt_progress
        rows = [
            dict(task='B', case='image', develop='implement', next='assemble'),
            dict(task='A', case='search', develop='implement', next='assemble'),
            dict(task='B', case='gallery', develop=None, next='await-developer'),
            dict(task='A', case='filter', develop='blocked', next='blocked'),
            dict(task='C', case='books', develop='covered', next='covered'),
            dict(task='A', case='open', develop='implement', next='assemble'),
        ]
        expected = dict(received=5, complete_tasks=['A','C'], missing={'B':['gallery']},
                        preview={'A':['open','search']})
        self.assertEqual(receipt_progress(rows), expected)
        self.assertEqual(receipt_progress(rows[::-1]), expected)
        rows[2].update(develop='covered', next='covered')
        self.assertEqual(receipt_progress(rows), dict(received=6, complete_tasks=['A','B','C'], missing={},
                         preview={'A':['open','search'], 'B':['image']}))

    def test_receipt_window_uses_the_last_group_of_each_task_and_one_batch_clock(self):
        import sqlite3
        from proposal_inbox import receipt_timing
        connection = sqlite3.connect(':memory:')
        self.addCleanup(connection.close)
        connection.executescript("""
            CREATE TABLE flow_plan(name, created);
            CREATE TABLE flow_node(id, run);
            CREATE TABLE job(id, attempt);
            CREATE TABLE event(id, at, state, attempt);
            INSERT INTO flow_plan VALUES ('work', 100);
            INSERT INTO flow_node VALUES ('work:a','work'),('work:b','work'),('work:c','work'),('other:a','other');
            INSERT INTO job VALUES ('work:a',1),('work:b',1),('work:c',2),('other:a',1);
            INSERT INTO event VALUES ('other:a',0,'running',1),('work:a',104,'ready',0),
                ('work:a',110,'running',1),('work:b',110,'running',1),('work:c',111,'running',1),
                ('work:a',113,'done',1),('work:b',115,'ready',1),('work:c',116,'ready',1),
                ('work:c',116,'running',2),('work:b',117,'running',1),('work:b',124,'done',1),
                ('work:c',130,'done',2),('other:a',500,'done',1);
        """)
        items = [dict(case='c',task='B',develop='blocked'), dict(case='b',task='A',develop='covered'),
                 dict(case='a',task='A',develop='implement')]

        def timing():
            return receipt_timing(connection, 'work', items)

        self.assertEqual(timing(), dict(registered_to_first_claim_seconds=10,
                                        first_claim_to_last_reply_seconds=20, elapsed_seconds=30,
                                        ready_before_end_seconds={'A':6, 'B':0}))
        items[0]['develop'] = None
        self.assertIsNone(timing())
        items[0]['develop'] = 'blocked'
        for damage in ("UPDATE event SET at=123 WHERE at=130", "UPDATE event SET at='bad' WHERE at=110",
                       "DELETE FROM event WHERE at=117", "UPDATE job SET attempt=1 WHERE id='work:c'",
                       "DELETE FROM event WHERE at=124", "INSERT INTO event VALUES ('work:a',140,'done',1)"):
            with self.subTest(damage=damage):
                connection.execute(damage)
                self.assertIsNone(timing())
                connection.rollback()

    def test_real_queue_round_trip_reuses_one_preflight_and_never_executes_an_edit(self):
        self.groups[:] = [('A','list','列表',('app/list.ts',)), ('A','late','其他',('app/current.ts',))]
        self.batch = dev.plan('mixed',self.rev,['A'])
        self.registry.put(self.batch)
        self.answer['edits'] = self.answer['edits'][:1]

        def answer(repo, text, path, role):
            self.assertEqual(role, 'develop')
            if self.sources['app/current.ts'] in text:
                raise Halt('private error')
            self.assertIn(self.sources['app/list.ts'], text)
            path.write_text(json.dumps(self.answer))
            path.with_suffix('.meta.json').write_text(json.dumps(dict(role=role,exit=0,
                prompt_sha256=digest(text.encode()))))
            return self.answer

        with patch('field_intake.preflight') as prepare, patch('investigate.ask',side_effect=answer) as ask:
            flow = dev.Development(self.batch,self.registry).flow
            self.assertTrue(flow.elastic)
            flow.window = ProviderWindow(self.root / 'window')
            self.assertEqual(set(flow.actions), {'develop'})
            self.assertEqual(flow.max_depth, 0)
            flow.run()
            flow.run()
            self.assertEqual(flow.states(), {'list':'done','late':'blocked'})
            self.assertEqual(ask.call_count, 2)
            prepare.assert_called_once_with('mixed',self.repo,self.rev,'a'*40,set(self.sources),paired=None,recheck=None)
        for name, text in self.sources.items():
            self.assertEqual((self.repo/name).read_text(), text)
        public = self.inspect()
        self.assertEqual(public['next_counts'], {'assemble':1,'blocked':1})
        self.assertEqual(public['workload'], dict(groups=2, tasks=1, by_task={
            'A':dict(groups=2, next_counts={'assemble':1, 'blocked':1})}))
        self.assertEqual(self.inspect('late')['workload'], dict(groups=1, tasks=1, by_task={
            'A':dict(groups=1, next_counts={'blocked':1})}))
        self.assertEqual(public['receipts'], dict(received=1, complete_tasks=[], missing={'A':['late']}, preview={}))
        self.assertIsNone(public['timing'])
        self.assertNotIn('timing', self.inspect('list'))
        self.assertNotIn('receipts', self.inspect('list'))
        self.assertNotIn('untrusted_drafts',self.inspect('late')['items'][0])
        self.assertNotIn('private',json.dumps(public))
        self.assertEqual(self.inspect('list')['items'][0]['untrusted_drafts']['develop'],self.answer)
        with patch('development.context', wraps=dev.context) as load:
            grouped = self.inspect(drafts=True)
            load.assert_called_once_with(self.batch)
        self.assertEqual(grouped['next_counts'], public['next_counts'])
        self.assertEqual(grouped['workload'], public['workload'])
        late, ready = grouped['items']
        self.assertNotIn('untrusted_drafts',late)
        self.assertEqual((ready['risk'],ready['paths']), (4,['app/list.ts']))
        self.assertEqual(ready['untrusted_drafts']['develop'], self.answer)
        with patch('development.send', side_effect=AssertionError):
            diffs = self.inspect(diffs=True)
        self.assertEqual(diffs['workload'], public['workload'])
        self.assertEqual(diffs['receipts'], public['receipts'])
        self.assertEqual(grouped['receipts'], public['receipts'])
        self.assertEqual(diffs['next_counts'], public['next_counts'])
        self.assertNotIn('untrusted_preview', json.dumps([public,grouped,diffs['items'][0]]))
        self.assertNotIn('untrusted_drafts', json.dumps(diffs))
        self.assertNotIn('private error', json.dumps(diffs))
        preview = diffs['items'][1]['untrusted_preview']
        self.assertEqual(preview['finding'], self.answer['finding'])
        self.assertEqual(preview['files'][0]['lines'], ['@@ -1 +1 @@\n','-const value = 1;\n','+const value = 2;\n'])
        self.assertEqual((self.repo/'app/list.ts').read_text(), self.sources['app/list.ts'])
        with self.assertRaises(Halt):
            self.inspect('list',diffs=True)
        with self.assertRaises(Halt):
            self.inspect(drafts=True,diffs=True)
        with self.assertRaises(Halt):
            self.inspect('list',drafts=True)
        source = self.repo / 'app/list.ts'
        source.write_bytes(b'changed')
        self.assertEqual(self.inspect()['next_counts'],{'inactive':2})
        self.assertIsNone(self.inspect()['workload'])
        self.assertNotIn('timing', self.inspect())
        self.assertNotIn('receipts', self.inspect())
        with self.assertRaises(Halt):
            self.inspect('list')
        with self.assertRaises(Halt):
            self.inspect(drafts=True)
        with self.assertRaises(Halt):
            self.inspect(diffs=True)
        source.write_bytes(self.sources['app/list.ts'].encode())
        path = next((self.root/'logs/flow-artifacts/mixed').glob('*.meta.json'))
        path.write_bytes(path.read_bytes()+b' ')
        with self.assertRaises(Halt):
            self.inspect()
        with self.assertRaises(Halt):
            self.inspect(drafts=True)

        with self.assertRaises(Halt):
            self.inspect(diffs=True)

    def test_cli_rejects_mixed_work_and_uses_named_adaptive_budget(self):
        self.assertTrue(cli.parser().parse_args(['proposals','series','--drafts']).drafts)
        self.assertTrue(cli.parser().parse_args(['proposals','series','--diffs']).diffs)
        with patch('cli.declare') as declare:
            for flag in (['--linux'],['--after','parent'],['--with-focus','other'],
                         ['--revision',self.rev],['--workers','2']):
                with self.assertRaises(Halt):
                    cli.main(['queue','series','--develop',*flag])
            declare.assert_not_called()
        with patch('live.session.unlock'), patch('live.session.close'), patch('engine.probe_provider'), \
                patch('live.Station') as station, patch('adaptive.Admission') as admission, \
                patch('live.ADAPTIVE_MAX','auto'), patch('builtins.print'):
            admission.return_value.summary.return_value = {}
            station.return_value.cache = None
            station.return_value.run.return_value = dict(finished=True,batches={},errors={},waiting={},timed_out=False)
            self.assertEqual(live.main(['series']),0)
            self.assertEqual(live.main(['series','--resume','--no-auto-capacity']),0)
            self.assertEqual(admission.call_count,1)
