// Trusted Inspector Realm debugger controller for SpiderMonkey SM5.
// Executes solely in the isolated inspector global; never exposed to target scripts.
(() => {
  // A devtools-capable binary also starts applications without an attached
  // controller. Do not enable debugger hooks or suspend on a stray debugger
  // statement in those VMs. The inspector and target remain separate Realms.
  const dbg = new Debugger();
  let attached = false;
  let installed = new WeakMap();
  function detach() {
    clearStepHooks();
    dbg.onEnterFrame = undefined;
    desiredBreakpoints.clear();
    installed = new WeakMap();
    if (attached) {
      dbg.clearAllBreakpoints();
      dbg.removeAllDebuggees();
      attached = false;
    }
  }

  function attach() {
    if (!attached) {
      dbg.addDebuggee(application);
      attached = true;
    }
  }

  const desiredBreakpoints = new Map(); // file -> Set<number>
  let inPauseLoop = false;
  let activeStepCleanup = null;

  function clearStepHooks() {
    if (activeStepCleanup) {
      try {
        activeStepCleanup();
      } catch (_) {}
      activeStepCleanup = null;
    }
  }

  function urlMatches(scriptUrl, file) {
    if (!scriptUrl || !file) return false;
    if (scriptUrl === file) return true;
    return scriptUrl.endsWith("/" + file) || scriptUrl.endsWith(":" + file);
  }

  function installForScript(script) {
    if (!script || !script.url) return;
    for (const [file, lines] of desiredBreakpoints.entries()) {
      if (!urlMatches(script.url, file)) continue;
      for (const line of lines) {
        const key = `${file}:${line}`;
        let keys = installed.get(script);
        if (!keys) installed.set(script, keys = new Set());
        if (keys.has(key)) continue;
        let offsets = [];
        try {
          offsets = script.getLineOffsets(line);
          if ((!offsets || offsets.length === 0) && typeof script.getAllOffsets === "function") {
            const all = script.getAllOffsets();
            for (let candidate = line; candidate <= line + 3 && candidate < all.length; candidate++) {
              if (all[candidate] && all[candidate].length > 0) {
                offsets = all[candidate];
                break;
              }
            }
          }
        } catch (_) {
          offsets = [];
        }
        if (offsets && offsets.length > 0) {
          try {
            script.setBreakpoint(offsets[0], {
              hit(frame) {
                pause(frame, "breakpoint");
              },
            });
            keys.add(key);
          } catch (_) {}
        }
      }
    }
  }

  function syncBreakpoints(bps) {
    if (!Array.isArray(bps)) return;
    if (!bps.length && !desiredBreakpoints.size) return;
    attach();
    desiredBreakpoints.clear();
    for (const [file, line] of bps) {
      if (!desiredBreakpoints.has(file)) desiredBreakpoints.set(file, new Set());
      desiredBreakpoints.get(file).add(line);
    }
    for (const script of dbg.findScripts()) {
      installForScript(script);
    }
  }

  dbg.onNewScript = script => {
    if (desiredBreakpoints.size) installForScript(script);
  };

  dbg.onDebuggerStatement = frame => {
    pause(frame, "debugger_statement");
  };

  function summarizeValue(v) {
    if (v === undefined) return { type: "undefined" };
    if (v === null) return { type: "null", value: null };
    const t = typeof v;
    if (t === "number" || t === "boolean" || t === "string") {
      return { type: t, value: t === "string" && v.length > 512 ? v.slice(0, 512) + "…" : v };
    }
    if (t === "bigint" || t === "symbol") return { type: t, value: String(v) };
    if (t === "object") {
      if ("class" in v) {
        if (v.class === "Function") return { type: "function", name: v.name || "(anonymous)" };
        if (v.class === "Array") {
          try {
            const arr = [];
            const lenDesc = v.getOwnPropertyDescriptor("length");
            const len = lenDesc && typeof lenDesc.value === "number" ? Math.min(lenDesc.value, 16) : 0;
            for (let i = 0; i < len; i++) {
              const d = v.getOwnPropertyDescriptor(String(i));
              arr.push(d && "value" in d ? summarizeValue(d.value) : { type: "empty" });
            }
            return { type: "array", className: "Array", preview: arr };
          } catch (_) {}
        }
        return { type: "object", className: v.class || "Object" };
      }
      if (v.uninitialized) return { type: "uninitialized" };
      if (v.optimizedOut) return { type: "optimized_out" };
      if (v.missingArguments) return { type: "missing_arguments" };
    }
    return { type: t, value: String(v) };
  }

  function extractScopes(frame) {
    const scopes = [];
    let env = frame.environment;
    let depth = 0;
    while (env && depth < 10) {
      const envType = env.type || "unknown";
      if (envType === "object" && !env.parent) {
        break;
      }
      const vars = {};
      try {
        const names = env.names();
        for (let i = 0; i < names.length && i < 48; i++) {
          const n = names[i];
          if (n.startsWith("__cavetto") || n === "cavettoEmit") continue;
          try {
            vars[n] = summarizeValue(env.getVariable(n));
          } catch (_) {
            vars[n] = { type: "unavailable" };
          }
        }
      } catch (_) {}
      scopes.push({ type: envType, variables: vars });
      env = env.parent;
      depth++;
    }
    return scopes;
  }

  function captureFrames(topFrame) {
    const rawFrames = [];
    const jsonFrames = [];
    let cur = topFrame;
    let index = 0;
    while (cur && index < 64) {
      let line = 0;
      let column = 0;
      let url = "<unknown>";
      if (cur.script) {
        url = cur.script.url || "<eval>";
        try {
          const loc = cur.script.getOffsetLocation(cur.offset);
          line = loc.lineNumber || 0;
          column = loc.columnNumber || 0;
        } catch (_) {}
      }
      const fnName = cur.callee ? cur.callee.name || "(anonymous)" : "(top)";
      rawFrames.push(cur);
      jsonFrames.push({
        frameId: `frame-${index}`,
        index,
        functionName: fnName,
        url,
        location: {
          scriptId: url,
          lineNumber: line,
          columnNumber: column,
        },
        scopes: extractScopes(cur),
      });
      cur = cur.older;
      index++;
    }
    return { rawFrames, jsonFrames };
  }

  function armFrameStep(targetFrame, startLine) {
    clearStepHooks();
    const prevEnter = dbg.onEnterFrame;
    const onStepFn = function () {
      let curLine = startLine;
      if (this.script) {
        try {
          curLine = this.script.getOffsetLocation(this.offset).lineNumber;
        } catch (_) {}
      }
      if (startLine === null || curLine !== startLine) {
        clearStepHooks();
        pause(this, "step");
      }
    };
    const onPopFn = function () {
      if (targetFrame.older) {
        armFrameStep(targetFrame.older, null);
      } else {
        clearStepHooks();
      }
    };
    targetFrame.onStep = onStepFn;
    targetFrame.onPop = onPopFn;
    activeStepCleanup = () => {
      try { targetFrame.onStep = undefined; } catch (_) {}
      try { targetFrame.onPop = undefined; } catch (_) {}
      dbg.onEnterFrame = prevEnter;
    };
  }

  function pause(topFrame, reason) {
    if (inPauseLoop) return;
    inPauseLoop = true;
    clearStepHooks();
    dbg.onEnterFrame = undefined;
    try {
      const { rawFrames, jsonFrames } = captureFrames(topFrame);
      const pauseSnap = { reason, frames: jsonFrames };
      for (;;) {
        const rawCmd = __cavettoDebugExchangePause(JSON.stringify(pauseSnap));
        if (!rawCmd) {
          detach();
          return;
        }
        const cmd = JSON.parse(rawCmd);
        if (!cmd || cmd.op === "detach") {
          detach();
          return;
        }
        if (cmd.op === "sync_breakpoints") {
          syncBreakpoints(cmd.breakpoints);
          continue;
        }
        if (cmd.op === "eval") {
          const idx = typeof cmd.frameIndex === "number" ? cmd.frameIndex : 0;
          const target = rawFrames[idx];
          if (!target) {
            __cavettoDebugReply(false, JSON.stringify({ error: `frame index ${idx} out of range` }));
            continue;
          }
          try {
            const completion = __cavettoDebugEvalWithPermit(target, cmd.expression);
            if (!completion) {
              __cavettoDebugReply(true, JSON.stringify({ terminated: true }));
            } else if ("throw" in completion) {
              __cavettoDebugReply(
                false,
                JSON.stringify({
                  error: "evaluation threw",
                  exception: summarizeValue(completion.throw),
                })
              );
            } else {
              __cavettoDebugReply(
                true,
                JSON.stringify({ result: summarizeValue(completion.return) })
              );
            }
          } catch (err) {
            __cavettoDebugReply(false, JSON.stringify({ error: String(err) }));
          }
          continue;
        }
        if (cmd.op === "snapshot") {
          let scripts = [];
          try {
            scripts = dbg.findScripts().slice(0, 256).map(s => ({
              url: s.url || "<eval>",
              startLine: s.startLine || 0,
              lineCount: s.lineCount || 0,
              format: s.format || "",
            }));
          } catch (_) {}
          const breakpoints = [];
          for (const [file, lines] of desiredBreakpoints.entries()) {
            breakpoints.push({ file, lines: [...lines] });
          }
          let snapshotFrames = jsonFrames;
          try {
            snapshotFrames = captureFrames(topFrame).jsonFrames;
          } catch (_) {}
          __cavettoDebugReply(true, JSON.stringify({
            reason: pauseSnap.reason,
            frames: snapshotFrames,
            breakpoints,
            scripts,
          }));
          continue;
        }
        if (cmd.op === "set_variable") {
          const idx = typeof cmd.frameIndex === "number" ? cmd.frameIndex : 0;
          const target = rawFrames[idx];
          if (!target) {
            __cavettoDebugReply(false, JSON.stringify({ error: `frame index ${idx} out of range` }));
            continue;
          }
          const name = typeof cmd.name === "string" ? cmd.name : "";
          if (!name) {
            __cavettoDebugReply(false, JSON.stringify({ error: "variable name is required" }));
            continue;
          }
          let env = target.environment;
          let depth = 0;
          let outcome = "not found";
          let current;
          while (env && depth < 10) {
            let names = [];
            try { names = env.names(); } catch (_) {}
            if (names.includes(name)) {
              try {
                env.setVariable(name, cmd.value);
                current = env.getVariable(name);
                outcome = "written";
              } catch (err) {
                outcome = "error";
                __cavettoDebugReply(false, JSON.stringify({ error: String(err) }));
              }
              break;
            }
            env = env.parent;
            depth++;
          }
          if (outcome === "not found") {
            __cavettoDebugReply(false, JSON.stringify({ error: `variable ${name} not found in frame ${idx}` }));
          } else if (outcome === "written") {
            __cavettoDebugReply(true, JSON.stringify({ frameIndex: idx, name, value: summarizeValue(current) }));
          }
          continue;
        }
        if (cmd.op === "step") {
          const action = cmd.action || "continue";
          const startLine = jsonFrames[0]?.location?.lineNumber ?? null;
          if (action === "step_into") {
            const prev = dbg.onEnterFrame;
            armFrameStep(topFrame, startLine);
            dbg.onEnterFrame = child => {
              armFrameStep(child, null);
            };
            const cleanup = activeStepCleanup;
            activeStepCleanup = () => {
              cleanup?.();
              dbg.onEnterFrame = prev;
            };
          } else if (action === "step_over") {
            armFrameStep(topFrame, startLine);
          } else if (action === "step_out") {
            clearStepHooks();
            if (topFrame.older) {
              const older = topFrame.older;
              topFrame.onPop = () => armFrameStep(older, null);
              activeStepCleanup = () => {
                try { topFrame.onPop = undefined; } catch (_) {}
              };
            }
          }
          return;
        }
      }
    } finally {
      inPauseLoop = false;
    }
  }

  globalThis.__cavettoDebugSync = (bpsJson, pauseNow, reset) => {
    if (reset) detach();
    if (!attached && !pauseNow && bpsJson === "[]") return;
    if (pauseNow) attach();
    try {
      syncBreakpoints(JSON.parse(bpsJson));
    } catch (_) {}
    if (pauseNow) {
      dbg.onEnterFrame = frame => {
        dbg.onEnterFrame = undefined;
        pause(frame, "interrupt");
      };
    } else {
      dbg.onEnterFrame = undefined;
    }
  };

  globalThis.__cavettoDebugInterrupt = () => {
    attach();
    const f = dbg.getNewestFrame();
    if (f) {
      pause(f, "interrupt");
    } else {
      dbg.onEnterFrame = frame => {
        dbg.onEnterFrame = undefined;
        pause(frame, "interrupt");
      };
    }
  };
})();
