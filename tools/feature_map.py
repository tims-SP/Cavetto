"""Chinese navigation view of the product catalog. CLI and symbol checks live in docs_catalog."""
from __future__ import annotations

import json
import re
from collections import defaultdict
from pathlib import Path

MAP_PATH = 'docs/FEATURE_MAP.zh-CN.md'
PROTOTYPE = 'docs/design-system/prototypes/cavetto-core-gui.html'
TASKS = 'docs/ARCHITECTURE_CLEANUP_PLAN.zh-CN.md'
TARGETS = ('Windows', 'Linux', 'macOS', 'Android', 'iOS', 'Web')
GITHUB = 'https://github.com/tims-SP/Cavetto'
UI = 'packages/ui-kit/registry.json'
MCP = 'crates/cavetto-dev-mcp/src/lib.rs'
NODE = 'docs/evidence/node-api-ledger.json'
CLI = 'crates/cavetto-dev-cli/src/main.rs'
INSTALL = 'crates/cavetto-install/src/foundation/mod.rs'
RELEASE = 'crates/cavetto-dev-cli/src/release.rs'
RPC = 'crates/cavetto-runtime/src/lib.rs'
HOST = 'crates/cavetto-foundation-host/src/lib.rs'
PROVIDERS = 'crates/cavetto-foundation-host/src/providers.rs'
RUST_SDK = 'crates/cavetto-test-sdk/src/lib.rs'
TS_SDK = 'packages/cavetto-test-sdk/src/index.ts'
GATEWAY = 'crates/cavetto-capability-gateway/src/'
DEMOS = {
    'solid': ('FTR-FRM-004', 'Solid 列表、计数器、主题与重排'),
    'settings-solid': ('FTR-UIK-008', 'Solid 设置、保存重试、日历、审计与权限探测'),
    'settings-redux': ('FTR-DEV-008', 'Redux 设置、保存重试与异步响应乱序'),
    'uikit-showcase': ('FTR-UIK-008', '组件展示、弹层、桌面与移动布局、动效与合成'),
}


def foundation_actions(code: str) -> list[str]:
    """Expand the two Shell wrappers. Reject unknown dynamic IDs instead of dropping them."""
    ids = re.findall(r"""<Action\b[^>]*?\sid\s*=\s*["']([^"']+)["']""", code)
    dynamic = re.findall(r'<Action\b[^>]*?\sid\s*=\s*\{`nav-\$\{props\.name\}`\}', code)
    if len(ids) + len(dynamic) != len(re.findall(r'<Action\b', code)):
        raise ValueError('unresolved Foundation Action id')
    if bool(dynamic) != bool(re.search(r'<(?:Deck)?Destination\b', code)):
        raise ValueError('unresolved Shell destination wrapper')
    if dynamic:
        destinations = re.findall(r'<(?:Deck)?Destination\b[^>]*?\sname="([^"]+)"', code)
        if len(dynamic) != 1 or not destinations or len(destinations) != len(re.findall(r'<(?:Deck)?Destination\b', code)):
            raise ValueError('unresolved Shell destination')
        ids.extend('nav-' + name for name in destinations)
    return ids


def enum_names(source: str, enum: str, separator: str) -> list[str]:
    """Read the current Rust declarations with their default clap/serde casing."""
    block = re.search(rf'\benum {enum} \{{(.*?)^\}}', source, re.M | re.S)
    if not block or re.search(r'#\[(?:command|serde)\(.*?name\s*=', block[1]):
        raise ValueError(f'cannot derive names for {enum}')
    names = re.findall(r'^    ([A-Z]\w*)(?: \{|,)', block[1], re.M)
    if not names:
        raise ValueError(f'empty {enum}')
    return [re.sub(r'(?<!^)(?=[A-Z])', separator, name).lower() for name in names]


def method_names(source: str, indent: int) -> list[str]:
    # Only direct string arms of the selected match, including aliases.
    arms = re.findall(rf'^ {{{indent}}}("[\w.-]+"(?:\s*\|\s*"[\w.-]+")*)\s*=>', source, re.M)
    return re.findall(r'"([\w.-]+)"', ' '.join(arms))


def cli_commands(source: str) -> dict[str, str]:
    commands = enum_names(source, 'Cmd', '-')
    result = {}
    # Parse the actual dispatch (including aliases), not the usage comments.
    sections = re.split(r'^        Cmd::([A-Z]\w*)', source.split('fn run(cli:', 1)[-1], flags=re.M)
    for name, body in zip(sections[1::2], sections[2::2]):
        cmd = re.sub(r'(?<!^)(?=[A-Z])', '-', name).lower()
        if cmd not in commands:
            raise ValueError(f'unregistered command {cmd}')
        if 'match sub.as_str()' in body:
            match = body.split('match sub.as_str()', 1)[1]
            first = re.search(r'^([ ]+)"[\w.-]+"', match, re.M)
            subs = method_names(match, len(first[1])) if first else []
            if not subs:
                raise ValueError(f'unresolved CLI subcommands: {cmd}')
            for sub in subs:
                result[f'{cmd} {sub}'] = cmd
        elif cmd != 'release':
            result[cmd] = '直接命令'
    if set(commands) != {s.split()[0] for s in result} | {'release'}:
        raise ValueError('CLI dispatch out of sync')
    return result


def demo_controls(root: Path) -> dict:
    """Index the named example controls that bind event handlers."""
    result = {}
    paths = sorted((root / 'apps').glob('*/App.tsx'))
    for path in paths:
        app = path.parent.name
        if app not in DEMOS:
            raise ValueError(f'example without a feature owner: {app}')
        code = path.read_text(encoding='utf-8')
        ids = []
        for event in re.finditer(r'\bon[A-Z]\w*\s*=\s*\{', code):
            tag = code[:event.start()].rsplit('<', 1)[-1]
            control = re.search(r'\sid="([^"]+)"', tag)
            if not control:
                raise ValueError(f'unresolved example control in {path}: {event[0]}')
            ids.append(control[1])
        if app == 'solid':
            ids.extend('__cavettoDrive.' + op for op in re.findall(r'op\s*===\s*"(\w+)"', code))
        result[app] = list(dict.fromkeys(ids))
    if set(DEMOS) != set(result):
        raise ValueError('example applications changed')
    return result


def host_only(root: Path, host: dict) -> list[str]:
    """Compare request and edit names with TSX calls, keeping local selection distinct."""
    exposed = set()
    for path in (root / 'apps/foundation').rglob('*.tsx'):
        code = path.read_text(encoding='utf-8')
        exposed.update(key[4:] for key in foundation_actions(code) if key.startswith('nav-'))
        exposed.update(re.findall(r'\brequest\("([\w]+)"', code))
        for kind, edit in re.findall(r'request\("(\w+_edit)",\s*\{[^}]*?edit:\s*"(\w+)"', code):
            exposed.add(kind + '.' + edit)
    if exposed - host.keys():
        raise ValueError(f'unknown Foundation request: {sorted(exposed - host.keys())}')
    return sorted(host.keys() - exposed)


def install_contracts(root: Path) -> dict:
    def names(path, key):
        source = (root / path).read_text(encoding='utf-8')
        block = re.search(rf'const {key}(?:: [^=]+)? = \[(.*?)\];', source, re.S)
        if not block:
            raise ValueError(f'cannot read installer {key}')
        return re.findall(r'"([^"]+)"', block[1])

    roles, contracts = names(INSTALL, 'ROLES'), names(INSTALL, 'CONTRACTS')
    if roles != names(HOST, 'APPS') or roles != names('platforms/web/cavetto-foundation.js', 'APPS'):
        raise ValueError('installer, native and Web application roles out of sync')
    if not roles or len(roles) != len(contracts) or len(set(roles)) != len(roles):
        raise ValueError('installer roles and contracts out of sync')
    return dict(zip(roles, contracts))


def interface_registries(root: Path) -> dict:
    def read(path):
        return (root / path).read_text(encoding='utf-8')

    dispatch = read(RPC).split('fn dispatch_inner(', 1)[-1].split('fn run_scenario(', 1)[0]
    methods = method_names(dispatch, 12)
    if 'session.status' not in methods or len(set(methods)) != len(methods):
        raise ValueError('unrecognized Runtime dispatch')
    release = enum_names(read(RELEASE), 'Command', '-')
    rust = re.findall(r'^    pub fn (\w+)\(', read(RUST_SDK), re.M)
    ts = re.findall(r'^  (?:async )?(\w+)(?:<[^>]+>)?\(', read(TS_SDK), re.M)
    sdk = {'CavettoTestClient::' + name: 'Rust' for name in rust}
    sdk.update({'CavettoTestSdkClient.' + name: 'TypeScript' for name in ts})
    for name in re.findall(r'^export function (\w+)\(', read(TS_SDK), re.M):
        sdk[name] = 'TypeScript'
    capabilities = set()
    for file in ('linux_host.rs', 'native_hosts.rs', 'providers.rs', 'network.rs'):
        src = read(GATEWAY + file)
        capabilities.update(re.findall(r'(?:fn capability_id\(&self\) -> &str \{|capability_id:|const CAP_NET_HTTP: &str =)\s*"([\w.]+)"', src))
    host = {name: '请求' for name in enum_names(read(HOST), 'Action', '_')}
    edits = re.findall(r'match edit \{(.*?)^        \}', read(PROVIDERS), re.S | re.M)
    if len(edits) != 2 or not rust or not ts or not capabilities:
        raise ValueError('incomplete provider or SDK inventory')
    for block in edits:
        kind = 'images_edit' if 'record.edits' in block else 'home_edit'
        host.update({kind + '.' + edit: '编辑参数' for edit in method_names(block, 12)})
    return {
        'FTR-ECO-002': ('Foundation 宿主请求及编辑参数', HOST, host),
        'FTR-IFC-001': ('Runtime RPC 方法', RPC, {name: name.split('.')[0] for name in methods}),
        'FTR-IFC-002': ('cavetto-dev 命令与子命令（含别名，release 单列）', CLI, cli_commands(read(CLI))),
        'FTR-ECO-004': ('cavetto-dev release', RELEASE, {'release '+name: '本地命令' for name in release}),
        'FTR-CAP-005': ('平台能力标识', GATEWAY, {name: '声明与探测' for name in capabilities}),
        'FTR-IFC-004': ('测试 SDK', RUST_SDK, sdk),
    }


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
            ids = foundation_actions(code)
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

    for path in (root / 'apps/foundation').rglob('*.tsx'):
        if path.relative_to(root).as_posix() not in sources and re.search(r'<Action\b', path.read_text(encoding='utf-8')):
            raise ValueError(f'unregistered Foundation screen: {path.name}')
    for folder, key, field in [('features', 'features', 'spec_path'), ('domains', 'domains', 'doc_path')]:
        registered = {item[field] for item in catalog[key]}
        for path in (root / 'docs/product' / folder).rglob('*.md'):
            if path.relative_to(root).as_posix() not in registered:
                raise ValueError(f'orphan product document: {path.name}')


def mcp_manifest(root: Path) -> list[tuple[str, str, bool]]:
    """Read Rust tool descriptions and minimum roles for the empty-parameter preview."""
    # Fail explicitly if the Rust manifest stops being a literal array of pairs.
    source = (root / MCP).read_text(encoding='utf-8')
    block = re.search(r'fn mcp_tools_manifest\b.*?let tools\s*=\s*\[(.*?)\];', source, re.S)
    pair = re.compile(r'\(\s*"([\w.]+)"\s*,\s*("(?:[^"\\]|\\.)*")\s*,?\s*\)\s*,?')
    if not block or pair.sub('', block[1]).strip():
        raise ValueError(f'{MCP}: cannot read mcp_tools_manifest')
    pairs = pair.findall(block[1])
    names = [name for name, _ in pairs]
    if not names or len(names) != len(set(names)):
        raise ValueError(f'{MCP}: empty or duplicate MCP names')
    runtime = (root / RPC).read_text(encoding='utf-8')
    # The preview sends {}. LeaseRole::requested defaults to Controller for that request.
    gate = re.search(
        r'fn minimum_role\([^)]*\)\s*->\s*LeaseRole\s*\{\s*'
        r'match request\.method\.as_str\(\)\s*\{\s*'
        r'"session\.lease\.acquire"\s*=>\s*LeaseRole::requested\([^,]+,\s*'
        r'("[\w.]+"(?:\s*\|\s*"[\w.]+")*)\s*=>\s*LeaseRole::Observer,\s*'
        r'_\s*=>\s*LeaseRole::Controller,\s*\}\s*\}', runtime)
    if not gate:
        raise ValueError(f'{RPC}: cannot read minimum_role')
    observers = set(re.findall(r'"([\w.]+)"', gate[1]))
    return [(name, json.loads(desc), name not in observers) for name, desc in pairs]


def sync_prototype_manifest(root: Path, *, write: bool) -> None:
    """Update only the inline registry so the design artifact remains usable offline."""
    path = root / PROTOTYPE
    html = path.read_text(encoding='utf-8')
    marker = 'const toolCatalog='
    before, _, rest = html.partition(marker)
    old, end, after = rest.partition('\n];')
    if html.count(marker) != 1 or not end or not old.startswith('[\n'):
        raise ValueError(f'{PROTOTYPE}: missing inline MCP tool array')
    json.loads(old + '\n]')
    rows = (json.dumps(row, ensure_ascii=False).replace('<', r'\u003c') for row in mcp_manifest(root))
    new = '[\n' + ',\n'.join('  ' + row for row in rows)
    if old != new:
        if not write:
            raise ValueError(f'{PROTOTYPE}: stale tool catalog; run --generate')
        path.write_text(before + marker + new + end + after, encoding='utf-8')


def registries(root: Path) -> dict:
    """Read registry names once per view. Do not infer support from registration."""
    ui = json.loads((root / UI).read_text(encoding='utf-8'))
    components = {item['name']: item['group'] for item in ui['components']}
    if len(components) != len(ui['components']) or len(components) != ui['componentCount']:
        raise ValueError(f'{UI}: duplicate component or incorrect componentCount')
    modules = json.loads((root / NODE).read_text(encoding='utf-8'))['modules']
    node = {key: value['status'] for key, value in modules.items()}
    names = [name for name, _, _ in mcp_manifest(root)]
    return {
        **interface_registries(root),
        'FTR-IFC-003': ('MCP', MCP, {name: name.split('.')[0] for name in names}),
        'FTR-UIK-007': ('UI Kit', UI, components),
        'FTR-FRM-010': ('Node.js', NODE, node),
    }


def registry_matches(root: Path, needle: str) -> dict:
    matches = defaultdict(list)
    for fid, (_, path, values) in registries(root).items():
        for name in [path, *values]:
            if (name.lower() == needle or (path in (CLI, RELEASE) and 'cavetto-dev ' + name == needle)
                    or (path == RUST_SDK and re.split(r'::|\.', name)[-1].lower() == needle)
                    or (path == HOST and name.split('.')[-1] == needle)):
                matches[fid].append(needle)
    for app, controls in demo_controls(root).items():
        for name in controls:
            if name.lower() == needle:
                matches[DEMOS[app][0]].append(name)
    for role, contract in install_contracts(root).items():
        if needle in (role, contract):
            matches['FTR-ECO-004'].append(needle)
    return matches


def check_feature_map(catalog: dict, root: Path, arch: dict) -> None:
    path = root / MAP_PATH
    if not path.is_file() or path.read_text(encoding='utf-8') != render_feature_map(catalog, root, arch):
        raise ValueError(f'{MAP_PATH} missing or out of sync; run --generate')
    sync_prototype_manifest(root, write=False)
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

    controls = [action for f in current for screen in f['navigation'].get('screens', [])
                for action in screen['actions']]
    extra_requests = host_only(root, registry['FTR-ECO-002'][2])
    signed = install_contracts(root)
    demos = demo_controls(root)
    rpc_only = sorted(registry['FTR-IFC-001'][2].keys() - registry['FTR-IFC-003'][2].keys())

    lines = [
        '<!-- Generated by tools/docs_catalog.py --generate. Do not edit. -->', '',
        '# Cavetto 全局功能地图', '',
        f'从 **{len(by_domain)} 个领域、{len(current)} 条现行与提案功能** 查找入口、规范、实现和测试。'
        f'另有 [历史记录 {len(retired)} 条](#retired)。同一功能可能包含多个操作，不能将操作数与功能数相加。', '',
        '[工作区操作](#workspace) · [宿主能力](#providers) · [开发示例](#demos) · [功能树](#tree) · '
        '[任务与 Issue](#tasks) · [规范与提案](#documents) · [平台矩阵](#targets) · '
        '[组件与接口](#registries) · [架构地图](ARCHITECTURE_MAP.zh-CN.md) · [正式目录](product/feature-catalog.md)', '',
        '例如，搜索「视频字幕」可以找到控件，再通过功能编号查看宿主实现和测试。'
        '也可在仓库根目录执行 `python3 tools/docs_catalog.py --trace video-subtitle`。'
        '代码链接打开文件，链接文字保留可检索的符号。', '',
        '本页由[功能元数据](product/catalog.json)、模块清单和注册表生成。'
        '修改方法见[维护说明](product/README.md#feature-map)。[PR #167 功能树](evidence/CAVETTO_FEATURE_TREE_PR167.zh-CN.md)'
        '保留旧桌面和原型的历史信息，不能据此判断当前支持情况。', '',
        anchor('workspace'), '## 工作区操作', '',
        '以下是 Foundation 的界面入口。双面板是 Shell 的另一种布局。'
        f'按界面计有 {len(controls)} 个操作入口，按控件 ID 去重后有 {len(set(controls))} 个。'
        '相同 ID 在不同布局中的行为可能不同。视频控件可操作播放状态和校验字幕，'
        '真实解码、音频输出与设备输入需独立验证。', '',
        '| 界面 | 操作与控件 ID | 代表性实现与测试 |', '| --- | --- | --- |',
    ]
    for f in current:
        for screen in f['navigation'].get('screens', []):
            actions = '、'.join(f'{v} `{k}`' for k, v in screen['actions'].items())
            def symbol(key):
                ref = screen[key]
                path, name = ref.split('#' if '#' in ref else '::', 1)
                return f'[`{name}`](../{path})'

            lines.append(row(screen['name']+' · '+link(f['id']), actions,
                             f"{symbol('source')} → {symbol('implementation')} → {symbol('test')}"))

    lines += ['', anchor('providers'), '## 宿主能力与界面边界', '',
              f"{link('FTR-ECO-002')} 的 [Action](../{HOST}) 与 [编辑参数](../{PROVIDERS}) 对照结果", '',
              ('未直接绑定的请求或参数　' + '、'.join(f'`{item}`' for item in extra_requests)
               if extra_requests else '全部已登记请求及编辑参数均有界面调用。此检查不代表所有底层服务均已接入。'), '',
              '图片库支持亮度调整、隐藏和恢复。视频候选项用于浏览、选择与移除，播放列表的上一条与下一条直接切换当前视频并暂停。'
              '编辑参数以“请求名.参数值”展示。', '',
              '以下为可复用的服务能力。具体界面入口见[工作区操作](#workspace)，硬件、网络和外部依赖需单独验证。', '',
              '- 主页与订阅　[布局备份、恢复和导出](../crates/cavetto-host-home/src/lib.rs) · '
              '[RSS、Atom、JSON Feed、OPML 预览与导入导出、刷新和缓存清理](../crates/cavetto-host-feeds/src/lib.rs)',
              '- 文件　[本地目录、读写、复制、移动、共享和删除](../crates/cavetto-host-files/src/local/) · '
              '[WebDAV 列表、预览、建目录、复制、移动、删除、上传和下载](../crates/cavetto-host-files/src/dav.rs)',
              '- 图书与图片　[文本、Markdown、HTML、EPUB、章节与书摘](../crates/cavetto-host-books/src/lib.rs) · '
              '[元数据、缩略图、预览、图片编辑与 PNG 导出](../crates/cavetto-host-images/src/lib.rs)',
              '- 视频　[mpv 播放适配与轨道信息](../crates/cavetto-host-video/src/player.rs) · '
              '[远程媒体与字幕下载、字幕校验、设备发现和投屏](../crates/cavetto-host-video/src/remote.rs) · '
              '[按版本读取 WebDAV 字幕文件](../crates/cavetto-host-files/src/dav.rs) · '
              '[原型唯一入口「视频播放 → 选择字幕」与单一操作审查](design-system/prototypes/README.md#single-action)', '',
              f"{link('FTR-ECO-004')} 的[签名安装清单](../{INSTALL})包含 {len(signed)} 个应用角色。"
              '双面板皮肤与 Shell 共用挂载契约。', '',
              *[f'- `{role}` → `{contract}`' for role, contract in signed.items()], '',
              anchor('demos'), '## 开发示例与验证入口', '',
              '按应用列出绑定事件的控件 ID 和 Solid 驱动命令。示例不计入 Foundation 的生产入口。', '']
    for app, ids in demos.items():
        fid, title = DEMOS[app]
        lines += [f"- [{title}](../apps/{app}/App.tsx) · {link(fid)}（{len(ids)}）"]
        for start in range(0, len(ids), 10):
            lines.append('  - ' + '、'.join(f'`{item}`' for item in ids[start:start+10]))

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
              '[应用生态提案](rfcs/BUILT_IN_APPLICATION_ECOSYSTEM_PLAN.md) · [设计原型](design-system/prototypes/cavetto-core-gui.html) · [PR #167 入口逐项清单](design-system/prototypes/README.md) · [MCP 工具与日志](design-system/prototypes/README.md#mcp)', '',
              '关联表示任务涉及这些功能。进度以台账和 GitHub Issue 为准。未分配编号的候选项保留在候选清单。', '']
    for issue, ids in sorted(by_issue.items()):
        lines.append(f"- {anchor(f'issue-{issue}')}{issue_link(issue)} → {joined(link(fid) for fid in ids)}")
    lines += ['', '### 其他待办与边界', '',
              '- [能力扩展与存储同步](ARCHITECTURE_CLEANUP_PLAN.zh-CN.md#feature-tasks) · '
              '通用订阅与会话、第三方服务和宿主目录同步仍待推进。多图形后端和 MCU 方向暂未启动。',
              '- [候选清单](product/feature-inbox.md) · 编译与分析、资源下载与缓存、应用分发、'
              '响应性、渲染效果、动效、应用生态、平台焦点和浏览器基准。部分能力已登记，进度见各自条目。']
    lines += ['', anchor('documents'), '## 规范与提案', '',
              '现行规范、设计材料和提案分开查阅。提案可能只有部分实现，TV 平台仍属候选。', '']
    for folder, label in [('specs', '现行规范'), ('ui-kit', '组件文档'),
                          ('design-system', '设计系统'), ('rfcs', '提案与候选方向')]:
        lines.append(f'- **{label}**')
        for md in sorted((root / 'docs' / folder).glob('*.md')):
            title = next(line[2:] for line in md.read_text(encoding='utf-8').splitlines() if line.startswith('# '))
            lines.append(f'  - [{title}]({folder}/{md.name})')
    lines += ['', '### 模块说明', '']
    for layer in sorted({u['layer'] for u in arch['units']}):
        readmes = [f"[{u['name']}](../{u['dir']}/README.md)" for u in arch['units']
                   if u['layer'] == layer and (root / u['dir'] / 'README.md').is_file()]
        if readmes:
            lines.append(f"- **{layer}**　"+joined(readmes))
    lines += ['', anchor('targets'), '## 平台矩阵', '',
              '各列只记录已明确的平台范围或验证环境。共享实现、构建目标、跨目标库、模拟器均不能证明真机运行。“—”表示没有单独记录，不能推断支持或不支持。'
              '跨平台说明与限制见各功能详情及[打包目标清单](../tools/matrix_spec.json)。', '', row('功能', *TARGETS), row(*(['---'] * (1 + len(TARGETS))))]
    for f in current:
        nav = f['navigation']
        lines.append(row(link(f['id'])+' '+nav['name'], *(nav.get('targets', {}).get(t, '—') for t in TARGETS)))

    lines += ['', anchor('registries'), '## 组件与接口', '',
              '注册表列出声明和分发入口。实际调用受权限和目标平台限制，`storage.sync` 仍返回不支持。'
              'Node.js 状态以[兼容台账](specs/node-api-ledger.md)为准。', '',
              f'Runtime RPC 中有 {len(rpc_only)} 项未在 MCP 同名注册，分别为 ' +
              '、'.join(f'`{name}`' for name in rpc_only)+'。', '']
    for fid, (title, path, entries) in registry.items():
        if fid not in features or not active(features[fid]):
            raise ValueError(f'{path}: registry lacks active owner {fid}')
        groups = defaultdict(list)
        for name, category in entries.items():
            groups[category].append(name)
        other = {HOST: PROVIDERS, RUST_SDK: TS_SDK}.get(path)
        sources = f"[注册来源](../{path})" + (f" · [补充来源](../{other})" if other else "")
        lines += [anchor('registry-' + fid), f"### {title}（{len(entries)}）", '', f"{sources} · {link(fid)}", '']
        for group, names in sorted(groups.items()):
            lines.append(f"- **{group}**（{len(names)}）")
            ordered = sorted(names)
            for start in range(0, len(ordered), 8):
                lines.append('  - '+'、'.join(f'`{name}`' for name in ordered[start:start+8]))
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
        if fid in registry:
            lines.append(f"- [展开{registry[fid][0]}清单](#registry-{fid.lower()})")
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
        spec = f" · [历史说明](../{f['spec_path']})" if f.get("spec_path") else ""
        lines.append(f"- {anchor(fid)}[{fid}](product/feature-catalog.md#{fid.lower()}) · "
                     f"{status_labels[f['status']['decision']]} · {f['title']}{spec}")
    return '\n'.join(lines)+'\n'
