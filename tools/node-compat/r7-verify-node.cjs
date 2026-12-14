// Independently verify live Cavetto signatures with official Node/OpenSSL.
// Accept native test or Web Worker logs; reject missing witnesses.
const fs=require('node:fs'),crypto=require('node:crypto'),assert=require('node:assert/strict'),fixture=require('./r7-key-fixtures.json');
const raw=fs.readFileSync(process.argv[2],'utf8'),witness=[];
function walk(v){
 if(typeof v==='string'){if(v.startsWith('{')){try{walk(JSON.parse(v))}catch{}}}
 else if(v&&typeof v==='object'){if(v.algorithms&&v.signatures)witness.push(v);else for(const x of Object.values(v))walk(x)}
}
for(const line of raw.split(/\r?\n/)){const p=line.indexOf('{');if(p>=0){try{walk(JSON.parse(line.slice(p)))}catch{}}}
assert(witness.length>0,'missing actual Core signature witness');
for(const result of witness){
 for(const f of fixture.entries){
  const opts=f.alg==='PS256'?{padding:crypto.constants.RSA_PKCS1_PSS_PADDING,saltLength:32}:f.type==='ec'?{dsaEncoding:'ieee-p1363'}:{};
  assert(crypto.verify(f.hash,Buffer.from(fixture.message),{key:f.publicPem,...opts},Buffer.from(result.signatures[f.alg],'base64')),f.alg+' Core -> Node signature');
 }
}
console.log(JSON.stringify({status:'PASS',witnesses:witness.length,verifiedAlgorithms:fixture.entries.map(f=>f.alg)}));
