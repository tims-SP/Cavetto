from agents import *
repo=I/'verified/native-records'
a='apps/foundation/'
f='crates/cavetto-foundation-host/src/'
d='crates/cavetto-dev-host/src/'
c='crates/cavetto-core/src/'
g='crates/cavetto-capability-gateway/src/'
jobs=[];paths=set()
def add(name,kind,goal,*parts):
 lines=[]
 for path,start,end in parts:
  paths.add(path)
  lines.append(path+'\n'+'\n'.join((repo/path).read_text().splitlines()[start-1:end]))
 jobs.append((name,kind,goal+' 仅核对给出的应用功能和业务测试，优先给出可验证的真实用户缺口。禁止外部访问、修改文件或执行命令。只输出 {"finding":"结论","change":"最小修补建议或关键代码","test":"可独立验证的测试","limits":"范围限制"}。合计不超350个汉字。','\n'.join(lines)))
r=f+'feed/resources/'
b=(r+'delivery.rs',1,280)
v=(f+'feed/resources.rs',1,160)
t=(r+'tests.rs',57,320)
w=(a+'reader-registered-resources.ts',1,165)
add('flow','review','单次确认后取消、换页和迟到响应是否只影响当前操作？',b,(f+'feed.rs',432,535))
add('failure','test','检查同一个写入流程遇到断电、磁盘满或写冲突时保留旧阅读内容的断言。',b,t)
add('private','review','重新授权存储时是否残留前一次缓存？',v,(f+'provider_storage.rs',125,221),t)
add('restore','test','单来源缓存重读是否覆盖了空目录、旧来源地址和授权变化？',v,w,t)
add('ids','review','重新登记与来源变更时的旧 ID 清理及缺口。',v,(f+'feed/tests.rs',731,824))
add('mobile','test','iOS 在升级前后 Picker 开关与版本核对。',(f+'feed.rs',289,374),(f+'feed/tests.rs',832,913),(f+'feed/upgrade.rs',27,52))
add('files','develop','如何实现最小的 WebDAV 选择失效测试，核对原本控制器和用户看见的内容。',(a+'file-manager.tsx',292,530))
add('limit','develop','分析多来源缓存对单帧内存和绘制开销。',v,b,w)
add('stale','review','来源权限变化的等待与终止，哪些事件可能仍需重新发布？',b,(f+'workspace.rs',373,458))
add('controls','develop','列出应用层在等待确认、刷新时应该禁用的操作并保留取消。',(a+'feed-reader.tsx',75,252),(f+'feed.rs',412,508))
add('feedback','test','找出拒绝、失败、取消后的应用可见断言缺口。',t,(a+'feed-reader.tsx',145,230))
add('replay','review','对比实际调用处与发现契约，open 和 fork 对 overrides 的输入要求是否相同？',('crates/cavetto-runtime/src/lib.rs',3988,4090),('crates/cavetto-dev-mcp/src/schema/history.rs',46,110))
add('directory','test','重名和重复目录项不能显示旧记录，检查测试。',w,('tests/ts/run-reader-online-subscriptions.ts',192,379))
add('parsed','develop','Atom 嵌套文字标题如何保留空格并过滤非内容节点？',('crates/cavetto-host-feeds/src/lib.rs',135,390))
add('lease','review','在线刷新时撤销后立刻重授，是否会收下旧内容？',b,v,(f+'provider_storage.rs',132,196))
add('retry','develop','受损 JSON 缓存有哪些可以恢复的情况，如何提示且不丢原文件？',b,w)
add('aggregate','develop','最小可用的多来源聚合选择与同名条目返回定位如何写应用侧测试？',w,(a+'feed-reader.tsx',45,248))
add('active','review','Reader 关闭、移出页签、设备上下文变化，现有 pending 的释放路径是否完整？',(f+'workspace.rs',420,555),b)
add('titles','test','怎么用真实发布 VM 断言 Atom、JSON 两次替换后标题、换页都更新？',t,(a+'feed-reader.tsx',103,250))
add('revoke','review','站点撤销后剩余快照的可读性与按钮约束。',v,w,(a+'feed-reader.tsx',121,218))
print(claim_wave('records',sorted(paths),jobs,repo=repo))
