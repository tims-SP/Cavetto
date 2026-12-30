#!/usr/bin/env python3
"""Frozen 5c945 standalone Preview: legal RSS transport failure recovery.

Each fault is injected once on the actual browser /bridge/feed/parse request.
No application/VM actions or storage writes are injected. Reported scope stays
on the frozen candidate, independently of newer working-tree candidates.
"""
import argparse
import asyncio
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
from playwright.async_api import async_playwright

p=argparse.ArgumentParser(description=__doc__)
for key in ('bridge','web-root','out'):p.add_argument('--'+key,type=Path,required=True)
p.add_argument('--variant',choices=['unpatched-base','reader-error-increment'],required=True)
a=p.parse_args();a.out.mkdir(parents=True,exist_ok=False)
sha=lambda path:hashlib.sha256(path.read_bytes()).hexdigest()
assert sha(a.bridge)=='b4db731821c32f7fad00241a3f0157f256c60686ccb01ce491de4835875c120b'
candidate=json.loads((a.web_root/'source-inputs.json').read_text())['candidate']
assert candidate=='5c945cb715a3c3a572007473f7d45ff223cdc53c'
product=runpy.run_path(str(Path(__file__).with_name('run-web-product.py')))
report={'scope':'5c945 Preview base plus explicitly named Reader error variant; not newer candidate acceptance','variant':a.variant,
 'candidate':candidate,'bridge':sha(a.bridge),'faults':[],'steps':[],'errors':[],'passed':False,'phase':'startup'}
report['artifacts']={name:sha(a.web_root/name) for name in ['pkg/cavetto_rune_web_host_bg.wasm','pkg/cavetto_spidermonkey.wasm','dist/feed-reader.debug.js','platforms/web/cavetto-foundation.js']}
LIBRARY="""async()=>{const {openLibrary}=await import('/platforms/web/cavetto-foundation.js');const l=await openLibrary();try{return {source:await l.read('reader-source.json',null),progress:await l.read('reader-progress.json',null)};}finally{l.close?.();}}"""

def rss(title,two=False):
 body=' '.join('Paragraph '+str(i)+' '+('Bounded local reading content. '*12) for i in range(40))
 items=f'<item><title>{title} 1</title><description>First article.</description></item>'
 if two:items+=f'<item><title>{title} 2</title><description>{body}</description></item>'
 return f'<?xml version="1.0"?><rss version="2.0"><channel><title>Local diagnostic</title>{items}</channel></rss>'.encode()

async def main():
 with tempfile.TemporaryDirectory(prefix='cavetto-preview-rss-') as temp:
  temp=Path(temp);ready=temp/'ready.json';log=(a.out/'bridge.log').open('w');(a.out/'bridge.log').chmod(0o600)
  process=subprocess.Popen([str(a.bridge),'--bundle','dist/shell.debug.js','--framework','foundation','--web-root',str(a.web_root),
   '--web-listen','127.0.0.1:0','--listen','127.0.0.1:0','--ready-file',str(ready),'--data-dir',str(temp/'data')],cwd=a.web_root,stdout=log,stderr=subprocess.STDOUT)
  try:
   for _ in range(800):
    if ready.exists():break
    assert process.poll() is None,'Bridge stopped before ready'
    await asyncio.sleep(.05)
   assert ready.exists(),'No Bridge ready descriptor';ready.chmod(0o600)
   connection=json.loads(ready.read_text())
   async with async_playwright() as pw:
    context=await pw.chromium.launch_persistent_context(str(temp/'browser'),executable_path='/usr/bin/chromium',viewport={'width':1400,'height':1800})
    page=await context.new_page();page.on('pageerror',lambda error:report['errors'].append(str(error)))
    for old in context.pages:
     if old!=page:await old.close()
    async def node(key,text='',after=0):
     h=await page.wait_for_function(product['LOOKUP'],arg={'snapshot':snapshot,'id':key,'text':text,'after':after},timeout=20000)
     try:return await h.json_value()
     finally:await h.dispose()
    async def point(key):
     before=await node(key);b=before['bounds'];canvas=await page.locator('canvas[data-rune-canvas]').bounding_box()
     xy=[canvas['x']+b['x']+b['width']/2,canvas['y']+b['y']+b['height']/2]
     assert await page.evaluate("([x,y])=>document.elementFromPoint(x,y)?.matches('canvas[data-rune-canvas]')",xy),(key,xy)
     return before,xy
    async def click(key,target,text=''):
     report['phase']=key;before,xy=await point(key);await page.mouse.click(*xy);observed=await node(target,text,before['revision'])
     report['steps'].append({'input':key,'observed':target,'revision':observed['revision'],'frame':observed['frame']});return observed
    async def choose(data,target='reader-feed-status',text='Local feed saved.'):
     before,xy=await point('reader-open-feed')
     async with page.expect_file_chooser() as event:await page.mouse.click(*xy)
     chooser=await event.value;await chooser.set_files({'name':'local.xml','mimeType':'application/xml','buffer':data})
     return await node(target,text,before['revision'])
    async def stored():return await page.evaluate(LIBRARY)
    try:
     await page.goto(connection['preview_url']);await page.locator('#cavetto-startup').wait_for(state='hidden',timeout=70000)
     assert await page.locator('#cavetto-preview-hud').is_visible()
     snapshot=await page.evaluate_handle("async()=>(await import('/pkg/cavetto_rune_web_host.js')).cavetto_web_snapshot")
     await click('nav-reader','article-title');await click('reader-source-menu','reader-open-feed')
     for mode in ['busy','timeout','disconnect']:
      report['phase']='seed-'+mode
      await choose(rss('Before '+mode,True))
      await click('reader-source-menu','article-title','Before '+mode+' 1')
      await click('article-next','article-title','Before '+mode+' 2')
      old_page=await node('article-page');assert old_page['name'].startswith('Next page · 1 / '),old_page
      await click('article-page','article-page','Next page · 2 / ')
      before=await stored();assert before['progress']['page']==1,before['progress']
      await click('reader-source-menu','reader-open-feed')
      old_title=(await node('article-title'))['name'];old_position=(await node('article-page'))['name']
      fault={'mode':mode,'legalXmlSha256':hashlib.sha256(rss('Rejected '+mode,True)).hexdigest(),'beforeProgress':before['progress']}
      used=False;release=asyncio.Event();late_done=asyncio.Event()
      async def route_request(route):
       nonlocal used
       if used:await route.continue_();return
       used=True;fault['actualRequestBytes']=len(route.request.post_data_buffer or b'')
       if mode=='busy':await route.fulfill(status=429,content_type='text/plain',body='The local Reader could not process this file. Try again.')
       elif mode=='disconnect':await route.abort('connectionreset')
       else:
        response=await route.fetch();assert response.status==200
        fault['lateNativeResponseSha256']=hashlib.sha256(await response.body()).hexdigest()
        await release.wait()
        try:await route.fulfill(response=response);fault['lateFulfill']='sent after replacement'
        except Exception as error:fault['lateFulfill']='transport already aborted: '+type(error).__name__
        finally:late_done.set()
      await page.route('**/bridge/feed/parse',route_request)
      report['phase']='fault-'+mode
      try:
       failed=await choose(rss('Rejected '+mode,True),text='')
       assert used,'Fault did not intercept the real request'
       assert (await node('article-title'))['name']==old_title
       assert (await node('article-page'))['name']==old_position
       assert await stored()==before,'Failed transport changed stored source or progress'
       fault.update({'failureRevision':failed['revision'],'failureFrame':failed['frame'],'feedback':failed['name'],'oldArticleAndProgressUnchanged':True})
       await page.screenshot(path=a.out/(mode+'-failed.png'))
       report['faults'].append(fault)
       expected_feedback={'busy':'Reader is busy. Wait a moment and choose the file again.','timeout':'Reader request timed out. Choose the file again.','disconnect':'Reader connection failed. Check the connection and choose the file again.'}[mode]
       report['phase']='feedback-'+mode
       assert failed['name']==expected_feedback,{'mode':mode,'actual':failed['name'],'expected':expected_feedback}
       report['phase']='recover-'+mode
       recovered=await choose(rss('Recovered '+mode))
       await node('article-title','Recovered '+mode+' 1',failed['revision'])
       after=await stored();assert after['source']!=before['source']
       fault.update({'recoveryRevision':recovered['revision'],'recoveryFrame':recovered['frame']})
       if mode=='timeout':
        release.set();await asyncio.wait_for(late_done.wait(),10)
        await page.evaluate('()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))')
        assert (await node('article-title'))['name']=='Recovered '+mode+' 1'
        assert await stored()==after,'Late old response overwrote the replacement source or progress'
        fault['lateResultDidNotOverwrite']=True
       await page.screenshot(path=a.out/(mode+'-recovered.png'))
      finally:
       release.set();await page.unroute('**/bridge/feed/parse',route_request)
     report['phase']='invalid-xml-format-feedback'
     before_invalid=await stored();old_title=(await node('article-title'))['name']
     invalid=await choose(b'<?xml version="1.0"?><rss><channel><item>',text='Choose a UTF-8 RSS or Atom feed')
     assert await stored()==before_invalid
     assert (await node('article-title'))['name']==old_title
     report['invalidXml']={'feedback':invalid['name'],'revision':invalid['revision'],'frame':invalid['frame'],'sourceAndProgressUnchanged':True}
     await page.screenshot(path=a.out/'invalid-xml.png')
     assert not report['errors'],report['errors'];report['passed']=True;report['phase']='complete'
    except Exception as error:
     report['failure']=str(error);await page.screenshot(path=a.out/'first-failure.png');raise
    finally:await context.close()
  finally:
   if process.poll() is None:
    process.terminate()
    try:process.wait(timeout=10)
    except subprocess.TimeoutExpired:process.kill();process.wait(timeout=5)
   log.close();(a.out/'report.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n')
asyncio.run(main())
print('PASS',a.variant,'5c945 Preview transport recovery and distinct format feedback')
