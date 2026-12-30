"""Explicit source-only ownership boundaries for long implementation units."""
from collections import defaultdict

from agents import Invalid
from graph import Halt
from proposals import SOURCE_BYTES
from proposal_scopes import APP, BOARD, BUNDLED, BUILTIN_ACCESS, DESK, FOUNDATION, NODE_FORMAT, RUNE, SCENE, SITE_APP, WEB


# Each exact line starts a region. A later occurrence of the same name gives
# that owner another disjoint interval, e.g. its Solid handlers and their UI.
# A tuple of signatures marks a rename. Exactly one must exist in the pinned
# file. Unnamed Rust test modules are never editable.
REGIONS = {
    'node.inspect': (NODE_FORMAT, (
        ('values', None),
        ('format', 'type Collection = Map<unknown, unknown> | Set<unknown>;'),
    )),
    'paint.renderer': (RUNE + 'renderer.rs', (
        ('tree', None),
        (None, '#[cfg(test)]\nmod message_scroll_tests;'),
        ('tree', 'mod rounded_clip;'),
        ('style', ('fn apply_layout(mut el: El, l: &LayoutProps) -> El {',
                   'fn place(mut el: El, l: &LayoutProps) -> El {')),
        ('tree', 'fn pointer(view: &RuneView, node: &SceneNode, mut el: El, kind: NodeCategory) -> El {'),
        (None, '#[cfg(all(test, not(target_family = "wasm")))]\n#[test]\nfn numeric_labels_reach_role_queries() {'),
    )),
    'workspace.desktop': (DESK, (
        ('scan', None),
        ('resource', '/// An internal action whose IDs come from the Workspace\'s trusted request.'),
        (None, '#[cfg(test)]\nmod resource_request_tests {'),
        ('scan', '// A worker consumes the deadline when it starts. While it runs, another'),
        ('resource', '    /// Use the verified native gesture, resource owner, and destination VM'),
        ('scan', '    pub(super) fn project('),
        ('resource', '    /// Disclosure for a trusted native confirmation control.'),
        ('scan', "    /// Merge public verified rows with this host's own child handles. Nothing"),
        (None, '#[cfg(test)]\nmod scan_schedule_tests {'),
    )),
    'profile.linux': ('tools/linux_desktop.py', (
        ('verify', None),
        ('package', 'def copy(source, target, mode=0o644):'),
    )),
    'profile.launch': (SITE_APP, (
        ('page', None),
        ('resources', 'const LOCAL_DOCUMENT_LIMIT = 32 << 20;'),
        ('page', "// Rune's painted bounds are already intersected with ancestor clips. Require"),
    )),
    'storage.grants': (BUILTIN_ACCESS, (
        ('connections', None),
        ('editing', '// Editing has an independent, opt-in lease. Its generation is committed in'),
    )),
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


GOALS = {
    'node.inspect.values': '核对二进制视图、属性描述符和展开显示的边界，避免隐式访问 getter 或递归展开循环对象',
    'node.inspect.format': '核对集合和普通对象的深度、截断、循环引用、自定义展示与格式占位符，不无限遍历集合',
    'paint.renderer.tree': '不同节点类型的绘制、滚动裁剪、命中和激活保持一致，避免投影节点重复接收输入',
    'paint.renderer.style': '布局与视觉样式在缩放、嵌套变形和折叠时保持真实绘制与点击坐标一致',
    'workspace.desktop.scan': '目录扫描、迟到结果和子进程关闭重开只更新当前可见工作空间，保留扫描失败退避',
    'workspace.desktop.resource': '资源复核、确认、取消和轮询绑定当前挂载目标与请求，禁止跨代交付或复用许可',
    'profile.linux.package': '构建、暂存和组装可移植包与 Debian 包时只发布本次核验的发行文件，隔离开发套件',
    'profile.launch.page': '核对 Web 内置包装配、首帧和页面交接，失败或关闭时停止宿主并收回输入句柄',
    'profile.launch.resources': '页面切换或读取失败时取消并回收资源任务，保留用户确认、权限和有效期检查',
    'storage.grants.connections': '内置连接只授权给当前应用版本，端点停用或换版时保留撤销与重试能力',
    'storage.grants.editing': '收藏编辑仅凭独立授权打开和保存，撤权、选择变更或迟到的编辑结果不能影响新副本',
    'profile.linux.verify': '核对构建来源、嵌入资源、媒体链接、ELF 和归档回执，拒绝不一致产物并保留初始失败',
    'board.workspace.shared': '打开、选择和再次确认移除共享副本时，只让当前身份和最新文档生效',
    'board.workspace.article': '反复切换收藏文章和摘录后，搜索、片段定位和晚到操作只属于当前选择',
    'files.manager.result': '核对本地和远程回执公开字段、失败恢复和定位结果，避免旧回执误指同名文件',
    'files.manager.browse': '筛选、分页、定位文件和返回期间，区分相同列表重发与次序变化，保护当前选择',
    'files.manager.action': '预览、转交、保存和复核均须当前操作确认；取消或换代时退役旧按钮',
    'workspace.apps.installed': '查找并启动安装包或查看详情时，保留同版本焦点，拒绝换版、移位和删除后的旧动作',
    'workspace.apps.access': '切换内置应用和连接后，复核、撤销与取消只能指向仍可用的当前方案',
    'remount.motion.replay': '区分合成帧与私有场景代次，中断后只重放仍归属于当前可见场景的事件',
    'remount.motion.owner': '新旧动画轨道交接时，控制、清理和最终绘制只作用于正确的所有者',
}

# These quotes are read-only even when another region owns the same file.
FILES = APP + 'file-manager.tsx'
MOTION = RUNE + 'motion.rs'
DOMAIN = 'crates/cavetto-motion/src/domain.rs'
REFERENCES = {
    'node.inspect.values': ((NODE_FORMAT, 'export function display('), (NODE_FORMAT, 'function flatInspectable('),
                            (NODE_FORMAT, 'function shallow(')),
    'node.inspect.format': ((NODE_FORMAT, 'function displayExpanded('), (NODE_FORMAT, 'function displayGetters('),
                            (NODE_FORMAT, 'function displayTypedArray('), (NODE_FORMAT, 'function numeric(')),
    'paint.renderer.tree': ((RUNE + 'renderer.rs', 'fn subtree_transform('),
                            (RUNE + 'renderer/rounded_clip.rs', 'fn clip_masks('),
                            (RUNE + 'renderer/custom_paint.rs', 'fn element(')),
    'paint.renderer.style': ((RUNE + 'renderer.rs', 'fn element('),),
    'workspace.desktop.scan': ((DESK, 'fn resource_action('),
                               (BUNDLED+'workspace.rs', 'fn take_desktop_request(')),
    'workspace.desktop.resource': ((DESK, 'fn finish_dispatch('), (DESK, 'struct Desktop {'),
                                   (BUNDLED+'workspace.rs', 'fn with_mounted_http_resource_context<T>(')),
    'profile.linux.verify': (('tools/linux_desktop.py', 'def package('),
                             ('tools/linux_desktop.py', 'def _assemble(')),
    'profile.linux.package': (('tools/linux_desktop.py', 'def build('),
                              ('tools/linux_desktop.py', 'def verify_binary('),
                              ('tools/linux_desktop.py', 'def deb_documents(')),
    'profile.launch.page': ((SITE_APP, 'function workspaceResources('),),
    'profile.launch.resources': ((SITE_APP, 'async function bundle('), (SITE_APP, 'async function asset('),
                                 (SITE_APP, 'async function closeWorkspace('), (SITE_APP, 'function stop(')),
    'storage.grants.connections': ((FOUNDATION, 'function builtinAccessStore('),
                                   (FOUNDATION, 'if (profile === "release" && !boot.installation && [')),
    'storage.grants.editing': ((FOUNDATION, 'if (builtinAccess && resources.boardArticleEdit === true) {'),
                               (FOUNDATION, 'function editingSource(')),
    'board.workspace.shared': ((FOUNDATION, 'function handleRemoval('), (FOUNDATION, 'function removalProjection('),
                               (APP + 'board-files-share-receiver.ts', 'function boardFileText(')),
    'board.workspace.article': ((BOARD, 'function beforeBoardAction('), (BOARD, 'function writePending(')),
    'files.manager.result': ((FILES, ('const publicResult = createMemo(() => {', '});')),
                             (FILES, 'function findFile('), (FOUNDATION, 'function checkLocalCopy('),
                             (WEB + 'site/files-webdav.js', 'function project(')),
    'files.manager.browse': ((FILES, 'interface FileState {'), (FILES, 'function locate('),
                             (BUNDLED + 'files_preview/projection.rs', 'fn home_files_payload(')),
    'files.manager.action': ((FILES, 'interface FileState {'), (FILES, ('const check = createMemo(() => {', '});')),
                             (FILES, ('const picker = createMemo(() => {', '});')),
                             (WEB + 'site/files-webdav.js', 'function claim('), (FOUNDATION, 'function setFilesSharePolicy(')),
    'workspace.apps.installed': ((DESK, 'fn launch('), (DESK, 'fn refresh('),
                                 (APP + 'workspace-ui.tsx', 'interface ShellState ')),
    'workspace.apps.access': ((BUILTIN_ACCESS, 'projection(invoker = this.pending?.invoker)'), (BUILTIN_ACCESS, 'async review('),
                              (BUNDLED + 'provider_access.rs', 'fn exact_save(')),
    'remount.motion.replay': ((DOMAIN, 'fn retire_surface('), (DOMAIN, 'fn retire_root('),
                              (SCENE + 'surface.rs', 'fn mount_surfaces(')),
    'remount.motion.owner': ((MOTION, 'fn ingest_providers('), (DOMAIN, 'fn scene_owner('),
                             (DOMAIN, 'fn submit_tracks_with_clip_rect_targets(')),
}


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
        hits = []
        for signature in mark if isinstance(mark, tuple) else (mark,):
            block = signature.split('\n')
            hits.extend(i for i, line in enumerate(text)
                        if line == block[0] and text[i:i + len(block)] == block)
        if len(hits) != 1 or hits[0] <= starts[-1][1]:
            raise Halt('missing, ambiguous or reordered implementation boundary in ' + key)
        starts.append((name, hits[0]))
    parts = defaultdict(list)
    hidden = 0
    for (name, start), (_, end) in zip(starts, starts[1:] + [(None, len(lines))]):
        body = ''.join(lines[start:end])
        if name:
            parts[f'{key}.{name}'].append((start + 1, end, body))
        else:
            hidden += len(body.encode())
    if hidden > SOURCE_BYTES:
        raise Halt('oversized read-only region ' + key)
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
