// Spec: docs/specs/node-compat.md
import {invalidState} from "./mock-clock.ts";

export function mockDate(native:DateConstructor, readNow:()=>number): DateConstructor {
  if (Reflect.get(native,"isMock")) invalidState("Date is already being mocked!");
  const stringify = native.prototype.toString;
  const source = Function.prototype.toString.call(native);
  function MockDate(...args:unknown[]) {
    if (!new.target) return Reflect.apply(stringify, new native(readNow()), []);
    // Like Node's MockTimers, produce a native Date even for subclasses.
    return Reflect.construct(native, args.length ? args : [readNow()]);
  }
  for (const key of Reflect.ownKeys(native)) {
    if (key === "prototype" || key === "now" || key === "toString" || key === "isMock") continue;
    Object.defineProperty(MockDate, key, Object.getOwnPropertyDescriptor(native, key)!);
  }
  MockDate.prototype = native.prototype;
  Object.defineProperties(MockDate, {
    now:{...Object.getOwnPropertyDescriptor(native, "now"), value:function now() { return readNow(); }},
    toString:{value:function toString() { return source; }, enumerable:true, writable:true, configurable:true},
    isMock:{value:true, enumerable:true},
  });
  return MockDate as unknown as DateConstructor;
}
