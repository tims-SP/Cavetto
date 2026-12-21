// @ts-check
// Spec: docs/specs/node-compat.md
/** @param {string[]} args */
export function nodeOptions(args) {
  const options = args.filter(arg => arg === "--node-compat" || arg.startsWith("--node-compat="));
  const targets = options[0]?.includes("=") ? options[0].slice(14).split(",") : null;
  if (options.length > 1 || (targets && (new Set(targets).size !== targets.length
      || targets.some(name => !/^[a-zA-Z0-9_-]+$/.test(name))))) {
    throw Error("Invalid Node application selection");
  }
  return { options, targets: targets && new Set(targets) };
}
