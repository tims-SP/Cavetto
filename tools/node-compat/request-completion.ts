// Spec: docs/specs/node-compat.md
// A callback's return value is not a continuation of the native operation.
// Never inspect its then property, and report synchronous throws on the
// runtime's uncaught-exception path without delaying successful callbacks.
function deliver<T>(callback: (value:T) => unknown, value:T) {
  try { callback(value); }
  catch (error) { process.nextTick(() => { throw error; }); }
}

export function finishRequest<T>(
  request: Promise<T>,
  complete: (value:T) => unknown,
  fail: (error:unknown) => unknown,
) {
  void request.then(value => deliver(complete,value), error => deliver(fail,error));
}
