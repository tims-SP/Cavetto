#!/usr/bin/env python3
"""Check the published remount records offline. Optional original captures are hashed in place."""
import argparse
import csv
from hashlib import sha256
import io
import json
from pathlib import Path
import re

PIN = "bc7a8f4febf01779d331b916f0018feb58091c9f3f41e00792ae4e492c2e743b"
ORDER = ("linux","preview","control","sample","sham","collect")
COLUMNS = ("run cycle revision retired_frame motion_total host_kib tree_kib anon_kib nodes bounds "
           "listeners overlays gc_bytes gc_number major minor").split()


def check(ok, message):
    if not ok:
        raise ValueError(message)


def digest(file):
    h=sha256()
    with file.open("rb") as stream:
        for block in iter(lambda: stream.read(65536), b""):
            h.update(block)
    return h.hexdigest()


def compare_files(folder, source):
    files={}
    size=0
    for item in folder.rglob("*"):
        check(not item.is_symlink(),"symbolic link")
        if item.is_dir():
            continue
        check(item.is_file(),"unsupported file")
        files[item.relative_to(folder).as_posix()]=digest(item)
        size+=item.stat().st_size
    body="".join(f"{files[key]}  {key}\n" for key in sorted(files))
    check((len(files),size,sha256(body.encode()).hexdigest())==
          (source["files"],source["bytes"],source["tree_sha256"]),"unexpected archive")


def median_10(rows,column,start):
    values=sorted(row[column] for row in rows[start:start+10])
    return (values[4]+values[5])/2


def check_series(name,rows,summary):
    check(len(rows)==60,"wrong cycle count")
    frames=events=0
    first_overwrite=None
    desktop=name in ("linux","preview")
    sampled=name in ("sample","sham","collect")
    prior_gc=[0]*3
    for n,row in enumerate(rows,1):
        check(row[0]==name and row[1:3]==[n,6*n+1] and row[3]>frames and min(row[5:7])>0,
              "out-of-order input, frame or RSS")
        check(row[4]>84 if n==1 else row[4]==events+84,"unexpected Motion history")
        frames,events=row[3:5]
        if events>4096 and first_overwrite is None:
            first_overwrite=n
        check((row[7] is not None)==desktop,"mixed memory scopes")
        perf=desktop and n in (1,2,19,20,39,40,59,60)
        check(row[8:12]==([103,51,17,0] if perf else [None]*4),"unexpected live counters")
        if sampled:
            check(all(type(v) is int and 0<=v<2**32 for v in row[12:]) and
                  all(a<=b for a,b in zip(prior_gc,row[13:],strict=True)),"invalid engine counters")
            prior_gc=row[13:]
        else:
            check(row[12:]==[None]*4,"invented engine samples")
    check([events,events-4096,first_overwrite]==[summary[k] for k in
          ("motion_events","ring_evictions","first_eviction_cycle")],"wrong trace summary")
    columns=[5,6]+([7] if desktop else [])+([12] if sampled else [])
    check(summary["medians"]=={COLUMNS[k]:[median_10(rows,k,i) for i in (0,30,50)]
                                for k in columns},"wrong median")
    if sampled:
        check(rows[0][12:]==summary["closed_first"] and rows[-1][12:]==summary["closed_last"],
              "wrong first or last counter")


def check_cuts(records,series):
    arms=records["runs"]
    a,b=(arms[k]["cuts"] for k in ("sham","collect"))
    check(len(a)==len(b)==4,"missing interventions")
    last=0
    for n,(x,y) in enumerate(zip(a,b,strict=True),1):
        rev=x["revision"]
        check(last<rev==y["revision"]==90*n+1,"mismatched closed revision")
        for name,cut in (("sham",x),("collect",y)):
            before,after=cut["before"],cut["after"]
            row=series[name][(rev-1)//6-1]
            check(row[2]==rev and row[12]==cut["observed_bytes"] and
                  all(u<=v<=w for u,v,w in zip(before[1:],after[1:],row[13:],strict=True)),
                  "unmatched point")
            if name=="sham":
                check(before[1:]==after[1:] and cut["elapsed_ns"]>=0,"GC during sham")
            else:
                check(after[1]>before[1] and after[2]>before[2] and cut["elapsed_ns"]>0,
                      "no measured major GC")
        last=rev


def validate(folder,originals):
    raw=(folder/"summary.json").read_bytes()
    check(sha256(raw).hexdigest()==PIN,"summary differs from the published record")
    summary=json.loads(raw)
    blob=(folder/"series.csv").read_bytes()
    check(sha256(blob).hexdigest()==summary["series_sha256"],"series digest mismatch")
    rows=csv.reader(io.StringIO(blob.decode("ascii")))
    check(next(rows)==COLUMNS,"unexpected columns")
    series={k:[] for k in ORDER}
    for i,row in enumerate(rows):
        check(i<60*len(ORDER) and len(row)==len(COLUMNS) and row[0]==ORDER[i//60]
              and all(v=="" or re.fullmatch("0|[1-9][0-9]*",v) for v in row[1:]),"invalid row")
        series[row[0]].append([row[0],*[int(v) if v else None for v in row[1:]]])
    check(set(series)==set(summary["runs"]),"missing run")
    for name,data in series.items():
        check_series(name,data,summary["runs"][name])
    check_cuts(summary["intervention"],series)
    host=summary["intervention"]
    check(host["host_sha256"]!=summary["passive"]["host_sha256"] and
          host["cli_sha256"]==summary["passive"]["cli_sha256"] and
          host["build"]==summary["passive"]["build"],"diagnostic provenance changed")
    for role,original in originals.items():
        if role=="compact":
            check(digest(original)==summary["paired_windows"]["compact_sha256"],"wrong compact source")
        else:
            group="passive" if role in ("control","sample") else "intervention"
            compare_files(original,summary[group]["runs"][role])
    return len(series)*60


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--folder",type=Path,default=Path(__file__).resolve().parent)
    for k in ("compact",*ORDER[2:]):
        p.add_argument("--"+k,type=Path)
    args=vars(p.parse_args())
    base=args.pop("folder")
    originals={k:v for k,v in args.items() if v is not None}
    print("Verified",validate(base,originals),"closed cycles and",len(originals),"original input sets")
