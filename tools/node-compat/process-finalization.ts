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
  let registry:FinalizationRegistry<Entry>|null=null;
  function uninstall(phase:Phase) {
    if(entries[phase].size) return;
    proc.removeListener(phase,listeners[phase]);
    if(!entries.exit.size && !entries.beforeExit.size) registry=null;
  }
  function remove(entry:Entry) {
    if(!entries[entry.phase].delete(entry)) return;
    registry?.unregister(entry);
    uninstall(entry.phase);
  }
  function dispatch(phase:Phase) {
    const group=entries[phase];
    for(const entry of group) {
      const obj=entry.target.deref();
      const {callback}=entry;
      if(obj!==undefined) callback(obj,phase);
    }
    group.clear();
  }
  function add(phase:Phase,obj:object,callback:Entry["callback"]) {
    if(obj===null || (typeof obj!=="object" && typeof obj!=="function") || Array.isArray(obj)) {
      throw invalidType("obj","object",obj);
    }
    if(!entries[phase].size) proc.on(phase,listeners[phase]);
    const entry={phase,target:new WeakRef(obj),callback};
    registry??=new FinalizationRegistry<Entry>(remove);
    registry.register(obj,entry,entry);
    entries[phase].add(entry);
    return cancel(remove,entry);
  }
  let api:unknown={
    register(obj:object,callback:Entry["callback"]) {return add("exit",obj,callback);},
    registerBeforeExit(obj:object,callback:Entry["callback"]) {return add("beforeExit",obj,callback);},
    unregister(obj:object) {
      if(registry===null) return;
      for(const group of Object.values(entries)) {
        for(const entry of group) {
          const target=entry.target.deref();
          if(target===undefined || target===obj) {
            group.delete(entry);
            registry.unregister(entry);
          }
        }
      }
      uninstall("exit");
      uninstall("beforeExit");
    },
  };
  Object.defineProperty(proc,"finalization",{
    configurable:true,enumerable:true,get:()=>api,set:(value:unknown)=>{api=value;},
  });
}
