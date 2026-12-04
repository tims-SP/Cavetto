// D0 Hermes DebuggerAPI synchronous scope-capture proof fixture.
// Compiled with `hermesc -Og -Xg3` (debug profile: lexical debug info enabled).
(function () {
  function createCounter(seed) {
    var capturedVar = seed * 10;
    let blockOuter = "outer-val";
    const explicitUndef = undefined;

    function innerStep(delta) {
      let shadowed = "inner-shadow";
      if (delta > 0) {
        let blockLocal = seed + delta;
        let innerNested = capturedVar + blockLocal;
        debugger;
        return innerNested + (explicitUndef === undefined ? 1 : 0);
      }
      return capturedVar + (shadowed ? 0 : 1);
    }

    let shadowed = "outer-shadow";
    return innerStep(3) + (shadowed && blockOuter ? 0 : 1);
  }

  globalThis.__D0_PROBE_RESULT__ = createCounter(4);
})();
