// Spec: docs/specs/node-compat.md
import assert from "node:assert";
import {inspect} from "node:util";

function renderString(value:string):string {
  if (value.length > 76 && value.includes("\n")) {
    const segments = value.split(/(?<=\n)/);
    if (segments.length > 0 && segments[segments.length - 1] === "") segments.pop();
    return segments.map((segment) => inspect(segment)).join(" +\n  ");
  }
  return inspect(value);
}

function renderForSimple(value:string):string {
  const rendered = renderString(value);
  if (rendered.length > 512) return rendered.slice(0, 509) + "...";
  return rendered;
}

function prefixLines(rendered:string, prefix:string):string {
  return rendered.split("\n").map((line) => prefix + line).join("\n") + "\n";
}

function hasSharedLines(left:string, right:string):boolean {
  const leftLines = new Set(left.split("\n"));
  return right.split("\n").some((line) => leftLines.has(line));
}

export function formatStringAssertion(error:assert.AssertionError, diff:string):void {
  if (!error.generatedMessage || typeof error.actual !== "string" || typeof error.expected !== "string") return;
  const left = error.actual;
  const right = error.expected;
  if (left.length<=76 && right.length<=76) return;
  const simpleMode = diff === "simple";

  if (error.operator === "deepEqual") {
    const leftRendered = simpleMode ? renderForSimple(left) : renderString(left);
    const rightRendered = simpleMode ? renderForSimple(right) : renderString(right);
    error.message =
      "Expected values to be loosely deep-equal:\n\n" +
      leftRendered +
      "\n\nshould loosely deep-equal\n\n" +
      rightRendered;
    return;
  }

  if (error.operator === "notStrictEqual") {
    let rendered = renderString(left);
    if (simpleMode) {
      const lines = rendered.split("\n");
      if (lines.length > 50) {
        rendered = lines.slice(0, 46).join("\n") + "\n...";
      }
    }
    error.message =
      'Expected "actual" to be strictly unequal to:\n\n' +
      rendered + (rendered.includes("\n") ? "\n" : "");
    return;
  }

  if (error.operator === "strictEqual") {
    if (left.length>76 && right.length>76 && left.includes("\n") && right.includes("\n") && !hasSharedLines(left.trimEnd(), right.trimEnd())) {
      const leftRendered = renderString(left);
      const rightRendered = renderString(right);
      error.message =
        "Expected values to be strictly equal:\n+ actual - expected\n\n" +
        prefixLines(leftRendered, "+ ") +
        prefixLines(rightRendered, "- ");
    }
  }
}


function preview(value:string) {
  const lines=value.split("\n",11);
  if (lines.length>10) return lines.slice(0,10).join("\n")+"\n...";
  // Node 24 drops the last 512 code units, even for inputs just over 512.
  return value.length>512 ? value.slice(0,-512)+"..." : value;
}

// The inspected fields are abbreviated independently of the error message.
// Keep the original values available to error handlers.
export function installStringInspection() {
  const key=Symbol.for("nodejs.util.inspect.custom");
  const proto=assert.AssertionError.prototype;
  const original=Reflect.get(proto,key);
  Object.defineProperty(proto,key,{configurable:true,writable:true,value:function(this:assert.AssertionError,...args:unknown[]) {
    const left=typeof this.actual==="string" ? preview(this.actual) : this.actual;
    const right=typeof this.expected==="string" ? preview(this.expected) : this.expected;
    if (typeof left!=="string" || typeof right!=="string" || (left===this.actual && right===this.expected)) {
      return typeof original==="function" ? Reflect.apply(original,this,args) : inspect(this,{customInspect:false});
    }
    const fields=["generatedMessage","code","actual","expected","operator","diff"].map(name=>{
      const value=name==="actual" ? left : name==="expected" ? right : Reflect.get(this,name);
      return "  "+name+": "+inspect(value);
    });
    const title=this.toString();
    const stack=this.stack??"";
    const description=stack.startsWith(title) ? stack : title+"\n"+stack;
    return description+" {\n"+fields.join(",\n")+"\n}";
  }});
}
