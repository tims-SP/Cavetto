from pathlib import Path
p=Path("tests/ts/run-app-sdk.ts")
s=p.read_text()
mark='    delete globalThis.__cavettoCapabilityCall;\n    assert.equal(clipboard.readText().code, "UNSUPPORTED_CAPABILITY");'
assert s.count(mark)==1
s=s.replace(mark,'''    // The dedicated reader is the only route to Core task results. Exercise
    // the packed SDK against the same wire format as the native delivery turn.
    const complete = {
      ...terminal,
      snapshot: { ...terminal.snapshot, revision: 132, completed: 7, total: 7 },
    };
    const reply = (value) => JSON.stringify({ ...before, value });
    const calls = [];
    let response = reply(complete);
    globalThis.__cavettoReadAdmissionResult = (payload) => {
      calls.push(JSON.parse(payload));
      return response;
    };
    for (const invalid of [
      null, {}, { ...before, taskId: "invalid" }, { ...before, provider: "other" },
      { ...before, committedCursor: Array(32) },
      { ...before, committedCursor: Array(31).fill(1) },
      { ...before, committedCursor: Array(32).fill(-1) },
      { ...before, committedCursor: Array(32).fill(256) },
      { ...before, committedCursor: Array(32).fill(1.5) },
      { get taskId() { throw Error("unreadable"); }, committedCursor: before.committedCursor },
    ]) assert.equal((await readAdmissionResult(invalid)).code, "INVALID_ARGUMENT");
    assert.deepEqual(calls, []);
    assert.deepEqual(await readAdmissionResult(before), { ok: true, value: complete });
    assert.deepEqual(calls, [before]);
    response = reply(null);
    assert.deepEqual(await readAdmissionResult(before), { ok: true, value: null });
    for (const status of ["Cancelled", { Failed: "Conflict" }, { Failed: "Io" }, { Failed: "UnknownOutcome" }]) {
      const failed = { ...complete, snapshot: { ...complete.snapshot, status } };
      response = reply(failed);
      assert.deepEqual(await readAdmissionResult(before), { ok: true, value: failed });
    }
    for (const invalid of [
      "bad JSON", null, "{}", JSON.stringify({ ...after, value: complete }),
      JSON.stringify({ ...before, taskId: otherTask.snapshot.id, value: null }),
      reply({ ...complete, cursor: before.committedCursor }),
      reply({ ...complete, cursor: [] }),
      reply({ ...complete, snapshot: { ...complete.snapshot, id: otherTask.snapshot.id } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, completed: 6 } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: "Running" } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: { Failed: "typo" } } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: {
        Succeeded: { ...complete.snapshot.status.Succeeded, name: "../outside.txt" },
      } } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: {
        Succeeded: { ...complete.snapshot.status.Succeeded, bytes: 1 },
      } } }),
      reply({ ...complete, snapshot: { ...complete.snapshot, status: {
        Succeeded: { ...complete.snapshot.status.Succeeded, sha256: "no" },
      } } }),
      reply({ ...complete, authorization: "not data" }),
    ]) {
      response = invalid;
      assert.equal((await readAdmissionResult(before)).code, "READ_ERROR");
    }
    for (const code of ["DENIED", "UNSUPPORTED_CAPABILITY", "RESYNC_REQUIRED"]) {
      response = JSON.stringify({ code });
      assert.deepEqual(await readAdmissionResult(before), { ok: false, code });
    }
    globalThis.__cavettoReadAdmissionResult = () => { throw Error("private host error"); };
    assert.deepEqual(await readAdmissionResult(before), { ok: false, code: "READ_ERROR" });
    delete globalThis.__cavettoReadAdmissionResult;
    assert.equal((await readAdmissionResult(before)).code, "UNSUPPORTED_CAPABILITY");
    assert.deepEqual(hostCalls, [write, write]);
    assert.deepEqual(state, committed);
''' +mark)
p.write_text(s)
