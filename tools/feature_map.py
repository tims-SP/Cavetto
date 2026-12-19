"""Chinese navigation view of the product catalog. CLI and symbol checks live in docs_catalog."""
from __future__ import annotations

import json
import re
from collections import defaultdict
from pathlib import Path

MAP_PATH = 'docs/FEATURE_MAP.zh-CN.md'
TASKS = 'docs/ARCHITECTURE_CLEANUP_PLAN.zh-CN.md'
TARGETS = ('Windows', 'Linux', 'macOS', 'Android', 'iOS', 'Web')
GITHUB = 'https://github.com/tims-SP/Cavetto'
UI = 'packages/ui-kit/registry.json'
MCP = 'crates/cavetto-dev-mcp/src/lib.rs'
NODE = 'docs/evidence/node-api-ledger.json'


def active(feature: dict) -> bool:
    return feature['status']['decision'] in ('accepted', 'proposed')


def navigation_context(feature: dict) -> dict:
    if not active(feature):
        return {}
    return {'map_path': f"{MAP_PATH}#{feature['id'].lower()}",
            'navigation': feature['navigation'], 'platforms': feature['platforms']}


def search_terms(feature: dict) -> list[str]:
    if not active(feature):
        return []
    nav = feature['navigation']
    terms = [nav['name'], nav['entry'], navigation_context(feature)['map_path']]
    for n in nav.get('issues', []):
        terms.extend([f'Issue #{n}', f'{GITHUB}/issues/{n}', TASKS])
    for screen in nav.get('screens', []):
        terms.extend([screen['name'], *screen['actions'], *screen['actions'].values()])
    return terms


def validate_navigation(catalog: dict, root: Path) -> None:
    """Require traceable leaves and check UI IDs against the actual Foundation entry points."""
    sources = set()
    for f in catalog['features']:
        if not active(f):
            continue
        fid = f['id']
        nav = f.get('navigation')
        if not isinstance(nav, dict) or nav.keys() - {'name', 'entry', 'issues', 'targets', 'screens'}:
            raise ValueError(f'{fid}: missing or invalid navigation')
        issues = nav.get('issues', [])
        if (not isinstance(issues, list) or any(type(i) is not int or i < 1 for i in issues)
                or len(issues) != len(set(issues))):
            raise ValueError(f'{fid}: invalid navigation issues')
        targets = nav.get('targets', {})
        if not isinstance(targets, dict) or targets.keys() - set(TARGETS):
            raise ValueError(f'{fid}: invalid navigation targets')
        screens = nav.get('screens', [])
        if not isinstance(screens, list):
            raise ValueError(f'{fid}: invalid navigation screens')
        labels = [nav.get('name'), nav.get('entry'), *targets.values()]
        for screen in screens:
            if not isinstance(screen, dict) or set(screen) != {'name', 'source', 'actions', 'implementation', 'test'}:
                raise ValueError(f'{fid}: invalid screen')
            ref = screen['source']
            if ref not in f.get('code_refs', []) or '.tsx#' not in ref:
                raise ValueError(f'{fid}: screen must use a registered TSX symbol: {ref}')
            if screen['implementation'] not in f['code_refs'] or screen['test'] not in f['verified_by']:
                raise ValueError(f'{fid}: screen must link registered implementation and test: {ref}')
            path = ref.split('#')[0]
            if path in sources:
                raise ValueError(f'{fid}: duplicate screen {path}')
            sources.add(path)
            code = (root / path).read_text(encoding='utf-8')
            ids = re.findall(r'<Action\b[^>]*?\bid\s*=\s*["\']([^"\']+)["\']', code)
            actions = screen['actions']
            if not isinstance(actions, dict) or not actions or sorted(ids) != sorted(actions):
                raise ValueError(f'{fid}: screen actions out of sync with {path}: {ids}')
            if not any('Spec:' in line and fid in line for line in code.splitlines()[:10]):
                raise ValueError(f'{path}: missing Spec: backlink to {fid}')
            labels.extend([screen['name'], *actions.values()])
        if not all(isinstance(v, str) and v.strip() and '\n' not in v for v in labels):
            raise ValueError(f'{fid}: navigation labels must be non-empty single lines')
        if f['status']['development'] in ('implemented', 'in_progress') and not f.get('code_refs'):
            raise ValueError(f'{fid}: missing implementation code_refs')

    for path in (root / 'apps/foundation').glob('*.tsx'):
        if path.relative_to(root).as_posix() not in sources and re.search(r'<Action\b', path.read_text(encoding='utf-8')):
            raise ValueError(f'unregistered Foundation screen: {path.name}')
    for folder, key, field in [('features', 'features', 'spec_path'), ('domains', 'domains', 'doc_path')]:
        registered = {item[field] for item in catalog[key]}
        for path in (root / 'docs/product' / folder).rglob('*.md'):
            if path.relative_to(root).as_posix() not in registered:
                raise ValueError(f'orphan product document: {path.name}')


def registries(root: Path) -> dict:
    """Read registry names once per view. Do not infer support from registration."""
    ui = json.loads((root / UI).read_text(encoding='utf-8'))
    components = {item['name']: item['group'] for item in ui['components']}
    if len(components) != len(ui['components']) or len(components) != ui['componentCount']:
        raise ValueError(f'{UI}: duplicate component or incorrect componentCount')
    modules = json.loads((root / NODE).read_text(encoding='utf-8'))['modules']
    node = {key: value['status'] for key, value in modules.items()}
    # Fail explicitly if the Rust manifest stops being a literal array of pairs.
    source = (root / MCP).read_text(encoding='utf-8')
    block = re.search(r'fn mcp_tools_manifest\b.*?let tools\s*=\s*\[(.*?)\];', source, re.S)
    pair = re.compile(r'\(\s*"([\w.]+)"\s*,\s*"(?:[^"\\]|\\.)*"\s*,?\s*\)\s*,?')
    if not block or pair.sub('', block[1]).strip():
        raise ValueError(f'{MCP}: cannot read mcp_tools_manifest')
    names = pair.findall(block[1])
    if not names or len(names) != len(set(names)):
        raise ValueError(f'{MCP}: empty or duplicate MCP names')
    return {
        'FTR-IFC-003': ('MCP', MCP, {name: name.split('.')[0] for name in names}),
        'FTR-UIK-007': ('UI Kit', UI, components),
        'FTR-FRM-010': ('Node.js', NODE, node),
    }


def registry_matches(root: Path, needle: str) -> dict:
    return {fid: [name for name in [path, *values] if name.lower() == needle]
            for fid, (_, path, values) in registries(root).items()}


def check_feature_map(catalog: dict, root: Path, arch: dict) -> None:
    path = root / MAP_PATH
    if not path.is_file() or path.read_text(encoding='utf-8') != render_feature_map(catalog, root, arch):
        raise ValueError(f'{MAP_PATH} missing or out of sync; run --generate')
    task_text = (root / TASKS).read_text(encoding='utf-8')
    for f in catalog['features']:
        for issue in f.get('navigation', {}).get('issues', []):
            if f'FEATURE_MAP.zh-CN.md#issue-{issue})' not in task_text:
                raise ValueError(f'{TASKS}: missing backlink for issue #{issue}')
    for rel in ('README.md', 'AGENTS.md', 'docs/README.md', 'docs/ARCHITECTURE_MAP.zh-CN.md',
                TASKS, 'docs/product/README.md'):
        source = root / rel
        links = re.findall(r'\]\(([^)#]+)(?:#[^)]*)?\)', source.read_text(encoding='utf-8'))
        if not any((source.parent / link).resolve() == path.resolve() for link in links):
            raise ValueError(f'{rel}: missing link to {MAP_PATH}')


def source_link(ref: str) -> str:
    # Keep symbols visible and copyable; GitHub resolves file paths, not Rust :: selectors.
    path = ref.split('#')[0].split('::')[0]
    return f'[`{ref}`](../{path})'


def render_feature_map(catalog: dict, root: Path, arch: dict) -> str:
    features = {f['id']: f for f in catalog['features']}
    current = [f for f in features.values() if active(f)]
    retired = [f for f in features.values() if not active(f)]
    contracts = {c['id']: c for c in catalog['contracts']}
    registry = registries(root)
    units = defaultdict(list)
    for unit in arch['units']:
        units[unit['component']].append(unit)
    domains = {d['id']: d for d in catalog['domains']}
    by_domain = defaultdict(list)
    by_issue = defaultdict(list)
    for f in sorted(current, key=lambda item: item['id']):
        by_domain[f['domain']].append(f)
        for issue in f['navigation'].get('issues', []):
            by_issue[issue].append(f['id'])

    def link(fid):
        return f"[{fid}](#{fid.lower()})"

    def issue_link(issue):
        return f'[#{issue}]({GITHUB}/issues/{issue})'

    def row(*values):
        return '| ' + ' | '.join(str(v).replace('|', r'\|') for v in values) + ' |'

    def joined(items):
        return ' · '.join(dict.fromkeys(items)) or '未登记'

    def anchor(key):
        return f'<a id="{key.lower()}"></a>'

    status_labels = {
        'accepted': '已采纳', 'proposed': '提案', 'implemented': '已实现', 'in_progress': '开发中',
        'not_started': '未开始', 'blocked': '受阻', 'verified': '已验证', 'partial': '部分验证',
        'not_verified': '未验证', 'regressed': '回归失败', 'deprecated': '已弃用', 'rejected': '已拒绝',
    }

    lines = [
        '<!-- Generated by tools/docs_catalog.py --generate. Do not edit. -->', '',
        '# Cavetto 全局功能地图', '',
        f'从 **{len(by_domain)} 个领域、{len(current)} 条现行与提案功能** 查找入口、规范、实现和测试。'
        f'另有 [历史记录 {len(retired)} 条](#retired)。同一功能可能包含多个操作，不能将操作数与功能数相加。', '',
        '[工作区操作](#workspace) · [功能树](#tree) · [任务与 Issue](#tasks) · [平台矩阵](#targets) · '
        '[组件与接口](#registries) · [架构地图](ARCHITECTURE_MAP.zh-CN.md) · [正式目录](product/feature-catalog.md)', '',
        '例如，搜索「视频字幕」可以找到控件，再通过功能编号查看宿主实现和测试。'
        '也可在仓库根目录执行 `python3 tools/docs_catalog.py --trace video-subtitle`。'
        '代码链接打开文件，链接文字保留可检索的符号。', '',
        '本页由[功能元数据](product/catalog.json)、模块清单和注册表生成。'
        '修改方法见[维护说明](product/README.md#feature-map)。[PR #167 功能树](evidence/CAVETTO_FEATURE_TREE_PR167.zh-CN.md)'
        '保留旧桌面和原型的历史信息，不能据此判断当前支持情况。', '',
        anchor('workspace'), '## 工作区操作', '',
        '以下是 Foundation 的界面入口。双面板是 Shell 的另一种布局。视频控件可操作播放状态和校验字幕，'
        '真实解码、音频输出与设备输入需独立验证。', '',
        '| 界面 | 操作与控件 ID | 代表性实现与测试 |', '| --- | --- | --- |',
    ]
    for f in current:
        for screen in f['navigation'].get('screens', []):
            actions = '、'.join(f'{v} `{k}`' for k, v in screen['actions'].items())
            def symbol(key):
                ref = screen[key]
                path, name = ref.split('#' if key == 'source' else '::', 1)
                return f'[`{name}`](../{path})'

            lines.append(row(screen['name']+' · '+link(f['id']), actions,
                             f"{symbol('source')} → {symbol('implementation')} → {symbol('test')}"))

    lines += ['', anchor('tree'), '## 功能树', '',
              '按领域、能力和功能组织。点击中文名进入详情，点击领域名查阅领域说明。', '']
    for did in sorted(by_domain, key=lambda key: (key != 'DOM-ECO', key)):
        d = domains[did]
        items = by_domain[did]
        lines.append(f"- **[{d['name']}](../{d['doc_path']})**（{len(items)}）")
        for cap in d['capabilities']:
            group = [f for f in items if f['capability'] == cap]
            if not group:
                continue
            lines.append(f'  - {cap}')
            for f in group:
                nav = f['navigation']
                lines.append(f"    - [{nav['name']}](#{f['id'].lower()}) · {nav['entry']}")

    lines += ['', anchor('tasks'), '## 任务与 Issue', '',
              '[未完结任务台账](ARCHITECTURE_CLEANUP_PLAN.zh-CN.md#feature-tasks) · [候选功能](product/feature-inbox.md) · '
              '[应用生态提案](rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) · [设计原型](design-system/prototypes/cavetto-core-gui.html)', '',
              '关联表示任务涉及这些功能。进度以台账和 GitHub Issue 为准。未分配编号的候选项保留在候选清单。', '']
    for issue, ids in sorted(by_issue.items()):
        lines.append(f"- {anchor(f'issue-{issue}')}{issue_link(issue)} → {joined(link(fid) for fid in ids)}")
    lines += ['', anchor('targets'), '## 平台矩阵', '',
              '各列只记录已明确的平台范围或验证环境。“—”表示没有单独记录，不能推断支持或不支持。'
              '跨平台说明与限制见各功能详情。', '', row('功能', *TARGETS), row(*(['---'] * (1 + len(TARGETS))))]
    for f in current:
        nav = f['navigation']
        lines.append(row(link(f['id'])+' '+nav['name'], *(nav.get('targets', {}).get(t, '—') for t in TARGETS)))

    lines += ['', anchor('registries'), '## 组件与接口', '',
              '注册表显示声明的名称。实际调用还需检查授权与目标平台。Node.js 状态以[兼容台账](specs/node-api-ledger.md)为准。', '']
    for fid, (title, path, entries) in registry.items():
        if fid not in features or not active(features[fid]):
            raise ValueError(f'{path}: registry lacks active owner {fid}')
        groups = defaultdict(list)
        for name, category in entries.items():
            groups[category].append(name)
        lines += [f"### {title}（{len(entries)}）", '', f"[注册来源](../{path}) · {link(fid)}", '']
        for group, names in sorted(groups.items()):
            lines.append(f"- **{group}** · "+'、'.join(f'`{name}`' for name in sorted(names)))
        lines.append('')

    lines += ['## 功能详情', '', '每项分别标注决策、开发和验证状态。证据说明保留目录记录的原始上下文，可能包含早期实现。', '']
    for f in current:
        fid, nav = f['id'], f['navigation']
        domain = domains[f['domain']]
        status = ' · '.join(status_labels[f['status'][k]] for k in ('decision', 'development', 'verification'))
        specs = [domain['doc_path']]
        if f['spec_path']:
            specs.insert(0, f['spec_path'])
        specs.extend(c['canonical_doc'] for c in catalog.get('concepts', []) if fid in c['features'])
        modules = []
        for cid in f['implemented_by']:
            label = f"[{cid}](product/feature-catalog.md#{cid.lower()})"
            for u in units[cid]:
                label += f" [{u['layer']} · {u['name']}](../{u['dir']}/)"
                specs.extend(u.get('specs', []))
            modules.append(label)
        lines += [anchor(fid), f"### {nav['name']} · {fid}", '',
                  f"**{status}** · [目录记录](product/feature-catalog.md#{fid.lower()}) · [返回功能树](#tree)", '',
                  f"{f['title']} — {f['summary']}", '',
                  f"- 入口　{nav['entry']}",
                  f"- 上级　[{domain['name']}](../{domain['doc_path']}) → {f['capability']}",
                  f"- 别名　{joined(f.get('aliases', []))}",
                  f"- 说明与规范　{joined(source_link(p) for p in specs)}",
                  "- 契约　"+joined(f"[{cid}](../{contracts[cid]['path']})" for cid in f['contracts']),
                  "- 组件与架构层　"+joined(modules),
                  "- 代码　"+joined(source_link(r) for r in f.get('code_refs', [])),
                  "- 测试与检查　"+joined(source_link(r) for r in f['verified_by']),
                  f"- 平台范围　{f['platforms']}"]
        for key, label in [('depends_on', '依赖'), ('enables', '被依赖'), ('related_to', '相关'),
                           ('supersedes', '替代'), ('conflicts_with', '冲突')]:
            if f['relations'][key]:
                lines.append(f"- {label}　"+joined(link(other) for other in f['relations'][key]))
        issues = [issue_link(n) for n in nav.get('issues', [])]
        history = [f"[{h['id']}]({h['url']})" for h in catalog.get('history', []) if fid in h['features']]
        lines += ['- [任务台账](#tasks)　'+joined(issues), '- PR 与提交　'+joined(history),
                  '- 验证证据　'+joined(source_link(e) if re.fullmatch(r'[\w./-]+', e) and (root / e).is_file()
                                     else e for e in f['evidence']), '']
    lines += [anchor('retired'), '## 历史记录', '',
              '以下条目只保留历史引用，不计入当前功能。', '']
    for f in retired:
        fid = f['id']
        lines.append(f"- {anchor(fid)}[{fid}](product/feature-catalog.md#{fid.lower()}) · "
                     f"{status_labels[f['status']['decision']]} · {f['title']}")
    return '\n'.join(lines)+'\n'
