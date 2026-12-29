#!/usr/bin/env python3
"""Formal Web 5c945 + Reader-only JS increment: distinguish input and service errors.

Real canvas file choices; one reader.js request is reset at the browser I/O
boundary. Service workers are blocked for this transport diagnostic so their
cache cannot hide that request. This is not offline acceptance.
"""
import argparse,hashlib,json,runpy,tempfile
from pathlib import Path
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--site',type=Path,required=True);p.add_argument('--out',type=Path,required=True)
a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
report={'scope':'formal Web 5c945 base plus Reader error classification increment; not newer candidate acceptance or offline acceptance','steps':[],'errors':[],'passed':False,'phase':'startup'}
report['assets']={name:hashlib.sha256((a.site/name).read_bytes()).hexdigest() for name in ['application.js','cavetto-foundation.js','reader.js','pkg/cavetto_rune_web_host_bg.wasm']}
LIBRARY="""async()=>{const {openLibrary}=await import('/cavetto-foundation.js');const l=await openLibrary();try{return {source:await l.read('reader-source.json',null),progress:await l.read('reader-progress.json',null)};}finally{l.close?.();}}"""
def rss(title):return ('<?xml version="1.0"?><rss version="2.0"><channel><title>Diagnostic</title><item><title>'+title+'</title><description>Actual bounded local article.</description></item></channel></rss>').encode()
with sync_playwright() as pw,tempfile.TemporaryDirectory(prefix='formal-reader-errors-') as profile,product['serve'](a.site,[]) as origin:
 context=pw.chromium.launch_persistent_context(profile,executable_path='/usr/bin/chromium',service_workers='block',viewport={'width':1400,'height':1500})
 page=context.new_page();page.on('pageerror',lambda error:report['errors'].append(str(error)))
 for old in context.pages:
  if old!=page:old.close()
 def node(key,text='',after=0):
  h=page.wait_for_function(product['LOOKUP'],arg={'snapshot':snapshot,'id':key,'text':text,'after':after},timeout=20000)
  try:return h.json_value()
  finally:h.dispose()
 def point(key):
  before=node(key);b=before['bounds'];xy=[b['x']+b['width']/2,b['y']+b['height']/2]
  assert page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy)
  return before,xy
 def click(key,target,text=''):
  before,xy=point(key);page.mouse.click(*xy);result=node(target,text,before['revision'])
  report['steps'].append({'input':key,'observed':target,'revision':result['revision'],'frame':result['frame']});return result
 def choose(data,feedback):
  before,xy=point('reader-open-feed')
  with page.expect_file_chooser() as event:page.mouse.click(*xy)
  event.value.set_files({'name':'diagnostic.xml','mimeType':'application/xml','buffer':data})
  result=node('reader-feed-status',feedback,before['revision']);report['steps'].append({'input':'reader-open-feed','feedback':result['name'],'revision':result['revision'],'frame':result['frame']});return result
 try:
  page.goto(origin);page.wait_for_function('()=>startup.hidden||!retry.hidden',timeout=70000);assert page.locator('#startup').is_hidden()
  snapshot=page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
  click('nav-reader','article-title');click('reader-source-menu','reader-open-feed')
  report['phase']='seed-real-source';choose(rss('Formal before'),'Local feed saved.');node('article-title','Formal before');before=page.evaluate(LIBRARY)
  report['phase']='actual-invalid-xml'
  invalid=choose(b'<?xml version="1.0"?><rss><channel><item>','Choose a UTF-8 RSS or Atom feed')
  assert page.evaluate(LIBRARY)==before;node('article-title','Formal before');report['invalidXmlFormat']=True
  page.screenshot(path=a.out/'invalid-xml.png')
  report['phase']='real-reader-worker-script-io-failure';intercepted=[]
  def fail_once(route):
   intercepted.append(route.request.url);route.abort('connectionreset')
  page.route('**/reader.js',fail_once,times=1)
  unavailable=choose(rss('Rejected valid source'),'Reader service is temporarily unavailable. Choose the file again.')
  assert len(intercepted)==1,intercepted
  assert page.evaluate(LIBRARY)==before;node('article-title','Formal before');report['serviceFailureKeptSource']=True
  page.screenshot(path=a.out/'worker-unavailable.png')
  report['phase']='reselect-valid-after-failure'
  choose(rss('Formal recovered'),'Local feed saved.');node('article-title','Formal recovered')
  after=page.evaluate(LIBRARY);assert after['source']!=before['source'];report['recovered']=True
  report['phase']='actual-invalid-utf8'
  choose(b'\xff','Choose a UTF-8 RSS or Atom feed')
  assert page.evaluate(LIBRARY)==after;node('article-title','Formal recovered');report['invalidUtf8Format']=True
  page.screenshot(path=a.out/'recovered-and-invalid-utf8.png')
  assert not report['errors'],report['errors'];report['passed']=True;report['phase']='complete'
 except Exception as error:
  report['failure']=str(error);page.screenshot(path=a.out/'first-failure.png');raise
 finally:
  (a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n');context.close()
print('PASS formal Web Reader invalid XML/UTF8 and service failure/retry remain distinct')
