"""Refresh historical problem locations from the exact Git tree before triage."""
import re
from pathlib import Path
import sys
import subprocess
from collections import defaultdict

POOL = Path(__file__).resolve().parent.parent
I = POOL / "iteration"
sys.path.insert(0, str(I))


def contexts(repo):
    tracked = set(subprocess.check_output(["git","ls-files"],cwd=repo,text=True).splitlines())
    for f in sorted((I/"inputs").glob("D[0-9][0-9].txt")):
        lines = f.read_text().splitlines()
        anchors = defaultdict(list)
        path = None
        for line in lines[4:]:
            if not line.strip():
                path = None
            if line in tracked and line.startswith(("crates/", "tools/", "apps/", "docs/", "packages/")) and line.endswith((".rs",".md",".js",".tsx",".ts",".mjs",".py",".json")):
                path = line
                anchors[path]
                continue
            match = re.match(r"^(\d+): (.+)", line)
            if path and match:
                anchors[path].append((int(match[1]),match[2]))
        snippets = []
        for name, points in anchors.items():
            p = repo/name
            if not p.is_file() or p.is_symlink() or not p.resolve().is_relative_to(repo.resolve()):
                continue
            current = p.read_text().splitlines()
            shown = set()
            for index, value in points:
                # Preserve only verified locations. Never use old source text as current evidence.
                hits = [n for n,row in enumerate(current,1) if row.strip().startswith(value.strip())]
                if hits:
                    target = min(hits,key=lambda n:abs(n-index))
                    shown.update(range(max(1,target-1),min(len(current),target+1)+1))
            if not shown:
                shown.update(range(1,min(len(current),20)+1))
            excerpt = "\n".join(f"{n}: {current[n-1][:260]}" for n in sorted(shown))
            snippets.append(name+"\n"+excerpt[:max(1200,6700//len(anchors))])
        yield f.stem.lower(),"\n".join(lines[:4]),list(anchors),"\n".join(snippets)


if __name__=="__main__":
    from agents import claim_wave
    repo=I/"verified/source-guide"
    jobs=[]
    paths=set()
    for key, goal, names, text in contexts(repo):
        paths.update(names)
        jobs.append((key,"develop",goal+'\n依据现行源码片段核查历史假设（可能已解决），仅给出一个尚需实测或实现的独立增量。不要从缺少片段推断功能缺失。不可访问其他文件或网络。输出 {"path":"材料中的路径","line":正整数,"quote":"该行原文子串","state":"present|gap|unknown","outcome":"给用户交付什么","contract":"共享契约","acceptance":"可实际执行的正反例及预期","unknown":"需核实或协调的依赖"}，总计不超280汉字。',text))
    print(len(jobs),len(paths),flush=True)
    print(claim_wave("flowprobe",sorted(paths),jobs,repo=repo))
