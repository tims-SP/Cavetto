const { register } = process.getBuiltinModule("module");
const { pathToFileURL } = process.getBuiltinModule("url");
const parentURL = pathToFileURL(__filename).href;

(async () => {
  const observations = {
    registerReturnsUndefined: [],
    syncFulfilled: false,
    identity: false,
    jsonValue: null,
    errors: []
  };

  const r1 = register("./a.mjs", { parentURL, data: { tag: "alpha" } });
  observations.registerReturnsUndefined.push(r1 === undefined);

  const r2 = register("./b.mjs", parentURL, { data: { tag: "beta" } });
  observations.registerReturnsUndefined.push(r2 === undefined);

  try {
    register("./fail.mjs", { parentURL });
    observations.errors.push("fail-register-did-not-throw");
  } catch (e) {
    if (e && e.code === "ERR_FIXTURE" && e instanceof Error) {
      observations.errors.push(e.code);
    } else {
      observations.errors.push("fail-register-wrong-error");
    }
  }

  {
    const specifier="./missing.mjs";
    try {register(specifier,{parentURL});}
    catch(error){observations.errors.push(error.code);}
  }
  for(const specifier of ["virtual:incomplete","virtual:invalid","virtual:broken"]){
    try {await import(specifier,{with:{type:"json"}});}
    catch(error){observations.errors.push(error.code);}
  }
  let resolvedSync = false;
  const p1 = import("virtual:answer",{with:{type:"json"}});
  p1.then(() => { resolvedSync = true; });
  observations.syncFulfilled = resolvedSync;

  // Registration has to preserve the earlier import reply in the worker FIFO.
  try {register("./fail.mjs",{parentURL});}catch(error){observations.errors.push(error.code);}
  const ns1 = await import("virtual:answer",{with:{type:"json"}});
  const ns2 = await import("virtual:answer",{with:{type:"json"}});
  const alias=await import("virtual:alias",{with:{type:"json"}});
  observations.identity = ns1 === ns2 && alias === ns1 && (await p1)===ns1;
  const builtin=await import("node:path");
  observations.builtin=builtin.default===process.getBuiltinModule("path") && builtin.join("a","b")==="a/b";
  observations.jsonValue = ns1.default;
  const { isModuleNamespaceObject, isProxy } = process.getBuiltinModule("util/types");
  const proxied = new Proxy(ns1, {});
  const forged = Object.create(null);
  Object.defineProperty(forged, Symbol.toStringTag, { value: "Module" });
  observations.namespaces = [
    isModuleNamespaceObject(ns1),
    isModuleNamespaceObject(ns2),
    isModuleNamespaceObject(builtin),
    isModuleNamespaceObject(ns1.default),
    isModuleNamespaceObject(proxied),
    isModuleNamespaceObject(forged),
    isProxy(ns1),
    isProxy(proxied)
  ];

  observations.asyncFulfilled = resolvedSync;
  observations.errors.push("async-observed");

  emit({status:"PASS",...observations});
})();
