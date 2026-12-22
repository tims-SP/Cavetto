"""Check retries for exported media in the browser stores with release modules."""
import argparse
import ast
import hashlib
from io import BytesIO
import json
from pathlib import Path

from PIL import Image
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[2]
ORIGIN = "http://127.0.0.1/"
KEYS = ("images.json", "books.json", "books.previous.json")


def constant(file, name):
    tree = ast.parse((ROOT / "tools/e2e" / file).read_text())
    return next(ast.literal_eval(n.value) for n in tree.body if isinstance(n, ast.Assign)
                and n.targets[0].id == name)


cache = constant("run-web-cache-cleanup.py", "SCENARIO")
bridge = cache[cache.index("  const states ="):cache.index("  const host =")]
bridge = bridge.replace("initial:result(),", "fitsMailbox:()=>true, initial:result(),")
HOME = constant("run-web-media-receipts.py", "HOME")

SCENARIO = """async ({pins,backend,seed,keys})=>{
 const {foundation,openLibrary}=await import('/cavetto-foundation.js');
 const check=(ok,msg)=>{if(!ok)throw Error(msg)};
 const lib=await openLibrary();
 check(lib.backend===backend,'storage backend');
 const commits=[], attempts=[];
 const leaf=key=>String(key).split('/').at(-1);
 const tracked=key=>keys.includes(leaf(key))||/\\.(png|md)$/.test(String(key));
 if (backend==='OPFS') {
   const proto=FileSystemFileHandle.prototype, original=proto.createWritable;
   proto.createWritable=async function(...args) {
     const stream=await original.apply(this,args);
     if (tracked(this.name)) {
       attempts.push(this.name);
       const close=stream.close.bind(stream), name=this.name;
       stream.close=async()=>{await close();commits.push(name)};
     }
     return stream;
   };
 } else {
   for (const method of ['put','add']) {
     const proto=IDBObjectStore.prototype,original=proto[method];
     proto[method]=function(value,key) {
       const request=original.apply(this,arguments);
       if (tracked(key)) {
         attempts.push(leaf(key));
         this.transaction.addEventListener('complete',()=>commits.push(leaf(key)),{once:true});
       }
       return request;
     };
   }
 }
 if(seed) {
   await lib.writeHome('Documents/Red.png',new Uint8Array(seed.png));
   await lib.writeHome('Documents/Pages.txt',new TextEncoder().encode('One\\nTwo'));
 }
 window.clearWrites=()=>{commits.length=attempts.length=0};
 """ + bridge + """
 function transport(bundle,i) {
   if(i!==7)return open(bundle,i);
   const empty=()=>({revision:1,batches:[],nodes:1});
   return {initial:empty(),dispatch:empty,close(){},fitsMailbox:()=>true};
 }
 async function bundle(name) {
   if(!pins[name]) {
     check(name==='video.js','missing '+name);
     return {manifest:JSON.stringify({artifact_id:'video:release'})};
   }
   const response=await fetch('/apps/'+name+'.json',{integrity:pins[name],credentials:'omit',redirect:'error'});
   const {source,manifest}=await response.json();
   const raw=await crypto.subtle.digest('SHA-256',new TextEncoder().encode(source));
   check([...new Uint8Array(raw)].map(b=>b.toString(16).padStart(2,'0')).join('')===JSON.parse(manifest).artifact_digest,'release mismatch');
   return {source,manifest,builtinIntegrity:pins[name]};
 }
 const host=await foundation({...await bundle('shell.js'),feed:[],feedSource:'welcome'},transport,()=>{},()=>{},{bundle,open:transport});
 let turn=host.initial;
 window.act=async([owner,id])=>{
   turn=await host.dispatch([{scene_revision:turn.revision,target_node_id:owner*2**32+1,phase:'target',event_type:'click',public_id:id}]);
 };
 window.snapshot=async()=>{
   const records={}, stamps={};
   for(const key of keys) records[key]=await lib.read(key,null);
   if(backend==='OPFS'){
     const root=await (await navigator.storage.getDirectory()).getDirectoryHandle('cavetto-foundation');
     for(const [group, names] of [['images',['images.json']],['books',['books.json','books.previous.json']]]) {
       try {
         const dir=await (await (await root.getDirectoryHandle('sandboxes')).getDirectoryHandle(group)).getDirectoryHandle('business');
         for(const name of names)stamps[name]=(await(await dir.getFileHandle(name)).getFile()).lastModified;
       } catch(error) {if(error.name!=='NotFoundError')throw error;}
     }
   }
   return {records,stamps,commits:[...commits],attempts:[...attempts],images:states[5]?.receipt,books:states[6]?.receipt,
     imageStatus:states[5]?.status,bookStatus:states[6]?.status};
 };
}"""


def exercise(args):
    wire=args.wire.resolve()
    pins=json.loads((wire/"pins.json").read_text())
    args.profile.mkdir(mode=0o700)
    report=dict(backend=args.storage,host={},pins=pins,steps=[],errors=[])
    for name in ("cavetto-foundation.js","cavetto-builtin-access.js"):
        report["host"][name]=hashlib.sha256((ROOT/"platforms/web"/name).read_bytes()).hexdigest()
    print("inputs",json.dumps(report),flush=True)
    def serve(route):
        url=route.request.url
        if url==ORIGIN:
            route.fulfill(content_type="text/html",body="<!doctype html><body></body>")
        elif url.startswith(ORIGIN+"cavetto-") and "/" not in url[len(ORIGIN):] and url.endswith(".js"):
            route.fulfill(content_type="text/javascript",path=ROOT/"platforms/web"/url[len(ORIGIN):])
        elif url.startswith(ORIGIN+"apps/") and url.split("/")[-1][:-5] in pins:
            route.fulfill(content_type="application/json",path=wire/url.split("/")[-1])
        else:
            route.abort()
    png=BytesIO()
    Image.new("RGB",(5,3),"red").save(png,"PNG")
    def launch(browser,seed=False):
        ctx=browser.launch_persistent_context(str(args.profile),executable_path=args.executable,
            service_workers="block",args=["--disable-background-networking"])
        print("Chromium",ctx.browser.version,args.storage,flush=True)
        ctx.route("**/*",serve)
        if args.storage=="IndexedDB":
            ctx.add_init_script("Object.defineProperty(navigator.storage,'getDirectory',{value:undefined})")
        page=ctx.pages[0]
        page.on("pageerror",lambda e:report["errors"].append(str(e)))
        page.goto(ORIGIN)
        page.evaluate(SCENARIO,dict(pins=pins,backend=args.storage,keys=KEYS,
                                    seed=dict(png=list(png.getvalue())) if seed else None))
        return ctx,page
    def click(page,owner,id):
        page.evaluate("args=>act(args)",[owner,id])
    def nav(page,kind):
        click(page,0,"nav-home")
        click(page,4,"nav-"+kind)
    def snap(page,label):
        r=page.evaluate("snapshot()")
        print(label, {k:v for k,v in r.items() if k!="records"},flush=True)
        return r
    def file_bytes(page,destination,replace=None):
        opts={"file":destination}
        if replace is not None:
            opts["data"]=replace
        return bytes(page.evaluate(HOME,opts)["bytes"])
    def committed_keys(result):
        return sorted(x for x in result["commits"] if x in KEYS)
    with sync_playwright() as pw:
        ctx,p=launch(pw.chromium,True)
        try:
            expected={}
            for name,owner,item,initial in (
                ("images",5,"image",("image-import","image-rotate")),
                ("books",6,"book",("book-import","book-excerpt")),
            ):
                nav(p,name)
                for id in initial:
                    click(p,owner,id)
                click(p,owner,item+"-export")
                success=snap(p,name+" success")
                saved=success[name]
                if name=="books":
                    previous_good_checkpoint=success["records"]["books.previous.json"]
                assert saved["status"]=="saved",saved
                path=saved["file"]
                original=file_bytes(p,path)
                assert len(original)==saved["bytes"] and hashlib.sha256(original).hexdigest()==saved["sha256"]
                changed=bytes([original[0]^1])+original[1:]
                assert file_bytes(p,path,list(changed))==changed
                p.evaluate("clearWrites()")
                click(p,owner,item+"-export")
                first=snap(p,name+" first conflict")
                receipt=first[name]
                expected[name]=receipt
                assert receipt["status"]=="conflict" and receipt["file"]==path
                assert first[item+"Status"].startswith("Already exists. Existing file unchanged.")
                assert first["records"][name+".json"]["receipt"]==receipt and file_bytes(p,path)==changed
                expected_keys=[name+".json"] if name=="images" else ["books.json","books.previous.json"]
                assert committed_keys(first)==expected_keys and sorted(first["commits"])==expected_keys
                p.evaluate("clearWrites()")
                click(p,owner,item+"-export")
                again=snap(p,name+" identical conflict")
                assert again[name]==receipt and again["records"][name+".json"]["receipt"]==receipt
                assert file_bytes(p,path)==changed
                if args.reference_before_fix:
                    assert sorted(again["commits"])==expected_keys,again["commits"]
                else:
                    assert not again["commits"] and not committed_keys(again)
                    assert not any(key in KEYS for key in again["attempts"])
                    assert again["records"]==first["records"] and again["stamps"]==first["stamps"]
                if name=="images":
                    assert receipt.get("copyDigest")==saved["sha256"] and receipt.get("copyFor")
                    # Same path but a changed copy offer must still update the index.
                    file_bytes(p,path,list(original))
                    p.evaluate("clearWrites()")
                    click(p,owner,item+"-export")
                    transition=snap(p,"images changed conflict")
                    assert transition[name]["file"]==path and transition[name]["status"]=="conflict"
                    assert "copyDigest" not in transition[name] and committed_keys(transition)==expected_keys
                    expected[name]=transition[name]
            durable=snap(p,"before cold reopen")["records"]
        finally:
            ctx.close()
        ctx,p=launch(pw.chromium)
        try:
            for name in ("images","books"):
                nav(p,name)
                data=snap(p,name+" cold reopen")
                assert data[name]==expected[name] and data["records"]==durable
                assert not data["commits"] and not data["attempts"]
            assert not report["errors"],report["errors"]
            if not args.reference_before_fix:
                # A first conflict may have committed its index while the
                # recovery copy stayed at the last successful export.
                p.evaluate("""async checkpoint=>{
                  const {openLibrary}=await import('/cavetto-foundation.js');
                  const lib=await openLibrary();
                  try {await lib.store('books.previous.json',checkpoint);}
                  finally {lib.close?.();}
                }""",previous_good_checkpoint)
        finally:
            ctx.close()
        if not args.reference_before_fix:
            ctx,p=launch(pw.chromium)
            try:
                nav(p,"books")
                old=snap(p,"cold reopen with older Books checkpoint")
                assert old["books"]==expected["books"] and not old["commits"]
                assert old["records"]["books.previous.json"]==previous_good_checkpoint
                click(p,6,"book-export")
                repaired=snap(p,"same conflict refreshes older Books checkpoint")
                assert committed_keys(repaired)==["books.json","books.previous.json"]
                assert repaired["records"]==durable and repaired["books"]==expected["books"]
                p.evaluate("clearWrites()")
                click(p,6,"book-export")
                done=snap(p,"repaired checkpoint retained")
                assert not done["commits"] and not any(key in KEYS for key in done["attempts"])
                assert done["records"]==durable and done["stamps"]==repaired["stamps"]
                assert not report["errors"],report["errors"]
            finally:
                ctx.close()
    print("REPRODUCED" if args.reference_before_fix else "PASS",args.storage,flush=True)


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--storage",choices=["OPFS","IndexedDB"],required=True)
    parser.add_argument("--wire",type=Path,required=True)
    parser.add_argument("--profile",type=Path,required=True)
    parser.add_argument("--executable",default="/usr/bin/chromium")
    parser.add_argument("--reference-before-fix",action="store_true")
    args=parser.parse_args()
    assert __debug__
    exercise(args)
