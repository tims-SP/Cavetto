globalThis.cavettoEmit=s=>{for(const m of JSON.parse(s)){if(m[0]==='text'){const r=JSON.parse(m[2]);if(r.status==='PASS'||r.status==='FAIL'){console.log('result='+JSON.stringify(r));if(r.status==='FAIL')process.exitCode=1;}}}};
require('./driver.cjs');
