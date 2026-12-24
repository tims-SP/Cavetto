import assert from "node:assert/strict";
import { planSubscriptions, type SubscriptionDirectory } from "../../apps/foundation/reader-subscriptions.ts";
const old = {url:"https://example.com/old",title:"Old",folder:""};
const added = {url:"https://example.com/new",title:"New",folder:"Birds"};
const directory: SubscriptionDirectory = {version:1,entries:[old]};
const preview = {token:"selection",entries:[old,added,added],skipped:2};
const plan=planSubscriptions(directory,preview);
assert.deepEqual(plan.added,[added]);assert.equal(plan.skipped,4);
assert.deepEqual(directory.entries,[old]);assert.deepEqual(preview.entries,[old,added,added]);
assert.deepEqual(plan.catalog.entries,[old,added]);
const full: SubscriptionDirectory={version:1,entries:Array.from({length:32},(_,i)=>({...old,url:"https://example.com/"+i}))};
assert.equal(planSubscriptions(full,{token:"empty",entries:[added],skipped:0}).added.length,0);
assert.deepEqual(planSubscriptions(directory,{token:"empty",entries:[],skipped:0}).catalog,directory);
const nearlyFull: SubscriptionDirectory = {version:1, entries:full.entries.slice(0, 31)};
const pending = {...added};
const final = planSubscriptions(nearlyFull, {
  token:"last-slot", entries:[{...old, url:"https://example.com/0"}, pending, old], skipped:1,
});
assert.equal(final.catalog.entries.length, 32);
assert.deepEqual(final.added, [added]);
assert.equal(final.skipped, 3);
pending.title = "Changed preview";
assert.deepEqual(final.catalog.entries[31], added);
assert.equal(nearlyFull.entries.length, 31);
console.log("READER_SUBSCRIPTIONS_MODEL_OK");
