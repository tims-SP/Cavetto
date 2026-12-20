// Spec: docs/specs/node-compat.md
import assert from "node:assert/strict";
import {assertionExpression} from "./assert-location.mts";

let failures = 0;

function check(name: string, actual: string | undefined, expected: string | undefined): void {
  try {
    assert.equal(actual, expected);
  } catch {
    failures += 1;
    console.error(`FAIL ${name}\n  expected: ${String(expected)}\n  actual:   ${String(actual)}`);
  }
}

const src1 = `  t.assert.throws(() => t.assert.ok(1 === 2), /boom/);`;
check("deep call", assertionExpression(src1, 1, 27), "t.assert.ok(1 === 2)");
check("receiver boundary", assertionExpression(src1, 1, 5), undefined);
check("throws call untouched", assertionExpression(src1, 1, 4), undefined);
check("member start", assertionExpression(src1, 1, 11), undefined);

const src2 = `const x = 1;\nfoo.ok(  a  +  b  );\n`;
check("exact spacing", assertionExpression(src2, 2, 1), "foo.ok(  a  +  b  )");
check("line mismatch", assertionExpression(src2, 1, 1), undefined);
check("no location", assertionExpression(src2, 2, 0), undefined);

const src3 = `t.assert.ok("a (b) \\" c");`;
check("quoted parens", assertionExpression(src3, 1, 1), `t.assert.ok("a (b) \\" c")`);

const src4 = `t.assert.ok(1, 2;`;
check("mismatched", assertionExpression(src4, 1, 1), undefined);

const src5 = `assert.ok(1); t.assert.ok(2);`;
check("first adjacent", assertionExpression(src5, 1, 1), "assert.ok(1)");
check("second adjacent", assertionExpression(src5, 1, 19), "t.assert.ok(2)");

const src6 = `t.assert.throws(() => 1);`;
check("not ok", assertionExpression(src6, 1, 1), undefined);

check("Unicode alias", assertionExpression("断言.ok(false)", 1, 1), "断言.ok(false)");

if (failures > 0) {
  process.exitCode = 1;
} else {
  console.log("assert-location tests passed");
}
