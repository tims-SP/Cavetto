// Spec: docs/specs/node-compat.md
import {assertionExpression} from "./assert-location.mts";
import {getDiagnosticFrames} from "./call-sites.ts";
import assert from "node:assert";

export function failedExpression() {
  try {
    const frame=getDiagnosticFrames().find(item=>typeof item.scriptName==="string" && item.scriptName.startsWith("/"));
    if (!frame) return;
    const fs=process.getBuiltinModule("fs");
    const stat=fs.statSync(frame.scriptName,{throwIfNoEntry:false});
    if (!stat?.isFile() || stat.size>512*1024) return;
    return assertionExpression(fs.readFileSync(frame.scriptName,"utf8"),frame.lineNumber,frame.columnNumber);
  } catch { return; }
}

export function installAssertOk() {
  const original = assert.ok;
  const handler: ProxyHandler<typeof original> & {__proto__:null} = {
    __proto__:null,
    apply(target,receiver,args) {
      try { return Reflect.apply(target,receiver,args); }
      catch (error) {
        if (args.length && args[1]===undefined && error instanceof assert.AssertionError) {
          const expression=failedExpression();
          if (expression) {
            error.generatedMessage=true;
            error.message="The expression evaluated to a falsy value:\n\n  "+expression+"\n";
          }
        }
        throw error;
      }
    }
  };
  const ok = new Proxy(original,handler);
  Object.assign(assert,{ok});
  Object.assign(assert.strict,{ok});
  return ok;
}
