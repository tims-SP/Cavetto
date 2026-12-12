// This script only runs in the separate inspector Realm. Use engine offsets
// and actual lexical bindings. Never synthesize a pause from a trace record.
const dbg = new Debugger(application);
let pauses = 0;
function pause(frame, reason) {
  const env = frame.environment.find("next");
  const {lineNumber, columnNumber} = frame.script.getOffsetLocation(frame.offset);
  const token = ++pauses;
  let error;
  for (;;) {
    const evaluated = frame.eval("next + 1");
    const command = exchange(JSON.stringify({
      reason, token, url:frame.script.url, name:frame.callee.name,
      line:lineNumber, column:columnNumber, next:env.getVariable("next"),
      evaluated:evaluated.return, error,
    }));
    if (command === null) return; // controller disconnected
    if (command.token !== token) {
      error = "stale pause";
      continue;
    }
    error = undefined;
    switch (command.op) {
      case "set":
        if (!Number.isSafeInteger(command.value)) {
          error = "expected an integer";
          break;
        }
        env.setVariable("next", command.value);
        break;
      case "step":
        frame.onStep = function() {
          if (this.script.getOffsetLocation(this.offset).lineNumber !== lineNumber) {
            this.onStep = undefined;
            pause(this, "step");
          }
        };
        return;
      case "resume":
        return;
      default:
        error = "unsupported command";
    }
  }
}
dbg.onEnterFrame = frame => {
  if (frame.callee?.name !== "collect" || frame.script?.url !== "board.js") return;
  const script = frame.script;
  const [offset] = script.getLineOffsets(3);
  const breakpoint = {
    hit(frame) {
      script.clearBreakpoint(breakpoint);
      pause(frame, "breakpoint");
    }
  };
  script.setBreakpoint(offset, breakpoint);
};
