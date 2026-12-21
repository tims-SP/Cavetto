import { isMainThread, isInternalThread } from "node:worker_threads";

let origin;
async function initialize(data) { await Promise.resolve(); origin=data.tag; }

function resolve(specifier, context, nextResolve) {
  if (specifier === "virtual:incomplete") return {url:specifier,format:"json"};
  if (specifier === "virtual:invalid") return null;
  if (specifier === "virtual:broken") return {shortCircuit:true,format:"json",url:specifier};
  if (specifier === "virtual:alias") return {shortCircuit:true,url:"virtual:answer",format:"json"};
  if (specifier === "virtual:answer") {
    return {
      shortCircuit: true,
      url: "virtual:answer",
      format: "json"
    };
  }
  return nextResolve(specifier, context);
}

let loads=0;
function load(url, context, nextLoad) {
  if(url==="virtual:broken")return {format:"json",source:"{}"};
  if (url === "virtual:answer") {
    return {
      format: "json",
      source: JSON.stringify({
        isMainThread,
        isInternalThread,
        loads:++loads,
        origin
      }),
      shortCircuit: true
    };
  }
  return nextLoad(url, context);
}

export { initialize, resolve, load };
