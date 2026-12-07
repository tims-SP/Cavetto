/**
 * B1 — Isolated JS Engine Microbenchmarks (zero GPUI, zero framework, zero Scene).
 * Identical ES2020 workload executed in Browser-Native JS, Hermes WASM + HBC v99, and Native Hermes.
 */
(function (root) {
  function nowMs() {
    return typeof performance !== "undefined" && typeof performance.now === "function"
      ? performance.now()
      : Date.now();
  }

  function summarizeUs(samples) {
    if (!samples.length) {
      return { samples: 0, min_us: 0, p50_us: 0, p90_us: 0, p95_us: 0, p99_us: 0, max_us: 0, mean_us: 0, stddev_us: 0, cv_pct: 0 };
    }
    var s = samples.slice().sort(function (a, b) { return a - b; });
    function pct(p) {
      return s[Math.min(s.length - 1, Math.round((s.length - 1) * p))];
    }
    var sum = 0;
    for (var i = 0; i < s.length; i++) sum += s[i];
    var mean = sum / s.length;
    var varSum = 0;
    for (var j = 0; j < s.length; j++) {
      var d = s[j] - mean;
      varSum += d * d;
    }
    var stddev = Math.sqrt(varSum / s.length);
    var cv = mean > 0 ? (stddev / mean) * 100 : 0;
    return {
      samples: s.length,
      min_us: Math.round(s[0] * 10) / 10,
      p50_us: Math.round(pct(0.5) * 10) / 10,
      p90_us: Math.round(pct(0.9) * 10) / 10,
      p95_us: Math.round(pct(0.95) * 10) / 10,
      p99_us: Math.round(pct(0.99) * 10) / 10,
      max_us: Math.round(s[s.length - 1] * 10) / 10,
      mean_us: Math.round(mean * 10) / 10,
      stddev_us: Math.round(stddev * 10) / 10,
      cv_pct: Math.round(cv * 10) / 10
    };
  }

  function hotLeaf(a, b) {
    return ((a * 31 + b) ^ (a >>> 3)) & 0x7fffffff;
  }

  function caseArithLoopCalls(scale) {
    var n = Math.max(1000, Math.floor(20000 * scale));
    var acc = 17;
    for (var i = 0; i < n; i++) {
      if ((i & 3) === 0) {
        acc = hotLeaf(acc, i);
      } else if ((i & 3) === 1) {
        acc = (acc + i * 7) & 0x7fffffff;
      } else {
        acc = hotLeaf(i, acc) ^ 0x5a5a;
      }
    }
    return { ops: n, checksum: acc };
  }

  function caseObjectAllocShape(scale) {
    var n = Math.max(500, Math.floor(4000 * scale));
    var arr = new Array(n);
    var acc = 0;
    for (var i = 0; i < n; i++) {
      var obj = { a: i, b: i + 1, c: "k" + (i & 15) };
      if ((i & 3) === 1) obj.d = i * 2;
      if ((i & 7) === 2) obj.e = true;
      arr[i] = obj;
    }
    for (var j = 0; j < n; j++) {
      var o = arr[j];
      var keys = Object.keys(o);
      acc = (acc + o.a + o.b + keys.length) & 0x7fffffff;
    }
    return { ops: n * 2, checksum: acc };
  }

  function caseArrayTypedSort(scale) {
    var n = Math.max(500, Math.floor(3000 * scale));
    var jsArr = new Array(n);
    var ta = new Int32Array(n);
    for (var i = 0; i < n; i++) {
      var v = (i * 1103515245 + 12345) & 0x7fffffff;
      jsArr[i] = v % 10000;
      ta[i] = v % 10000;
    }
    jsArr.sort(function (x, y) { return x - y; });
    ta.sort();
    var sum = 0;
    for (var j = 0; j < n; j++) {
      sum = (sum + jsArr[j] + ta[j]) & 0x7fffffff;
    }
    return { ops: n, checksum: sum };
  }

  function caseStringOps(scale) {
    var n = Math.max(300, Math.floor(2500 * scale));
    var acc = 0;
    var parts = [];
    for (var i = 0; i < n; i++) {
      var s = "node-" + i + "-label-" + ((i * 13) % 97);
      parts.push(s);
      if (parts.length === 32) {
        var joined = parts.join("|");
        var idx = joined.indexOf("label");
        acc = (acc + joined.length + idx + joined.split("|").length) & 0x7fffffff;
        parts.length = 0;
      }
    }
    return { ops: n, checksum: acc };
  }

  function caseJsonRoundtrip(scale) {
    var n = Math.max(100, Math.floor(600 * scale));
    var payload = [];
    for (var i = 0; i < 40; i++) {
      payload.push({ id: i + 1, kind: "row", attrs: { theme: i % 2 ? "dark" : "light", pad: 8 }, text: "item-" + i });
    }
    var acc = 0;
    for (var j = 0; j < n; j++) {
      var str = JSON.stringify(payload);
      var parsed = JSON.parse(str);
      acc = (acc + str.length + parsed.length + parsed[0].id) & 0x7fffffff;
    }
    return { ops: n, checksum: acc };
  }

  function caseClosureRetention(scale) {
    var n = Math.max(400, Math.floor(3000 * scale));
    var closures = new Array(n);
    for (var i = 0; i < n; i++) {
      (function (x) {
        var captured = { v: x, tag: "c" + (x & 7) };
        closures[i] = function (d) { return captured.v + d; };
      })(i);
    }
    var sum = 0;
    for (var j = 0; j < n; j++) {
      sum = (sum + closures[j](j & 15)) & 0x7fffffff;
    }
    closures.length = 0;
    return { ops: n * 2, checksum: sum };
  }

  function caseExceptionThrowCatch(scale) {
    var n = Math.max(100, Math.floor(800 * scale));
    var acc = 0;
    for (var i = 0; i < n; i++) {
      try {
        if ((i & 1) === 0) {
          throw new Error("bench-err-" + (i & 7));
        }
        acc += 1;
      } catch (e) {
        acc = (acc + e.message.length) & 0x7fffffff;
      }
    }
    return { ops: n, checksum: acc };
  }

  function casePromiseMicrotasksSyncSetup(scale) {
    var n = Math.max(200, Math.floor(1500 * scale));
    var count = 0;
    var p = Promise.resolve(0);
    for (var i = 0; i < n; i++) {
      p = p.then(function (v) {
        count += 1;
        return v + 1;
      });
    }
    return { ops: n, promise: p, getCount: function () { return count; } };
  }

  function caseGcPressure(scale) {
    var n = Math.max(400, Math.floor(3500 * scale));
    var ring = new Array(256);
    var acc = 0;
    for (var i = 0; i < n; i++) {
      ring[i & 255] = { idx: i, arr: [i, i + 1, i + 2, "s" + i] };
      acc = (acc + ring[i & 255].idx) & 0x7fffffff;
    }
    return { ops: n, checksum: acc };
  }

  var SYNC_CASES = [
    ["arith_loop_calls", caseArithLoopCalls],
    ["object_alloc_shape", caseObjectAllocShape],
    ["array_typed_sort", caseArrayTypedSort],
    ["string_ops", caseStringOps],
    ["json_roundtrip", caseJsonRoundtrip],
    ["closure_retention", caseClosureRetention],
    ["exception_throw_catch", caseExceptionThrowCatch],
    ["gc_pressure", caseGcPressure]
  ];

  root.__cavettoB1RunSync = function (opts) {
    var cfg = opts || {};
    var warmup = typeof cfg.warmup === "number" ? cfg.warmup : 10;
    var rounds = typeof cfg.rounds === "number" ? cfg.rounds : 7;
    var samplesPerRound = typeof cfg.samplesPerRound === "number" ? cfg.samplesPerRound : 12;
    var scale = typeof cfg.scale === "number" ? cfg.scale : 1.0;

    var proof = typeof root.cavettoVmProof === "function"
      ? root.cavettoVmProof()
      : { engine: "native-js", bytecodeVersion: null, inHermesRuntime: false };

    var subcases = {};
    var totalChecksum = 0;
    var totalOps = 0;

    for (var c = 0; c < SYNC_CASES.length; c++) {
      var id = SYNC_CASES[c][0];
      var fn = SYNC_CASES[c][1];

      for (var w = 0; w < warmup; w++) {
        fn(scale);
      }

      var samplesUs = [];
      var caseOps = 0;
      for (var r = 0; r < rounds; r++) {
        for (var s = 0; s < samplesPerRound; s++) {
          var t0 = nowMs();
          var res = fn(scale);
          var dtUs = Math.max(0.1, (nowMs() - t0) * 1000.0);
          samplesUs.push(dtUs);
          caseOps += res.ops;
          totalChecksum = (totalChecksum ^ res.checksum) & 0x7fffffff;
        }
      }
      totalOps += caseOps;
      var dist = summarizeUs(samplesUs);
      var totalSec = samplesUs.reduce(function (a, b) { return a + b; }, 0) / 1e6;
      subcases[id] = {
        ops: caseOps,
        throughput_ops_per_sec: totalSec > 0 ? Math.round(caseOps / totalSec) : 0,
        latency_us: dist
      };
    }

    return JSON.stringify({
      proof: proof,
      warmup: warmup,
      rounds: rounds,
      samples_per_round: samplesPerRound,
      scale: scale,
      total_ops: totalOps,
      checksum: totalChecksum,
      subcases: subcases
    });
  };

  // Async promise/microtask benchmark (called cleanly in both browser native JS and Hermes WASM)
  root.__cavettoB1RunPromises = function (opts) {
    var cfg = opts || {};
    var rounds = typeof cfg.rounds === "number" ? cfg.rounds : 7;
    var scale = typeof cfg.scale === "number" ? cfg.scale : 1.0;
    var samplesUs = [];
    var totalOps = 0;
    var i = 0;

    function nextRound(resolve) {
      if (i >= rounds) {
        var dist = summarizeUs(samplesUs);
        var totalSec = samplesUs.reduce(function (a, b) { return a + b; }, 0) / 1e6;
        var outJson = JSON.stringify({
          ops: totalOps,
          throughput_ops_per_sec: totalSec > 0 ? Math.round(totalOps / totalSec) : 0,
          latency_us: dist
        });
        root.__cavettoB1PromisesResult = outJson;
        if (typeof root.__cavettoAsyncDone === "function") {
          root.__cavettoAsyncDone("b1_promises", outJson);
        }
        resolve(outJson);
        return;
      }
      i += 1;
      var t0 = nowMs();
      var item = casePromiseMicrotasksSyncSetup(scale);
      item.promise.then(function () {
        var dtUs = Math.max(0.1, (nowMs() - t0) * 1000.0);
        samplesUs.push(dtUs);
        totalOps += item.ops;
        nextRound(resolve);
      });
    }

    return new Promise(nextRound);
  };
})(globalThis);
