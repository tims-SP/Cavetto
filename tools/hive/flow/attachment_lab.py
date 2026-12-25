"""Compile the real settings renderer and exercise both attachment entry points."""
from tree_paths import checkout_root
from graph import I,Halt,label
from agents import git
from delivery import replace,regular,updated
import json,subprocess as sp,sys
REV='6f38e25267839f244475edbec4153ed20a0b9b2f'
U,A,T=PATHS=('packages/ui-kit/solid/data_content.tsx','apps/settings-solid/App.tsx','tools/tests/test_settings_solid.mjs')

PICK='''  function handlePickAttachment() {
    // The capability probe reports status only. A validated delivery owns the filename.
    let status: string | undefined;
    try {
      status = globalThis.__cavettoCapabilityCall?.("file.picker", "pick", {})?.status;
    } catch {
      status = "error";
    }
    switch (status) {
      case "denied": setPickerNotice("File access was denied."); break;
      case "busy": setPickerNotice("The file picker is busy. Try again."); break;
      case "pending": setPickerNotice("Waiting for a file selection."); break;
      case "cancelled":
      case "canceled": setPickerNotice("File selection cancelled."); break;
      case "error": setPickerNotice("Could not open the file picker."); break;
      case "unsupported":
      case undefined:
        status = "unsupported";
        setPickerNotice("File selection is unavailable on this host.");
        break;
      default:
        status = "unknown";
        setPickerNotice("No file was received.");
    }
    setCapStatus(status);
    solidFlush();
    syncInspector();
  }

'''
def app(s):
    mark='  const [attachmentName, setAttachmentName] = createSignal("");'
    s=replace(s,mark,mark+'\n  const [pickerNotice, setPickerNotice] = createSignal("");')
    s=replace(s,s[s.index('  function handlePickAttachment()'):s.index('  function receiveAttachment(')],PICK)
    s=replace(s,'    setAttachmentName(message.name);','    setPickerNotice("");\n    setAttachmentName(message.name);')
    s=replace(s,'                  id="attach-file-btn"','                  id="attach-file-btn"\n                  theme={theme()}')
    mark='''                  onPick={handlePickAttachment}
                />
              </row>'''
    return replace(s,mark,mark+'''
              <Show when={pickerNotice()}>
                <label id="attachment-status" color={t().mutedForeground}>{pickerNotice()}</label>
              </Show>''')

def kit(s):
    s=replace(s,'interface AttachmentProps extends BaseProps { label?: unknown; fileName?: unknown; onPick?: (() => unknown) | undefined; }',
'''interface AttachmentProps extends BaseProps {
  label?: unknown;
  fileName?: unknown;
  theme?: "dark" | "light" | undefined;
  onPick?: (() => unknown) | undefined;
}''')
    return replace(s,'''      <button size="sm" variant="outline" onClick={() => props.onPick?.()}>
        {props.label || "Attach File"}
      </button>
      <Show when={props.fileName}>
        <label fontSize={12}>{props.fileName}</label>''','''      <Show when={props.theme} fallback={
        <button size="sm" variant="outline" onClick={() => props.onPick?.()}>
          {props.label || "Attach File"}
        </button>
      }>
        <Button id={props.id ? props.id + "-pick" : undefined} theme={props.theme}
          size="sm" variant="outline" onClick={() => props.onPick?.()}>
          {props.label || "Attach File"}
        </Button>
      </Show>
      <Show when={props.fileName}>
        <label id={props.id ? props.id + "-name" : undefined} fontSize={12}>{props.fileName}</label>''')

TESTS=r'''   if (field === 'attachment') {
     const node = ctx.__L79.node;
     const pick = 'attach-file-btn-pick';
     const status = () => node('attachment-status')?.text;
     const file = () => node('attach-file-btn-name')?.text;
     const drop = name => ctx.__cavettoReceive({ type: 'file.drop', name, bytes: [123, 125] });
     let calls = 0;
     let response = 'denied';
     ctx.__cavettoCapabilityCall = (capability, action) => {
       calls++;
       assert.equal(capability, 'file.picker');
       assert.equal(action, 'pick');
       return { status: response };
     };
     await event('main-tabs-capabilities');
     assert.equal(drop('inactive.json'), 'false');
     await event('pick-file-cap-btn');
     assert.equal(calls, 1);
     assert.match(node('cap-status-label').text, /denied/);
     await event('main-tabs-settings');
     assert.doesNotMatch(node('attach-file-btn').text, /config-backup\.json/);
     assert.equal(file(), undefined);
     assert.match(status(), /denied/);
     assert.equal(drop('配置.json'), 'true');
     await settle();
     assert.equal(status(), undefined);
     assert.equal(file(), '配置.json');

     const palette = () => {
       const attrs = node(pick).attrs;
       const template = node('theme-toggle-btn').attrs;
       for (const key of ['color', 'borderColor', 'borderWidth', 'stateRecipes']) {
         assert.ok(attrs[key], key);
         assert.deepEqual(attrs[key], template[key], key);
       }
       return attrs.color;
     };
     const dark = palette();
     await event('theme-toggle-btn');
     assert.notEqual(palette(), dark);
     for (const [value, message] of [
       ['denied', /denied/], ['unsupported', /unavailable/], ['busy', /busy/],
       ['pending', /Waiting/], ['cancelled', /cancelled/], ['selected', /No file/],
     ]) {
       response = value;
       const before = calls;
       await event(pick);
       assert.equal(calls, before + 1);
       assert.match(status(), message);
       assert.equal(file(), '配置.json');
       assert.equal(drop(''), 'false');
       assert.match(status(), message);
     }
     ctx.__cavettoCapabilityCall = () => { throw Error('unexpected host error'); };
     await event(pick);
     assert.equal(status(), 'Could not open the file picker.');
     delete ctx.__cavettoCapabilityCall;
     await event(pick);
     assert.match(status(), /unavailable/);
     await event('main-tabs-capabilities');
     await event('pick-file-cap-btn');
     await event('main-tabs-settings');
     await event('theme-toggle-btn');
     assert.equal(palette(), dark);
     assert.equal(file(), '配置.json');
     assert.equal(drop('next.json'), 'true');
     await settle();
     assert.equal(file(), 'next.json');
     assert.equal(status(), undefined);
     assert.equal(state.saveState, 'idle');
     checks.push({field, passed: true, calls});
     continue;
   }
'''
def tests(s,branch=TESTS):
    anchor="   if (field === 'endpoint') {"
    return replace(replace(s,"'reset','auditPagination']","'reset','auditPagination','attachment']"),anchor,branch+anchor)
def change(source):
    return {T:tests(source[T]),A:app(source[A]),U:kit(source[U])}
def run(tag,window=False):
    name=label('attachment-'+tag)
    stage=checkout_root(I)/('attachment-q2' if window else 'attachment-q1')
    if git(stage,'status','--porcelain'):raise Halt('dirty fixture')
    original={k:regular(stage/k,stage) for k in PATHS}
    if any(original[k].encode()!=sp.check_output(['git','show',REV+':'+k],cwd=stage) for k in original):
        raise Halt('different input files')
    edits=change(original)
    def trial(code):
        log=I/'logs'/f'{name}-{code}.log'
        with log.open('xb') as out:
            result=sp.run(['node',T],cwd=stage,stdout=out,stderr=sp.STDOUT,timeout=130)
        data=json.loads(log.read_text())
        print(code,result.returncode,[(b['field'],b.get('error','')[:100]) for b in data['checks'] if not b['passed']],flush=True)
        return data['passed']
    try:
        updated(stage/T,edits[T])
        if trial('red'):raise Halt('invalid baseline')
        for path in (U,A):updated(stage/path,edits[path])
        if not trial('full'):raise Halt('expected compiled scenario')
        if window:
            from attachment_window import window_check
            print(window_check(tag,stage,revision=git(stage,'rev-parse','HEAD'))['summary'])
    finally:
        for path in PATHS:
            if regular(stage/path,stage)==edits[path]:updated(stage/path,original[path])

if __name__=='__main__':run(sys.argv[1],len(sys.argv)>2)
