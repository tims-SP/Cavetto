"""Controlled UI boundary contrasts. All replacements stay in disposable local fixtures."""
B='board-list'
D='board-document'
A='book-annotations'
K='book-search'
S='reader-subscriptions'
SUITES={B:B,D:D,A:K,K:K,S:S}
TOPIC={B:'M1-SAVE',D:'M1-SAVE',A:'M4-MEDIA',K:'M4-MEDIA',S:'M4-SOURCE'}
RULES={
    'rank-order':(B,'other.id < id','other.id > id','同名且有很长相同前缀的两篇文章，交换输入列表时排名应保持一致。'),
    'rank-prefix':(B,'let length = 16','let length = 15','同名文章用于区分的首段显示长度有无公共要求。'),
    'rank-ceiling':(B,'length < 24','length < 23','两个文章编号在第 24 位才分歧，优先显示最短区分前缀还是排名。'),
    'label-utf8':(B,'bytes+size>512','bytes+size>=512','中英混合摘录正好到 512 字节时，末尾是否应完整显示。'),
    'short-label':(B,'shortened:text.length !== value.length','shortened:false','判断列表如何向用户表示文字已被截断，给出能观察到缩短标志的查询。'),
    'first-reference':(B,'input.articles.length>64','input.articles.length>=64','文章引用次数到达 64 的边界应可视，如何构造 64 条合法引用。'),
    'title-width':(B,'[...item.title].length<=1024','[...item.title].length<1024','含补充平面字符的标题到 1024 个码点，边界值与 UTF-16 长度怎样区分。'),
    'old-position':(B,'Math.min(oldPosition,Math.max(0,ids.length-1))','0','中间项移除后应保留附近选择，怎样排除总是选择首项的行为。'),
    'board-max':(D,'entries.length > BOARD_ENTRIES','entries.length >= BOARD_ENTRIES','最大条目数恰好达到上限时仍可加载。'),
    'board-passage':(D,'(value.passage as number) < 1','(value.passage as number) <= 1','首段摘录和无效零段有何区别。'),
    'board-utf8-small':(D,'point < 0x80 ? 1','point < 0x7f ? 1','单字节字符计数的最高码位，是否有直接判据。'),
    'board-utf8-middle':(D,'point < 0x800 ? 2','point < 0x7ff ? 2','二字节与三字节交界字符如何验证。'),
    'board-utf8-large':(D,'point < 0x10000 ? 3','point < 0xffff ? 3','三字节与四字节跨平面字符的字节统计。'),
    'directory-room':(S,'entries.length >= 32','entries.length >= 31','第 32 个可用位置与输入重复共同出现，计数是否准确。'),
    'directory-folders':(S,'{ ...entry };','{ ...entry, folder:"" };','成功导入后目录字段必须保留，如何检测跨记录串改。'),
    'directory-clone':(S,'directory.entries.map(entry => ({ ...entry }))','directory.entries.slice()','修改生成的候选后旧目录是否按值隔离，判断这是公开行为还是实现细节。'),
    'directory-copy':(S,'const selected = { ...entry }','const selected = entry','预览条目和结果是否相互独立，避免给没有契约依据的纯对象身份加限制。'),
    'directory-skips':(S,'let skipped = preview.skipped','let skipped = 0','分离解析时已跳过与合并时新跳过的数量。'),
    'book-trim':(K,'searchText(query).trim()','searchText(query)','前后空白在检索键和高亮中是否一致。'),
    'book-key':(K,'key.length > 256','key.length >= 256','搜索串恰好达到上限时应否保留。'),
    'book-total':(K,'(chunk.total as number) > 120000','(chunk.total as number) >= 120000','用单个小数据块验证总段数上限，无需生成整本书。'),
    'book-page':(K,'chunk.passages.length > 16','chunk.passages.length >= 16','一批返回恰好 16 条片段，区分单段分片和多段分页。'),
    'book-fragment':(K,'size > 4096','size >= 4096','一个片段正好 4096 字节，检索跨片段字符。'),
    'book-window':(K,'bytes > 16 * 1024','bytes >= 16 * 1024','合并批次总字节跨边界，每个片段仍满足单片限制。'),
    'book-accent':(K,'previous.query.normalize("NFD")','previous.query','组合重音字符在查询与正文的对照。'),
    'book-order':(K,'.sort((a, b) => a - b)','.sort((a, b) => b - a)','结果去重后是否按段落位置排序。'),
    'book-space':(K,'text = text.slice(1)','text = text.slice(0)','段尾空格和下一段开头空白重合时试验检索。'),
    'book-start':(K,'matches.add(origin)','matches.add(position)','跨页的匹配归属第一段还是末段。'),
    'book-note-limit':(A,'bytes > 4096','bytes >= 4096','正好 4096 字节的笔记应和更大值有不同结果。'),
    'book-note-utf8':(A,'point < 65536 ? 3','point < 65535 ? 3','笔记长度以字节计时非基本平面的临界字符是否影响刚好满额。'),
}

def src(module):return 'apps/foundation/'+module+'.ts'
def test(module):return 'tests/ts/run-'+SUITES[module]+'.ts'
def generate(repo):
    tasks={}
    for key,(mod,old,new,goal) in RULES.items():
        path=src(mod)
        text=(repo/path).read_text()
        if text.count(old)!=1:raise ValueError('stale case '+key)
        start=text[:text.index(old)].count('\n')+1
        lines=(repo/test(mod)).read_text().splitlines()
        parts=[(path,max(1,start-17),start+17),(test(mod),1,min(len(lines),56))]
        if len(lines)>57:parts.append((test(mod),max(57,len(lines)-44),len(lines)))
        tasks[key]=(4,TOPIC[mod],goal,*parts)
    return tasks

def witness(key):
    return '将对隔离副本中的这个局部行为做差分测试。判断验收应从公开接口验证什么，给一个最小可执行正反例。只改变单项逻辑作实验，产品文件未改。对照行为 '+RULES[key][1]+' 变为 '+RULES[key][2]+'。不要把对照副本的问题当作原产品缺陷。'
