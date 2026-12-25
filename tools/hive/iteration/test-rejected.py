from pathlib import Path
import ast
p=Path('tools/e2e/run-web-books.py')
s=p.read_text()
s=s.replace("a=p.parse_args()",'''p.add_argument('--stale-edit',action='store_true',help="Queue a real edit and click from the same frame, then retry manually")
a=p.parse_args()
if a.rapid and a.stale_edit:p.error("Use one timing condition at a time")''')
s=s.replace("""  def fill(key,value):""","""  def stale_edit(field,button,value):
   # Hold the two genuine DOM commands at the queue boundary. Release their
   # original handles in order, without changing a revision, event or reply.
   page.evaluate('''async () => {
    const {SpiderMonkeyWorker} = await import('/cavetto-spidermonkey.js');
    const proto = SpiderMonkeyWorker.prototype, post = proto.postMessage, held = [];
    proto.postMessage = function(command) {
      if (!command.resolveInput) return post.call(this, command);
      held.push(() => post.call(this, command));
    };
    window.releaseEditPair = () => {
      proto.postMessage = post;
      delete window.releaseEditPair;
      for (const deliver of held) deliver();
      return held.length;
    };
   }''')
   before,xy=point(field)
   page.mouse.click(*xy);page.keyboard.press('Control+A');page.keyboard.insert_text(value)
   prior,xy=point(button);assert prior['revision']==before['revision']
   page.mouse.click(*xy)
   assert page.evaluate('releaseEditPair()')==2
   notice=page.locator('#notice span')
   notice.wait_for(timeout=12000)
   assert 'was not applied' in notice.inner_text() and 'try again' in notice.inner_text(),notice.inner_text()
   current=node(field,'',before['revision'])
   assert current['value']==value,current
   assert node(button)['revision']==current['revision']
   if button=='book-find-text':assert not node('book-text-matches')['name']
   if button=='book-save-note':
    saved=page.evaluate('''async()=>{const lib=await (await import('/cavetto-foundation.js')).openLibrary();
      try{return await lib.read('books.json',null,64*1024*1024);}finally{lib.close?.();}}''')
    assert value not in json.dumps(saved),saved
   page.screenshot(path=a.out/(field+'-retained.png'))
   report.setdefault('rejected',[]).append({'field':field,'prior':before['revision'],'now':current['revision'],'notice':notice.inner_text()})
   page.locator('#notice button').click()
   assert notice.is_hidden()
  def fill(key,value):
   if a.stale_edit:
    stale_edit(key,{'book-text-search':'book-find-text','book-note-draft':'book-save-note'}[key],value)
    return""")
s=s.replace("   if a.trace_input:report['initialInputTrace']", """   if a.stale_edit:assert len(report['rejected'])==2
   if a.trace_input:report['initialInputTrace']""")
ast.parse(s)
p.write_text(s)
