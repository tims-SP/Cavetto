// Spec: docs/specs/node-compat.md
// The standalone host signals quiescence. A resident application's idle UI
// loop is not an exit request.
export function onIdle(turn:{beforeExit?:boolean;finishOfficial?:boolean}) {
  if(turn.beforeExit) {
    // A handle opened by a listener may close in the microtask checkpoint
    // before Rust reads its counters. Give that close event a turn to drain.
    const before=process.getActiveResourcesInfo().length;
    process.emit("beforeExit",Number(process.exitCode??0));
    return JSON.stringify({scheduled:process.getActiveResourcesInfo().length>before});
  }
  if(turn.finishOfficial) process.exit();
  return JSON.stringify({accepted:true});
}
