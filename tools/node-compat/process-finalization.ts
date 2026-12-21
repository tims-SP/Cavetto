// Spec: docs/specs/node-compat.md
import {invalidType} from "./module-errors.ts";

type Phase="beforeExit"|"exit";
type Entry={phase:Phase;target:WeakRef<object>;callback:(target:object,event:Phase)=>void};

// Keep the returned cancellation closure outside the registration scope. It
// must not retain a strong reference to the object being watched.
function cancel(remove:(entry:Entry)=>void, entry:Entry) {
  return function unregister(){ remove(entry); };
}

export function installFinalization(proc:NodeJS.Process) {
  const entries={exit:new Set<Entry>(),beforeExit:new Set<Entry>()};
  const listeners={exit:()=>dispatch("exit"),beforeExit:()=>dispatch("beforeExit")};
  const registry=new FinalizationRegistry<Entry>(remove);
  function remove(entry:Entry) {
    const group=entries[entry.phase];
    if(!group.delete(entry)) return;
    registry.unregister(entry);
    if(!group.size) proc.removeListener(entry.phase,listeners[entry.phase]);
  }
  function dispatch(phase:Phase) {
    const group=entries[phase];
    for(const entry of [...group]) {
      if(!group.has(entry)) continue;
      const obj=entry.target.deref();
      const {callback}=entry;
      remove(entry);
      if(obj!==undefined) callback(obj,phase);
    }
  }
  function add(phase:Phase,obj:object,callback:Entry["callback"]) {
    if(obj===null || (typeof obj!=="object" && typeof obj!=="function") || Array.isArray(obj)) {
      throw invalidType("obj","object",obj);
    }
    const entry={phase,target:new WeakRef(obj),callback};
    registry.register(obj,entry,entry);
    if(!entries[phase].size) proc.on(phase,listeners[phase]);
    entries[phase].add(entry);
    return cancel(remove,entry);
  }
  let api:unknown={
    register(obj:object,callback:Entry["callback"]) {return add("exit",obj,callback);},
    registerBeforeExit(obj:object,callback:Entry["callback"]) {return add("beforeExit",obj,callback);},
    unregister(obj:object) {
      for(const group of Object.values(entries)) {
        for(const entry of group) if(entry.target.deref()===obj) remove(entry);
      }
    },
  };
  Object.defineProperty(proc,"finalization",{
    configurable:true,enumerable:true,get:()=>api,set:(value:unknown)=>{api=value;},
  });
}
