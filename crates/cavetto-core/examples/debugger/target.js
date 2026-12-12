function collect(count) {
  let next = count + 1;
  next *= 2;
  return next;
}
if (typeof Debugger !== "undefined" || typeof exchange !== "undefined") {
  throw Error("Inspector API leaked into the application");
}
collect(6);
