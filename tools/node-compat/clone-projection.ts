// Spec: docs/specs/node-compat.md
// The bootstrap loads this module before util-types removes the private
// predicate. No extra host entry point or application-visible type is needed.
const classify = (globalThis as {__cavettoBuiltinClass?:(value:object)=>number}).__cavettoBuiltinClass;
const {keys,create,defineProperty,hasOwn,getOwnPropertyDescriptor} = Object;
const read = Reflect.get;
const isArray = Array.isArray;
const NativeMap = Map, NativeSet = Set, NativeArray = Array;
const {get,set,forEach:eachMap} = Map.prototype;
const {add,forEach:eachSet} = Set.prototype;

// Only branded objects with enumerable expandos need isolation. Ordinary
// messages stay in SpiderMonkey's structured clone path without a projection.
export function projectHosts(hosts:object[], signals:object[]) {
  if (!classify) return;
  let isolate = false;
  for (let i=0; i<hosts.length && !isolate; i++) isolate = keys(hosts[i]!).length !== 0;
  for (let i=0; i<signals.length && !isolate; i++) isolate = keys(signals[i]!).length !== 0;
  if (!isolate) return;

  const memo = new NativeMap<object,object>();
  const missing:object = create(null);
  const tag:object = create(null);

  // The engine snapshots collection entries before visiting their contents.
  // Delay projecting each entry until the engine reaches it, so an earlier
  // getter can still affect the properties of a later entry.
  function cell(source:unknown) {
    return {tag,get value(){return project(source);}};
  }
  function project(source:unknown):unknown {
    if (!source || typeof source !== "object") return source;
    const cached:unknown = get.call(memo,source);
    if (cached !== undefined) return cached;
    switch (classify!(source)) {
      case 14: { // Direct PlainObject/ArrayObject, never proxies or boxed values.
        const copy:object = isArray(source) ? new NativeArray(source.length) : create(null);
        set.call(memo,source,copy);
        const names = keys(source);
        for (let i=0; i<names.length; i++) {
          const key = names[i]!;
          // Match the engine's own-key snapshot and late HasOwn/Get. The
          // original receiver gets exactly one read, in serialization order.
          const descriptor = {__proto__:null,enumerable:true,get() {
            return hasOwn(source,key) ? project(read(source,key)) : missing;
          }};
          defineProperty(copy,key,descriptor);
        }
        return copy;
      }
      case 6: {
        const copy = new NativeMap();
        set.call(memo,source,copy);
        eachMap.call(source,(value:unknown,key:unknown)=>set.call(copy,cell(key),cell(value)));
        return copy;
      }
      case 7: {
        const copy = new NativeSet();
        set.call(memo,source,copy);
        eachSet.call(source,(value:unknown)=>add.call(copy,cell(value)));
        return copy;
      }
      default: return source;
    }
  }
  for (let i=0; i<hosts.length; i++) {
    const host = hosts[i]!;
    const shell:object = create(null);
    set.call(memo,host,shell);
    if (host instanceof Error) {
      const descriptor = {__proto__:null,enumerable:true,get() {
        const cause = getOwnPropertyDescriptor(host,"cause");
        return cause && hasOwn(cause,"value") ? project(cause.value) : missing;
      }};
      defineProperty(shell,"cause",descriptor);
    }
  }
  for (let i=0; i<signals.length; i++) set.call(memo,signals[i]!,create(null));
  return {project,missing,tag};
}
