from dispatch import *


def apply_job(job, files, exclude=()):
    data = json.loads((out / (job + ".json")).read_text())
    paths = {p: wd / p for p in files}
    for p in paths.values():
        if not p.resolve().is_relative_to(wd) or p.is_symlink():
            raise Invalid("outside")
    texts = {k: v.read_text() if v.exists() else "" for k, v in paths.items()}
    if "code" in data:
        assert len(files) == 1
        body = data["code"].strip("\n")
        assert body and body not in texts[files[0]]
        texts[files[0]] += ("\n" if texts[files[0]] else "") + body + "\n"
    else:
        for i, e in enumerate(data["edits"]):
            if i in exclude:
                continue
            key = e["file"]
            old = e["old"]
            assert old and texts[key].count(old) == 1, (i, key)
            texts[key] = texts[key].replace(old, e["new"])
    for key, t in texts.items():
        paths[key].write_text(t)


if __name__ == "__main__":
    apply_job(sys.argv[1], sys.argv[2:])
