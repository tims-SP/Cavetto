const assert=require('assert'),crypto=require('crypto'),{Buffer}=require('buffer');
const core=typeof cavettoEmit==='function';
if(core)cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
const status=v=>{if(core)cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));else{console.log(JSON.stringify(v));if(v.status!=='PASS')process.exitCode=1}};
const NODE_FIXED_PEM=`-----BEGIN ENCRYPTED PRIVATE KEY-----
MIIFNTBfBgkqhkiG9w0BBQ0wUjAxBgkqhkiG9w0BBQwwJAQQCE09Kd5yB51Tzoqu
CNTFJwICCAAwDAYIKoZIhvcNAgkFADAdBglghkgBZQMEASoEEAN7fwZ5SpypjTSV
x39bcp4EggTQwNRoR8wAX6M2UQSJqVlFIYKryA1H+Dpz2oNIf/6xRGTVi7TYUhEP
xYBjiN96nVFef6GYC35q5IFaRdxpxoIkX4TCopkjXsKd+X8bECago0Z0o9PyW/nQ
8FXWsbaSwOiAeRaDxGgi8GJ93LMsmllbjTkIuSh5fv9amiw7Lc2OCznbg1NtfIdZ
ePN/trjZWfQw0+bN6anWddqrNmMhgH9mewQSr53TXsDScxZ3cRcynAzsO1PmvTmt
QK1N8WuroRFnaICx2MOgtfZDgslbfcLUexa6DANWZjG2kZpEqYXjHIppZivL6MYr
OAgFe4wFv4Me7OChtDqmgczKijJlky0efEy9y9cc0NqC7Un0wFROfbP+CbwhLbPy
X4nAZeKKpXKs1cTn5RZs76pS3/Gr53ofoDQ869lM9jGKToLSr5PyFWX24Y8kIgsL
myz1UrxNVkOcZvtaXSIhLm9oSkWGd7gcow7DLmmPlIWJATjdipmBkTFVktxl5hh0
BNZgIuH6LbMKUJ4TCcQYfdJgZXrJWhWbnx9tsieQhpV5B2m15GzlMIufvki/MeCu
q/85i2VD82i93LYvxk011mzJdMbXV1qIkIB03VyrLMioIylCkiqpD5EQCon0ptTf
iKvbbJHFO4KJ8Mdz8EpAVYDjzFaeme9gZXIoTsYTi/XPEfmeGKCDNziAn5lilwT8
HWe4aOxCPh72x3OwbOfKrKKe9kQndy6zMzy64dCTRmBdJJ0JS/MAyp7Pm2khvSkU
ZMkBGF+yRCG398fziKGFfFyKZ2lWoRLXhbbYNFHYK7+xTolhUf6zTy3Jh1pmfVof
CElvkI/1bQKY7a+F6DNvRnX77Xzp6Gcv/h8u01Q8Ya8nrBnhOSNhcln2Xla2KD4E
vijtRIXuQp77J7q4PAgt5yv/Zi+0gl0svPJ26tVizyg/is0n+hh3HnzXIRi7iJKq
yCE00R/CSlq3+IJhWkebF8ie5JtK7W1t2V+xV30P/Ji5Zyi9AylX1dBLzt90TaKd
wD8p00Avd//NuxiZNsSk1ePe18iAf8zqV9/n9R8z8odUGlf90jxDJyELZmY8P3Nc
UJIhOX2lUnBqXGaifSo1sVaH+bH7m2B6c3qN8OLh5xX8iTd4A+SQQK5tY/daJHIK
OBcLD7lPypBO0USCDfwejizGTHWdm7q1wFVn/V1q54x0UF13JDNEYkm1abPbWAd5
s7isyUyAe0Dp7xEmXwq37UieieA0Iv5Fwo+WAHcE+b3wGjDqeK77C4B0pJ//tLXy
743k/VAqPDe5HxY2ROjnr7t0qpLG4oRsHn6z0Izwzqo0WpZW6ldyN+L/3FPQIP9S
yLCTQXrpOP54UEPRM/he8YZx5Y6wKbz4sV2+Ge6rRMSlyBfx5PNbAuQf3uCTwkl9
EFqaOXwcS1dWd7AnOevU/GPViEGEbGGoeXYOX0vi/1HOCGzE+xXbxncrZ4k/p2Mf
AppbICDFPD56UUoK5/yY2FASCvgWCOuqbORtOFp3i/LlTwJN9z85gPXuWtq86gGM
AA3scJ+Rn/z5Too3fdKLASDfi24qHNYuY/SCN/cL5mhX0DcbCHmCPZezLrya7t6e
F4xY2LGrA/uQG0sS2oGHkfq79tEINYpQEnDww/ZV0ULXMDw2P8XHeXk=
-----END ENCRYPTED PRIVATE KEY-----`;
let stage='init';
async function main(){
 stage='fixed-decrypt';
 const fixed=crypto.createPrivateKey({key:NODE_FIXED_PEM,format:'pem',passphrase:'cavetto-pass'});
 assert.strictEqual(fixed.type,'private');assert.strictEqual(fixed.asymmetricKeyType,'rsa');
 const fixedPub=crypto.createPublicKey(fixed).export({type:'spki',format:'pem'});
 try{crypto.createPrivateKey({key:NODE_FIXED_PEM,format:'pem',passphrase:'wrong'});assert.fail('wrong pass')}catch(e){assert.ok(/decrypt|bad decrypt/i.test(e.message)||e.code,e.message)}
 const body=NODE_FIXED_PEM.split('\n').filter(l=>!l.startsWith('-----')).join('');
 const der=Buffer.from(body,'base64');
 const fixedDer=crypto.createPrivateKey({key:der,format:'der',type:'pkcs8',passphrase:'cavetto-pass'});
 assert.strictEqual(crypto.createPublicKey(fixedDer).export({type:'spki',format:'pem'}),fixedPub);
 stage='export-roundtrip';
 const priv=crypto.generateKeyPairSync('ec',{namedCurve:'prime256v1'}).privateKey;
 const pub=crypto.createPublicKey(priv).export({type:'spki',format:'pem'});
 for(const cipher of ['aes-256-cbc','aes-128-cbc']){
  const pem=priv.export({type:'pkcs8',format:'pem',cipher,passphrase:'p@ss'});
  assert.ok(pem.startsWith('-----BEGIN ENCRYPTED PRIVATE KEY-----'));
  const imp=crypto.createPrivateKey({key:pem,format:'pem',passphrase:'p@ss'});
  assert.strictEqual(imp.asymmetricKeyType,'ec');
  assert.strictEqual(crypto.createPublicKey(imp).export({type:'spki',format:'pem'}),pub);
  const encDer=priv.export({type:'pkcs8',format:'der',cipher,passphrase:'p@ss'});
  const impDer=crypto.createPrivateKey({key:encDer,format:'der',type:'pkcs8',passphrase:'p@ss'});
  assert.strictEqual(crypto.createPublicKey(impDer).export({type:'spki',format:'pem'}),pub);
  try{crypto.createPrivateKey({key:pem,format:'pem',passphrase:'bad'});assert.fail('wrong pass')}catch(e){assert.ok(e.message)}
 }
 stage='errors';
 try{priv.export({type:'pkcs8',format:'pem',cipher:'des-ede3-cbc',passphrase:'p'});assert.fail('cipher')}catch(e){assert.ok(e.message)}
 try{crypto.createPrivateKey({key:NODE_FIXED_PEM,format:'pem'});assert.fail('pass required')}catch(e){assert.ok(e.message)}
 try{priv.export({type:'pkcs8',format:'pem',cipher:'aes-256-cbc'});assert.fail('pair')}catch(e){assert.ok(e.message)}
 return {status:'PASS',encryptedPkcs8:true,pem:true,der:true};
}
main().then(status,e=>status({status:'FAIL',stage,error:String(e),stack:e.stack}));
