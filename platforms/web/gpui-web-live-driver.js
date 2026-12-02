// Browser-side orchestrator for live Hermes WASM HBC -> gpui_web Canvas.
// Active only when URL search params contain mode=live.
(function () {
  const params = new URLSearchParams(window.location.search);
  if (params.get("mode") !== "live") {
    return;
  }
  const framework = params.get("f") === "solid" ? "solid" : "svelte";

  function failBench(message) {
    console.error("GPUI_WEB_LIVE_DRIVER_FAIL:" + message);
    const el = document.getElementById("gpui-bench-result");
    if (el) {
      el.textContent = JSON.stringify({ error: String(message), framework });
      el.setAttribute("data-status", "fail");
    }
  }

  function sleep(ms) {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }

  async function waitForBindings(timeoutMs) {
    const start = performance.now();
    while (performance.now() - start < timeoutMs) {
      const b = window.wasmBindings;
      if (
        b &&
        typeof b.gpui_web_push_hermes_batch === "function" &&
        typeof b.gpui_web_get_state === "function"
      ) {
        const state = JSON.parse(b.gpui_web_get_state());
        if (state.ready) {
          return b;
        }
      }
      await sleep(25);
    }
    throw new Error("Timed out waiting for gpui_web wasmBindings to become ready");
  }

  async function waitForState(bindings, predicate, timeoutMs, label) {
    const start = performance.now();
    let lastRaw = "";
    while (performance.now() - start < timeoutMs) {
      lastRaw = bindings.gpui_web_get_state();
      const state = JSON.parse(lastRaw);
      if (state.error) {
        throw new Error("Rust GPUI Web error: " + state.error);
      }
      if (predicate(state)) {
        return state;
      }
      await sleep(4);
    }
    throw new Error("Timed out waiting for state: " + label + " (last=" + lastRaw + ")");
  }

  async function runLive() {
    const bindings = await waitForBindings(30000);
    if (typeof window.CreateHermesVM !== "function") {
      throw new Error("CreateHermesVM is not available on window");
    }

    const chunkStore = new Map();
    const errs = [];
    let forwardedBatches = 0;

    function handleStdoutLine(raw) {
      const line = String(raw);
      if (line.startsWith("HERMES_MUTATION_BATCH:")) {
        const payload = line.slice("HERMES_MUTATION_BATCH:".length);
        forwardedBatches += 1;
        bindings.gpui_web_push_hermes_batch(payload);
        return;
      }
      if (line.startsWith("HERMES_MUTATION_CHUNK:")) {
        const rest = line.slice("HERMES_MUTATION_CHUNK:".length);
        const c1 = rest.indexOf(":");
        const c2 = rest.indexOf(":", c1 + 1);
        const c3 = rest.indexOf(":", c2 + 1);
        if (c1 < 0 || c2 < 0 || c3 < 0) {
          throw new Error("Malformed HERMES_MUTATION_CHUNK header");
        }
        const id = rest.slice(0, c1);
        const idx = Number(rest.slice(c1 + 1, c2));
        const total = Number(rest.slice(c2 + 1, c3));
        const slice = rest.slice(c3 + 1);
        let entry = chunkStore.get(id);
        if (!entry) {
          entry = { parts: new Array(total), received: 0, total };
          chunkStore.set(id, entry);
        }
        entry.parts[idx] = slice;
        entry.received += 1;
        if (entry.received === entry.total) {
          const fullPayload = entry.parts.join("");
          chunkStore.delete(id);
          forwardedBatches += 1;
          bindings.gpui_web_push_hermes_batch(fullPayload);
        }
        return;
      }
      if (line.startsWith("GPUI_SCENE_OK:")) {
        console.log("GPUI_WEB_LIVE_HERMES:" + line);
      }
    }

    const vm = await window.CreateHermesVM({
      locateFile: (name) => "./" + name,
      print: (line) => {
        try {
          handleStdoutLine(line);
        } catch (err) {
          errs.push(String(err));
        }
      },
      printErr: (line) => errs.push(String(line)),
    });

    const files = [
      ["bootstrap.hbc", "/bootstrap.hbc"],
      [framework + ".hbc", "/app.hbc"],
      ["click.hbc", "/click.hbc"],
      ["dynamic_step.hbc", "/dynamic_step.hbc"],
      ["matched_step.hbc", "/matched_step.hbc"],
    ];
    for (const [url, target] of files) {
      const resp = await fetch("./" + url);
      if (!resp.ok) {
        throw new Error("Failed to fetch " + url + ": HTTP " + resp.status);
      }
      vm.FS.writeFile(target, new Uint8Array(await resp.arrayBuffer()));
    }

    const rcBoot = vm.ccall("hermes_run_hbc_file", "number", ["string"], ["/bootstrap.hbc"]);
    if (rcBoot === -6) {
      throw new Error("bootstrap.hbc failed: " + errs.join("\n"));
    }
    const rcApp = vm.ccall("hermes_run_hbc_file", "number", ["string"], ["/app.hbc"]);
    if (rcApp === -6) {
      throw new Error(framework + ".hbc failed: " + errs.join("\n"));
    }
    if (errs.length > 0) {
      throw new Error("Hermes init stderr: " + errs.join("\n"));
    }
    if (chunkStore.size > 0) {
      throw new Error("Incomplete chunked batches after init: " + chunkStore.size);
    }
    console.log(
      "GPUI_WEB_LIVE_INIT_SENT:" + framework + ":batches=" + forwardedBatches
    );

    await waitForState(
      bindings,
      (st) => st.phase === "interactive",
      15000,
      "initial scene applied and verified"
    );

    // Phase 1: Deterministic 120 synchronized updates
    for (let i = 0; i < 120; i++) {
      const before = JSON.parse(bindings.gpui_web_get_state());
      const expectedSamples = before.render_samples + 1;
      const rcClick = vm.ccall("hermes_run_hbc_file", "number", ["string"], ["/click.hbc"]);
      if (rcClick === -6) {
        throw new Error("click.hbc failed at step " + (i + 1) + ": " + errs.join("\n"));
      }
      if (errs.length > 0) {
        throw new Error("Hermes click stderr at step " + (i + 1) + ": " + errs.join("\n"));
      }
      await waitForState(
        bindings,
        (st) => st.applied_updates >= i + 1 && st.render_samples >= expectedSamples,
        5000,
        "render sample for click " + (i + 1)
      );
      await sleep(16);
    }
    console.log("GPUI_WEB_LIVE_CLICKS_DONE:" + framework + ":total_batches=" + forwardedBatches);

    // Phase 2: Dynamic GPUI window workload breakdown (8 steps)
    await waitForState(bindings, (st) => st.phase === "dynamic", 10000, "dynamic phase");
    for (let i = 0; i < 8; i++) {
      const before = JSON.parse(bindings.gpui_web_get_state());
      const expectedDyn = (before.dynamic_samples || 0) + 1;
      const rcDyn = vm.ccall("hermes_run_hbc_file", "number", ["string"], ["/dynamic_step.hbc"]);
      if (rcDyn === -6) {
        throw new Error("dynamic_step.hbc failed at step " + (i + 1) + ": " + errs.join("\n"));
      }
      if (errs.length > 0) {
        throw new Error("Hermes dynamic stderr: " + errs.join("\n"));
      }
      await waitForState(
        bindings,
        (st) => (st.dynamic_samples || 0) >= expectedDyn,
        8000,
        "dynamic render sample " + (i + 1)
      );
    }

    // Phase 3 (Rust host control) runs on Rust side; wait for Phase 4 (matched_framework)
    await waitForState(bindings, (st) => st.phase === "matched_framework", 30000, "matched_framework phase");
    for (let i = 0; i < 60; i++) {
      const before = JSON.parse(bindings.gpui_web_get_state());
      const expectedMatched = (before.matched_samples || 0) + 1;
      const t0 = performance.now();
      const rcMatched = vm.ccall("hermes_run_hbc_file", "number", ["string"], ["/matched_step.hbc"]);
      const evalUs = Math.max(1, Math.round((performance.now() - t0) * 1000));
      if (typeof bindings.gpui_web_record_matched_eval_us === "function") {
        bindings.gpui_web_record_matched_eval_us(evalUs);
      }
      if (rcMatched === -6) {
        throw new Error("matched_step.hbc failed at step " + (i + 1) + ": " + errs.join("\n"));
      }
      if (errs.length > 0) {
        throw new Error("Hermes matched_step stderr: " + errs.join("\n"));
      }
      await waitForState(
        bindings,
        (st) => (st.matched_samples || 0) >= expectedMatched,
        8000,
        "matched render sample " + (i + 1)
      );
    }

    // Phase 5a: Timed burst (60 batches at 2ms interval)
    await waitForState(bindings, (st) => st.phase === "timed_burst", 90000, "timed_burst phase");
    for (let i = 0; i < 60; i++) {
      const rcClick = vm.ccall("hermes_run_hbc_file", "number", ["string"], ["/click.hbc"]);
      if (rcClick === -6) {
        throw new Error("timed click.hbc failed at step " + (i + 1) + ": " + errs.join("\n"));
      }
      if (errs.length > 0) {
        throw new Error("Hermes timed stderr: " + errs.join("\n"));
      }
      await sleep(2);
    }

    // Phase 5b: Immediate zero-delay unthrottled burst (120 batches pushed synchronously without sleep)
    await waitForState(bindings, (st) => st.phase === "immediate_burst", 90000, "immediate_burst phase");
    for (let i = 0; i < 120; i++) {
      const rcClick = vm.ccall("hermes_run_hbc_file", "number", ["string"], ["/click.hbc"]);
      if (rcClick === -6) {
        throw new Error("immediate click.hbc failed at step " + (i + 1) + ": " + errs.join("\n"));
      }
      if (errs.length > 0) {
        throw new Error("Hermes immediate stderr: " + errs.join("\n"));
      }
    }
    await waitForState(bindings, (st) => st.phase === "done", 90000, "benchmark completion");
  }

  runLive().catch((err) => failBench(err && err.stack ? err.stack : String(err)));
})();
