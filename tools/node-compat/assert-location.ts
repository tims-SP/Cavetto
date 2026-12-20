// Spec: docs/specs/node-compat.md

const MAX_SCAN = 64 * 1024;

function isIdentStart(ch: string): boolean {
  return (ch >= "a" && ch <= "z") || (ch >= "A" && ch <= "Z") || ch === "_" || ch === "$";
}

function isIdentPart(ch: string): boolean {
  return isIdentStart(ch) || (ch >= "0" && ch <= "9");
}

function isWhitespace(ch: string): boolean {
  return ch === " " || ch === "\t" || ch === "\r" || ch === "\n" || ch === "\f" || ch === "\v";
}

function skipString(source: string, start: number, limit: number): number {
  const quote = source.charAt(start);
  let i = start + 1;
  while (i < limit) {
    const ch = source.charAt(i);
    if (ch === "\\") {
      i += 2;
      continue;
    }
    if (ch === quote) return i + 1;
    if (ch === "\n") return -1;
    i += 1;
  }
  return -1;
}

function skipTemplateLiteral(source: string, start: number, limit: number): number {
  let i = start + 1;
  while (i < limit) {
    const ch = source.charAt(i);
    if (ch === "\\") {
      i += 2;
      continue;
    }
    if (ch === "`") return i + 1;
    if (ch === "$" && source.charAt(i + 1) === "{") {
      const end = skipBalanced(source, i + 1, limit);
      if (end < 0) return -1;
      i = end;
      continue;
    }
    i += 1;
  }
  return -1;
}

function skipLineComment(source: string, start: number, limit: number): number {
  let i = start + 2;
  while (i < limit && source.charAt(i) !== "\n") i += 1;
  return i;
}

function skipBlockComment(source: string, start: number, limit: number): number {
  let i = start + 2;
  while (i + 1 < limit) {
    if (source.charAt(i) === "*" && source.charAt(i + 1) === "/") return i + 2;
    i += 1;
  }
  return -1;
}

function skipBalanced(source: string, openIndex: number, limit: number): number {
  const matching: Record<string, string> = { "(": ")", "[": "]", "{": "}" };
  const stack: string[] = [matching[source.charAt(openIndex)]!];
  let i = openIndex + 1;
  while (i < limit) {
    const ch = source.charAt(i);
    if (ch === '"' || ch === "'") {
      i = skipString(source, i, limit);
      if (i < 0) return -1;
      continue;
    }
    if (ch === "`") {
      i = skipTemplateLiteral(source, i, limit);
      if (i < 0) return -1;
      continue;
    }
    if (ch === "/" && source.charAt(i + 1) === "/") {
      i = skipLineComment(source, i, limit);
      continue;
    }
    if (ch === "/" && source.charAt(i + 1) === "*") {
      i = skipBlockComment(source, i, limit);
      if (i < 0) return -1;
      continue;
    }
    if (ch === "(" || ch === "[" || ch === "{") {
      stack.push(matching[ch]!);
      i += 1;
      continue;
    }
    if (ch === ")" || ch === "]" || ch === "}") {
      if (stack.pop() !== ch) return -1;
      i += 1;
      if (stack.length === 0) return i;
      continue;
    }
    i += 1;
  }
  return -1;
}

function lineStartOffset(source: string, line: number): number {
  let current = 1;
  let i = 0;
  while (current < line) {
    const next = source.indexOf("\n", i);
    if (next < 0) return -1;
    i = next + 1;
    current += 1;
  }
  return i;
}

function skipTrivia(source: string, index: number, limit: number): number {
  let i = index;
  while (i < limit && isWhitespace(source.charAt(i))) i += 1;
  return i;
}

function parseChainReceiver(source: string, dotIndex: number, lowerBound: number): number | undefined {
  let cursor = dotIndex;
  let receiverStart = -1;
  for (;;) {
    let end = cursor;
    while (end > lowerBound && isWhitespace(source.charAt(end - 1))) end -= 1;
    let start = end;
    while (start > lowerBound && isIdentPart(source.charAt(start - 1))) start -= 1;
    if (start === end || !isIdentStart(source.charAt(start))) return undefined;
    receiverStart = start;
    let before = start;
    while (before > lowerBound && isWhitespace(source.charAt(before - 1))) before -= 1;
    if (before <= lowerBound || source.charAt(before - 1) !== ".") return receiverStart;
    const nextDot = before - 1;
    let preceding = nextDot;
    while (preceding > lowerBound && isWhitespace(source.charAt(preceding - 1))) preceding -= 1;
    if (preceding <= lowerBound || !isIdentPart(source.charAt(preceding - 1))) return receiverStart;
    cursor = nextDot;
  }
}

interface CallInfo {
  readonly expression: string;
  readonly receiverStart: number;
  readonly okStart: number;
  readonly openParen: number;
}

function findOkCall(source: string, dotIndex: number, lineBegin: number, scanLimit: number): CallInfo | undefined {
  const okStart = skipTrivia(source, dotIndex + 1, scanLimit);
  if (source.slice(okStart, okStart + 2) !== "ok") return undefined;
  const afterOk = okStart + 2;
  if (afterOk < scanLimit && isIdentPart(source.charAt(afterOk))) return undefined;
  const openParen = skipTrivia(source, afterOk, scanLimit);
  if (source.charAt(openParen) !== "(") return undefined;
  const end = skipBalanced(source, openParen, Math.min(source.length, lineBegin + MAX_SCAN));
  if (end < 0) return undefined;
  const receiverStart = parseChainReceiver(source, dotIndex, lineBegin);
  if (receiverStart === undefined) return undefined;
  return {
    expression: source.slice(receiverStart, end),
    receiverStart,
    okStart,
    openParen,
  };
}

export function assertionExpression(source: string, line: number, column: number): string | undefined {
  if (typeof source !== "string" || source.length === 0) return undefined;
  if (!Number.isInteger(line) || !Number.isInteger(column) || line < 1 || column < 1) return undefined;

  const lineBegin = lineStartOffset(source, line);
  if (lineBegin < 0) return undefined;
  let lineEnd = source.indexOf("\n", lineBegin);
  if (lineEnd < 0) lineEnd = source.length;
  if (lineEnd > lineBegin && source.charAt(lineEnd - 1) === "\r") lineEnd -= 1;
  const target = lineBegin + column - 1;
  if (target > lineEnd) return undefined;

  const scanLimit = Math.min(lineEnd, lineBegin + MAX_SCAN);
  const candidates: CallInfo[] = [];
  let i = lineBegin;
  while (i < scanLimit) {
    const ch = source.charAt(i);
    if (ch === '"' || ch === "'") {
      const next = skipString(source, i, scanLimit);
      if (next < 0) return undefined;
      i = next;
      continue;
    }
    if (ch === "`") {
      const next = skipTemplateLiteral(source, i, scanLimit);
      if (next < 0) return undefined;
      i = next;
      continue;
    }
    if (ch === "/" && source.charAt(i + 1) === "/") break;
    if (ch === "/" && source.charAt(i + 1) === "*") {
      const next = skipBlockComment(source, i, scanLimit);
      if (next < 0) return undefined;
      i = next;
      continue;
    }
    if (ch === ".") {
      const call = findOkCall(source, i, lineBegin, scanLimit);
      if (call !== undefined) {
        candidates.push(call);
        i = call.openParen + 1;
        continue;
      }
    }
    i += 1;
  }

  for (const call of candidates) {
    const hitReceiver = target >= call.receiverStart && target < call.okStart;
    const hitOkOrParen = target >= call.okStart && target <= call.openParen;
    if (hitReceiver || hitOkOrParen) return call.expression;
  }
  return undefined;
}
