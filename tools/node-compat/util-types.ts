// Spec: docs/specs/node-compat.md
import {functionTypes} from "./function-types.ts";
import {isModuleNamespaceObject} from "./namespace-brand.ts";

export function installTypes(types: object) {
  const host = globalThis as typeof globalThis & {
    __cavettoBuiltinClass?: (value: unknown) => number;
  };
  const builtinClass = host.__cavettoBuiltinClass;
  delete host.__cavettoBuiltinClass;
  // The private class codes are shared with node_builtin_class in spidermonkey.rs.
  // npm defines non-configurable placeholders for the two host predicates.
  const typeRecord: Record<string, unknown> = {...types};
  const externalDescriptor = Object.getOwnPropertyDescriptor(types, "isExternal");
  if (externalDescriptor) Object.defineProperty(typeRecord, "isExternal", externalDescriptor);

  if (builtinClass) {
    const predicates: ReadonlyArray<readonly [string, readonly number[]]> = [
      ["isDate", [1]],
      ["isRegExp", [2]],
      ["isNativeError", [3]],
      ["isPromise", [4]],
      ["isArgumentsObject", [5]],
      ["isMap", [6]],
      ["isSet", [7]],
      ["isMapIterator", [8]],
      ["isSetIterator", [9]],
      ["isArrayBuffer", [10]],
      ["isSharedArrayBuffer", [11]],
      ["isAnyArrayBuffer", [10, 11]],
      ["isGeneratorObject", [13]],
    ];
    for (const [name, codes] of predicates) {
      typeRecord[name] = (value: unknown): boolean => {
        const code = builtinClass(value);
        for (let i = 0; i < codes.length; i += 1) {
          if (code === codes[i]) return true;
        }
        return false;
      };
    }
  }

  const weakSetHas = WeakSet.prototype.has;
  const weakMapHas = WeakMap.prototype.has;
  const harmless = {};
  typeRecord.isWeakSet = (value: unknown): boolean => {
    try {
      weakSetHas.call(value as WeakSet<object>, harmless);
      return true;
    } catch {
      return false;
    }
  };
  typeRecord.isWeakMap = (value: unknown): boolean => {
    try {
      weakMapHas.call(value as WeakMap<object, unknown>, harmless);
      return true;
    } catch {
      return false;
    }
  };

  const isView = ArrayBuffer.isView;
  typeRecord.isArrayBufferView = isView;
  const getTag = Object.getOwnPropertyDescriptor(
    Object.getPrototypeOf(Int8Array.prototype), Symbol.toStringTag,
  )!.get!;
  const tag = (value: unknown) => isView(value) ? getTag.call(value) : undefined;
  typeRecord.isDataView = (value: unknown) => isView(value) && tag(value) === undefined;
  typeRecord.isTypedArray = (value: unknown) => tag(value) !== undefined;
  for (const name of [
    "Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array",
    "Int32Array", "Uint32Array", "Float16Array", "Float32Array", "Float64Array",
    "BigInt64Array", "BigUint64Array",
  ]) {
    typeRecord["is" + name] = (value: unknown) => tag(value) === name;
  }
  Object.assign(typeRecord, functionTypes());
  typeRecord.isProxy = (value: unknown): boolean =>
    builtinClass ? builtinClass(value) === 12 : false;
  typeRecord.isModuleNamespaceObject = isModuleNamespaceObject;
  return typeRecord;
}
