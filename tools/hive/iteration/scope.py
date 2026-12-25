from agents import *
from collections import defaultdict
d=json.loads((I/'inputs/185.json').read_text())
parts={k:k+' '+v.split('\n##')[0] for k,v in re.findall(r'^### (D\d+) (.*?)(?=^### |^## |\Z)',d['body'],re.S|re.M)}
extra=['exchange.rs index.ts','tasks.rs admission.rs','launch_limits.rs','native_hosts.rs','credential_vault.rs credentials.rs','native_hosts.rs android_camera.rs','file-manager.tsx','reader-online-subscriptions.ts reader-subscription-cache.ts run-web-reader.py','images.tsx','books.tsx','video.tsx','staging-board.tsx','presentation.rs','docs/design-system/README.md','docs/brand/apple-app-icons.md','docs/ARCHITECTURE_CLEANUP_PLAN.zh-CN.md','crates/cavetto-dev-mcp/src/lib.rs','packages/ui-kit/registry.json','test_uik_chart.mjs','calendar.tsx test_uikit_calendar.mjs','data_content.tsx','data_content.tsx','carousel-drag.ts test_carousel_drag.mjs','test_uik_codeblock_trace.mjs','test_uikit_interaction.mjs','crates/cavetto-rune-host-renderer/src/capabilities.rs','tools/trace-viewer/viewer.js','native_hosts.rs','run-linux-startup.py run-preview-startup.py']
patts=['version|feature|provider|operation|declar|discov','resum|pending|watch|cursor|restart|persist','limit|budget|memory|heap|gc|jit','location|sensor|battery|window|display|notification|microphone|network','credential|keychain|vault|secret|backend|unavailable','camera|pick|clipboard|directory|file\.','remote|directory|local|folder|rename|move|import|search|copy|delete','refresh|offline|rss|atom|opml|cache|online|json.feed','tag|album|collection|search|metadata','epub|chapter|page|progress|bookmark','speed|rate|stream|remote|clock|resume|caption|audio|subtitle|cast','history|remove|share|collect|drop|image|file|send|save|deliver','shell|skin|widget|panel','p2|p4|p5|交互|动效','图标|icon','clippy|rustfmt|检查','schema|properties|tools_manifest|anyof','version|install|package|registry|update','series|legend|ticks|axis|chart|plot|test\\(','range|keyboard|disabled|cancel|test\\(','attachment|onPick|fileName|preview|drop','message|anchor|followTail|scroll','carousel|swipe|drag|snap','codeblock|trace|test\\(','keyboard|disabled|gesture|test\\(','supported|draw|proxy|track|blur|fallback','markup|annotat|replay|determin|export','support|unavailable|pending|platform','startup|metric|bench|latency|overhead|load']
tracked=set(git(N,'ls-files').splitlines()); paths=[]; jobs=[]
for key,txt in sorted(parts.items()):
 idx=int(key[1:])-1
 files=[p for p in re.findall(r'(?:docs|crates|tools|apps|packages)/[a-zA-Z0-9.\-_/]+',txt) if p in tracked]
 for token in extra[idx].split():
  match=sorted([p for p in tracked if p==token or p.endswith('/'+token)],key=lambda p: (not p.startswith('crates/cavetto-'),len(p),p))
  if match and match[0] not in files:files.append(match[0])
 docs=[p for p in files if p.startswith('docs/')]
 code=[p for p in files if p not in docs]
 content=txt[:540]
 for path in code+docs[:1]:
  lines=(N/path).read_text().splitlines()
  candidates=[f'{n}: {line.strip()[:150]}' for n,line in enumerate(lines,1) if re.search(patts[idx],line,re.I)]
  if not candidates:continue
  cap=18 if path in code else 6
  if len(candidates)>cap:candidates=[candidates[round(i*(len(candidates)-1)/(cap-1))] for i in range(cap)]
  content+='\n'+path+'\n'+'\n'.join(candidates)
  paths.append(path)
 if key=='D14':
  content+='\n'+str(sorted(p for p in tracked if p.startswith('docs/design-system/') and p.endswith('.md')))
 goal='据本次提交的摘录评估 #185 子项。以实现和测试为准，不把已完成部分当新需求；找出尚需核实的一个具体缺口或反例。不要输出敏感值或声称运行测试。仅输出 {"finding":"现有实现","evidence":"逐字复制一条带行号的原文，必须在输入中","next":"最小待核项或回归测试","certainty":"partial或unclear或test-only"}。中文总计不超过180字。'
 jobs.append((key.lower(),'read',goal,content[:5000]))
 (I/'inputs'/(key+'.txt')).write_text(content[:5000])
assert len(jobs)==29
paths=sorted(set(paths))
subprocess.run([I/'prep','inventory',*paths],check=True)
claim_wave('inventory',paths,jobs)
