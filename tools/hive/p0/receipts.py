"""Read-only triage across eight different evidence questions. No code execution by readers."""

from dispatch import *
from concurrent.futures import ThreadPoolExecutor
import subprocess as sp


def tail(p, n):
    return "\n".join((out / p).read_text().splitlines()[-n:])


def evaluate(item):
    name, question, source = item
    receipt = out / ("read-" + name + ".json")
    if receipt.exists():
        return
    prompt = f"""仅复核 Cavetto 本地验收数据中一个问题，不能运行命令或读取额外文件，不替代正式审查，不能批准发布。只返回一个简短 JSON 对象 {{"fact":"一句话结论","quote":"来自下方材料的一段连续原文，5至100字","limit":"一项未覆盖边界"}}，不要其他内容。问题：{question}
{source}"""
    print(name, "begin", datetime.datetime.now(), flush=True)
    try:
        reply = ask(wd, prompt, receipt, "read")
        ok = (
            5 <= len(reply["quote"]) <= 100
            and reply["quote"] in source
            and all(isinstance(reply[k], str) and reply[k].strip() for k in ("fact", "limit"))
        )
        print(name, "cited" if ok else "uncited", flush=True)
    except (sp.TimeoutExpired, Invalid, RuntimeError, KeyError) as e:
        print(name, type(e).__name__, flush=True)


def run():
    summary = json.loads((out / "evidence.json").read_text())
    startup = json.dumps(summary["startup"], ensure_ascii=False, indent=2)
    tasks = [
        ("wall", "两个实际超时分别等待了多久？重试结果如何？", tail("wall.log", 8)),
        ("inputs", "用首个真实输入的 CLI 耗时区分额外负载和无额外负载，不能把它称为显示时延。", startup),
        ("kit", "哪些原生交互包入口实测退出为0？", tail("release-1/native-kit.log", 8)),
        (
            "faults",
            "检查真实包的 Worker 与引擎故障是否被区分、是否恢复。",
            tail("release-1/fault.log", 12),
        ),
        ("strict", "第47轮触发的具体字段是什么？是否有会话数异常？", tail("observed.log", 25)),
        ("memory", "双端10轮常驻内存记录分别能否推出泄漏？", tail("release-1/pair.log", 3)),
        ("legacy", "仅依据测试名概括旧版本与错误版本限制，哪些不能推断？", tail("gov-linux.log", 24)),
        (
            "policy",
            "调度器迭代的具体风险和改善。",
            (here.parent / "phase2/runs/p0-cap/pick/change.patch").read_text() + tail("hive-test.log", 5),
        ),
    ]
    with ThreadPoolExecutor(max_workers=8) as pool:
        list(pool.map(evaluate, tasks))


if __name__ == "__main__":
    run()
