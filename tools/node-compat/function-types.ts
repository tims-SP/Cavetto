// Spec: docs/specs/node-compat.md
export function functionTypes() {
  const source = Function.prototype.call.bind(Function.prototype.toString) as (value: Function) => string;
  const getPrototypeOf = Object.getPrototypeOf;
  const asyncProto = getPrototypeOf(async () => {});

  const asyncPrefix = /^async(?![$_\u200c\u200d\p{ID_Continue}])/u;
  const functionPrefix = /^function(?![$_\u200c\u200d\p{ID_Continue}])/u;

  // Inspect only the prefix. Do not invoke a getter, a proxy trap, or the function.
  function skipTrivia(s: string, i: number): number {
    for (;;) {
      while (i < s.length && /\s/u.test(s.charAt(i))) i++;
      if (s.startsWith("/*", i)) {
        const end = s.indexOf("*/", i + 2);
        if (end < 0) return s.length;
        i = end + 2;
      } else if (s.startsWith("//", i)) {
        while (i < s.length && !/[\r\n\u2028\u2029]/u.test(s.charAt(i))) i++;
      } else return i;
    }
  }

  // Distinguish async (...) => ... from an ordinary method called async.
  // Their prototypes can be changed independently of their function kind.
  function arrowAfterParameters(s: string, open: number): boolean | undefined {
    let depth = 1;
    let i = open + 1;
    while (i < s.length) {
      i = skipTrivia(s, i);
      const ch = s[i++];
      if (ch === "(") depth++;
      if (ch === ")" && --depth === 0) return s.startsWith("=>", skipTrivia(s, i));
      if (ch === "'" || ch === '"' || ch === "`") {
        while (i < s.length) {
          const part = s[i++];
          if (part === ch) break;
          if (ch === "`" && part === "$" && s[i] === "{") return undefined;
          if (part === "\\") i++;
        }
      }
      // A slash may start a regexp or division. Template substitutions
      // can contain either. Keep the prototype fallback for those cases.
      if (ch === "/") return undefined;
    }
    return undefined;
  }

  const classify = (value: unknown): number => {
    if (typeof value !== "function") return 0;
    try {
      const s = source(value).trimStart();
      const async = asyncPrefix.test(s);
      let i = async ? skipTrivia(s, 5) : 0;
      if (async && s.startsWith("=>", i)) return 0;
      if (async && s[i] === "(") {
        const arrow = arrowAfterParameters(s, i) ?? (getPrototypeOf(value) === asyncProto);
        return arrow ? 1 : 0;
      }
      if (functionPrefix.test(s.slice(i))) i = skipTrivia(s, i + 8);
      return (async ? 1 : 0) | (s[i] === "*" ? 2 : 0);
    } catch {
      return 0;
    }
  };

  return {
    isAsyncFunction: (value: unknown): boolean => (classify(value) & 1) !== 0,
    isGeneratorFunction: (value: unknown): boolean => (classify(value) & 2) !== 0,
  };
}
