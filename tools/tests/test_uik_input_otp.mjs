// Implementation-level Solid/Scene regression. No physical clipboard, caret or IME.
import assert from "node:assert/strict";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import vm from "node:vm";
import { buildApplication } from "../app-build.mjs";

const dir = await fs.mkdtemp(path.join(os.tmpdir(), "cavetto-input-otp-"));
try {
  const output = path.join(dir, "otp.js");
  await buildApplication({ entry: "tests/fixtures/uik/input-otp.tsx", output,
    artifactId: "uik-input-otp:test", framework: "solid", profile: "debug" });
  const host = vm.createContext({ console, queueMicrotask, performance, setTimeout, clearTimeout,
    cavettoEmit() {} });
  vm.runInContext(await fs.readFile(output, "utf8"), host, { filename: output });
  host.__cavettoTick();
  const node = () => {
    const pending = [JSON.parse(host.__otpScene())];
    while (pending.length) {
      const current = pending.pop();
      if (current.attrs?.id === "otp") return current;
      pending.push(...(current.children ?? []));
    }
    assert.fail("InputOTP did not mount");
  };
  function input(candidate, expected) {
    assert.equal(host.__cavettoDispatchEvent({ publicId: "otp", eventType: "input", value: candidate }), true);
    host.__cavettoTick();
    const actual = host.__otpChanges.at(-1);
    assert(actual.isWellFormed(), "callback must not split a surrogate pair");
    assert.equal(actual, expected, "callback for " + candidate);
    assert.equal(node().attrs.value, expected, "controlled Scene value");
    assert(node().attrs.value.isWellFormed(), "Scene must not contain a split surrogate pair");
  }
  assert.equal(node().name, "input");
  input("1234567", "123456");
  input("12345😀7", "12345😀");
  input("12345", "12345"); // deletion after the clipped candidate
  input("1234😀5", "1234😀5"); // insertion in the middle, six code points
  input("1234😀56", "1234😀5"); // edit at capacity with unchanged controlled result
  input("😀😁😂😃😄😅😆", "😀😁😂😃😄😅");
  input("😀😁😂😃😄", "😀😁😂😃😄");
  input("😀😁😂😃😄Z", "😀😁😂😃😄Z");
  input("", "");
  console.log("PASS InputOTP six-code-point boundary, controlled echo and subsequent edits (VM only)");
} finally {
  await fs.rm(dir, { recursive: true, force: true });
}
