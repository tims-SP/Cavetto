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

  const classify = (value: unknown): number => {
    if (typeof value !== "function") return 0;
    try {
      const s = source(value).trimStart();
      const async = asyncPrefix.test(s);
      let i = async ? skipTrivia(s, 5) : 0;
      if (async && s.startsWith("=>", i)) return 0;
      // async() {} is also a legal ordinary method named "async".
      if (async && s[i] === "(") return getPrototypeOf(value) === asyncProto ? 1 : 0;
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
