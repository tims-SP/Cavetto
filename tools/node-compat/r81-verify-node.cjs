// Independently check actual Core-produced cipher outputs and streamed hashes.
const fs=require('node:fs'),crypto=require('node:crypto'),assert=require('node:assert/strict'),fixture=require('./r81-cipher-fixtures.json');
const raw=fs.readFileSync(process.argv[2],'utf8'),witness=[];
function visit(v){
 if(typeof v==='string'){if(v.startsWith('{')){try{visit(JSON.parse(v))}catch{}}}
 else if(v&&typeof v==='object'){if(v.algorithms&&v.outputs&&v.streamResults)witness.push(v);else for(const x of Object.values(v))visit(x)}
}
for(const line of raw.split(/\r?\n/)){const p=line.indexOf('{');if(p>=0){try{visit(JSON.parse(line.slice(p)))}catch{}}}
assert(witness.length>0,'missing actual R8.1 Core cipher witness');
for(const result of witness){
 for(const f of fixture.entries){
  const output=result.outputs.find(v=>v.name===f.name);assert(output);
  const d=crypto.createDecipheriv(f.name,Buffer.from(f.key,'hex'),Buffer.from(f.iv,'hex'));
  if(f.tag){d.setAAD(Buffer.from(f.aad,'hex'));d.setAuthTag(Buffer.from(output.tag,'hex'))}
  assert.equal(Buffer.concat([d.update(Buffer.from(output.ciphertext,'hex')),d.final()]).toString('hex'),f.data,f.name+' Core -> Node');
 }
 for(const name of ['aes-256-cbc','aes-256-ctr']){
  const c=crypto.createCipheriv(name,Buffer.alloc(32,9),Buffer.alloc(16,2)),h=crypto.createHash('sha256'),data=Buffer.alloc(65536,21);for(let i=0;i<64;i++)h.update(c.update(data));h.update(c.final());assert.equal(h.digest('hex'),result.streamResults[name].sha256,name+' independent Node stream hash')
 }
}
console.log(JSON.stringify({status:'PASS',cipherWitnesses:witness.length,verifiedModes:fixture.entries.map(f=>f.name),streamModes:['aes-256-cbc','aes-256-ctr']}));
