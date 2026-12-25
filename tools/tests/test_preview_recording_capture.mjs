import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import vm from 'node:vm';
const source=await fs.readFile('platforms/web/cavetto-web-runtime.js','utf8');
const start=source.indexOf('// Private recording is armed only');
const end=source.indexOf('let activeWebInputCapture = null;',start);
assert.ok(start>=0&&end>start);
const snapshot={generation:1,sceneRevision:777,frameSeq:888};
const context={frameSnapshot:()=>snapshot,latestBrowserReports:{pageBootId:'page-a'},TextEncoder};
vm.createContext(context);
vm.runInContext(source.slice(start,end)+`
 globalThis.capture={
  sync(id){expectedRecordingCaptureId=id;}, fence:recordingFence, delivery:recordingDelivery,
  fail(reason){failRecordingCapture(recordingCapture,reason);},
  state(){return {active:!!recordingCapture,bytes:recordingCapture?.bytes??0,failed:recordingCaptureFailure?.reason};}
 };`,context);
const capture=context.capture;
const digest='a'.repeat(64);
const payload=(action,id='rec-a')=>({action,recordingId:id,artifactDigest:digest,
 origin:{pageBootId:'page-a',generation:1},dispatchUntilMs:Date.now()+60000});
const event=id=>[{event_id:id,event_type:'click',target_node_id:2,text:'private contents'}];
let sent=false;const original=Promise.resolve();
assert.equal(capture.delivery('user',()=>{sent=true;return original;},()=>{throw Error('no private read outside capture');}),original);
assert.equal(sent,true,'non-recording delivery must preserve synchronous send and the original promise');
await original;
assert.equal(capture.state().active,false,'outside explicit recording no input is retained');
capture.sync('rec-a');await capture.fence(payload('start'));
let release;const delayed=new Promise(resolve=>{release=resolve;});
const first=capture.delivery('user',()=>delayed,()=>event(1));
const second=capture.delivery('agent',async()=>({proof:{revision:22}}),()=>event(2));
await second;
let stopped=false;const fence=capture.fence(payload('stop')).then(result=>{stopped=true;return result;});
await Promise.resolve();assert.equal(stopped,false,'stop waits for earlier actual delivery');
await capture.delivery('user',async()=>{},()=>event(3));
release({proof:{revision:21}});await first;const result=await fence;
assert.deepEqual(JSON.parse(JSON.stringify(result.batches.map(batch=>[batch.actor,batch.events[0].event_id]))),[['user',1],['agent',2]],
 'mixed inputs retain delivery invocation order, not promise-completion order; post-stop input is excluded');
assert.equal(capture.state().active,false);
assert.deepEqual(JSON.parse(JSON.stringify(result.batches.map(batch=>batch.expectedSceneRevision))),[21,22],
 'checkpoints come from completed VM replies, never the renderer revision/frame');

capture.sync('rec-b');await capture.fence(payload('start','rec-b'));
await assert.rejects(capture.delivery('user',async()=>{throw Error('dispatch failed');},()=>event(4)));
assert.equal(capture.state().active,false);assert.match(capture.state().failed,/delivery_failed/);
await assert.rejects(capture.fence(payload('stop','rec-b')));

capture.sync('rec-c');await capture.fence(payload('start','rec-c'));
snapshot.generation=2;await capture.delivery('user',async()=>({proof:{revision:23}}),()=>event(5));
assert.equal(capture.state().active,false);assert.match(capture.state().failed,/generation_changed/);
snapshot.generation=1;

capture.sync('rec-d');await capture.fence(payload('start','rec-d'));
await capture.delivery('user',async()=>({proof:{revision:24}}),()=>Array.from({length:2049},()=>event(6)[0]));
assert.equal(capture.state().active,false);assert.match(capture.state().failed,/budget_exceeded/);
assert.equal(capture.state().bytes,0);

capture.sync('rec-e');await capture.fence(payload('start','rec-e'));
capture.fail('host_disconnected');assert.equal(capture.state().active,false);
await assert.rejects(capture.fence(payload('stop','rec-e')));

capture.sync('rec-f');await capture.fence(payload('start','rec-f'));
await assert.rejects(capture.fence({...payload('stop','rec-f'),artifactDigest:'b'.repeat(64)}));
assert.equal(capture.state().active,false,'a failed identity fence revokes capture');
capture.sync('rec-missing-after');await capture.fence(payload('start','rec-missing-after'));
await capture.delivery('user',async()=>({sceneRevision:999,frameSeq:999}),()=>event(9));
assert.equal(capture.state().active,false,'missing VM after-proof cannot fall back to renderer/frame metadata');
assert.match(capture.state().failed,/after_revision_unavailable/);

capture.sync('rec-late');
await assert.rejects(capture.fence({...payload('start','rec-late'),dispatchUntilMs:Date.now()-1}));
assert.equal(capture.state().active,false,'a late start cannot enable an expired fence');
capture.sync(null);
await assert.rejects(capture.fence(payload('start','rec-late')));
assert.equal(capture.state().active,false,'a revoked poll epoch cannot be re-enabled by a late command');
console.log('PASS actual Preview capture functions: explicit lifecycle, mixed order, stop fence, post-stop privacy, dispatch failure, generation, budget, disconnect and digest');
