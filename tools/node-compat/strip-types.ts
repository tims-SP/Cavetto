// Spec: docs/specs/node-compat.md
import {inspect} from "node:util";
import {rpc} from "./bridge.cjs";
import {invalidType, moduleError} from "./module-errors.ts";

export function stripTypeScriptTypes(
  code: string,
  options: {mode?: string; sourceMap?: boolean; sourceUrl?: string} = Object.create(null),
): string {
  if (typeof code !== "string") throw invalidType("code", "string", code);
  if (typeof options !== "object" || options === null || Array.isArray(options))
    throw invalidType("options", "object", options);
  const {sourceMap = false, sourceUrl = "", mode = "strip"} = options;
  if (mode !== "strip" && mode !== "transform")
    throw moduleError(
      "ERR_INVALID_ARG_VALUE",
      "The property 'options.mode' must be one of: 'strip', 'transform'. Received " + inspect(mode),
    );
  if (typeof sourceMap !== "boolean") throw invalidType("options.sourceMap", "boolean", sourceMap);
  if (typeof sourceUrl !== "string") throw invalidType("options.sourceUrl", "string", sourceUrl);
  if (mode === "strip" && sourceMap)
    throw moduleError(
      "ERR_INVALID_ARG_VALUE",
      "The property 'options.sourceMap' must be one of: false, undefined. Received true",
    );
  const response = rpc("strip_types", code, mode === "transform", sourceMap) as
    | {code: string; map: string | null}
    | {error: string; message: string};
  if ("error" in response)
    throw Object.assign(new SyntaxError(response.message), {code: response.error});
  if (sourceMap && response.map) {
    const map = JSON.parse(response.map) as {mappings: string; names: string[]; sources: string[]};
    const obj = {version: 3, sources: map.sources.map(() => sourceUrl), names: map.names, mappings: map.mappings};
    return (
      response.code +
      "\n\n//# sourceMappingURL=data:application/json;base64," +
      Buffer.from(JSON.stringify(obj)).toString("base64")
    );
  }
  if (sourceUrl) return response.code + "\n\n//# sourceURL=" + sourceUrl;
  return response.code;
}
