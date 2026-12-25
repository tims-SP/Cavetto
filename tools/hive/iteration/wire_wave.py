from agents import *
repo=I/'verified/desktop-wire'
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
p=d+'sm_host/desktop/'
flow=(p+'resource_dialog.rs',1,335)
base=(d+'sm_host/desktop.rs',307,489)
dialog=(p+'resource_dialog/prompt.rs',1,125)
test=(p+'resource_dialog/tests.rs',1,210)
add('receiver','review','确认窗口的安装身份、真实点击与二次检查。',flow,base)
add('drop','review','进程退出、授权变化、页面切换或超时期间的回收。',flow,dialog)
add('test','test','对比集成测试和 UI 入口，核对等待状态的可观察证据。',test,flow)
add('desktop','review','原生授权窗口支持的平台行为，检查脚本传参与长 URL 交互。',dialog,flow)
add('data','review','对照内存状态与离线页，找出可能覆盖或展示错误稿件的场景。',flow,(f+'feed/resources/delivery.rs',65,290))
add('real','test','现有接收端和真实 OS 操作测试哪些路径尚未相互验证？',test,(p+'resource_confirmation.rs',150,340))
add('lifetime','review','核对阅读回执标识、状态更新与退出后不再显示。',flow,(f+'feed/resources/delivery.rs',1,229))
add('aggregate','develop','按真实用户需求给出多来源聚合列表的最少改动，避免重复和错读。',(a+'feed-reader.tsx',45,248),(a+'reader-online-subscriptions.ts',1,122))
add('position','develop','首次聚合选中某来源第二篇，然后回到首篇，如何保留各自页码？',(a+'feed-reader.tsx',66,253))
add('ambiguous','test','构造重名文章跨来源的实际操作测试，包含地址改变。',('tests/ts/run-reader-online-subscriptions.ts',150,293))
add('dormant','review','对比普通签名保存与可恢复保存，缺少 live_save_approval 时的真实行为。',(f+'save/admission.rs',61,131),(f+'save_mounts.rs',738,825),(f+'provider_access.rs',716,799))
add('stored','review','检查关闭重启后可恢复的保存与普通权限各自预期。',(f+'provider_access.rs',355,439),(f+'save_mounts/tests/registered.rs',225,320))
add('progress','review','在线阅读持久化恢复时来源句柄变更，如何保留位置又不串来源？',(a+'feed-reader.tsx',72,139),(a+'reader-registered-resources.ts',1,125))
add('snippets','develop','已有摘录分享入口如何支持来自在线订阅的正文并明确授权？',(a+'feed-reader.tsx',215,268),(a+'books.tsx',196,254),(f+'provider_access.rs',95,160))
add('relay','review','模拟全部响应前缀处理逻辑与多字节文本边界。',(f+'feed/resources/delivery.rs',166,307),(a+'reader-registered-resources.ts',1,123))
add('replay','review','确认工具发现兼容重放序号映射和数组规则，是否缺少独立证据？',('crates/cavetto-dev-mcp/src/schema/history.rs',36,122),('crates/cavetto-dev-mcp/src/schema/tests.rs',65,91),('crates/cavetto-runtime/src/lib.rs',3993,4073))
add('chapters','test','把 Web 章节判断移入书籍组件时，兼容不完整索引及原生版本的边界测试。',(a+'book-chapters.ts',1,72),('tests/ts/run-foundation-media.ts',970,1028))
add('style','review','外观设置损坏、临时不可写、恢复后重试应如何反馈。',(a+'book-appearance.ts',1,62),('platforms/web/cavetto-foundation.js',3131,3180))
add('followup','test','验证原生二次确认后失败不会自动网络重试，使用本机受控环境。',test,(p+'resource_confirmation.rs',15,142))
add('cancel','review','检查主机当前来源取消时，多来源按钮可见与误操作风险。',(a+'feed-reader.tsx',102,228),flow)
print(claim_wave('desktopwire', sorted(paths), jobs,repo=repo))
