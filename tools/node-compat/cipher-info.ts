// Spec: docs/specs/node-compat.md
// Node 24 public cipher identifiers for the algorithms supported by node_cipher.rs.
// GCM has a bounded set of provider nonce sizes. ChaCha20 uses a 12-byte nonce.
const rustExtensions = Boolean((globalThis.process?.features as {rustCryptoExtensions?: boolean} | undefined)?.rustCryptoExtensions);
export function gcmNonceSize(length: number) {
  return (length >= 1 && length <= (rustExtensions ? 256 : 16)) || [24, 32, 48, 64, 96, 128].includes(length);
}
type Cipher = {
  mode: "ecb" | "wrap" | "cbc" | "ctr" | "gcm" | "xts" | "stream" | "ccm" | "ocb";
  name: string;
  nid: number;
  blockSize?: number;
  ivLength?: number;
  keyLength: number;
};
type Options = {ivLength?: number; keyLength?: number};
const ciphers = new Map<string, Cipher>();
for (const [bits, cbc, ctr, gcm] of [
  [128, 419, 904, 895],
  [192, 423, 905, 898],
  [256, 427, 906, 901],
] as const) {
  const keyLength = bits / 8;
  const prefix = "aes-" + bits;
  ciphers.set(prefix + "-cbc", {
    mode: "cbc", name: prefix + "-cbc", nid: cbc, blockSize: 16, ivLength: 16, keyLength,
  });
  ciphers.set(prefix + "-ctr", {
    mode: "ctr", name: prefix + "-ctr", nid: ctr, blockSize: 1, ivLength: 16, keyLength,
  });
  if (bits !== 192) {
    ciphers.set(prefix + "-xts", {
      mode: "xts", name: prefix + "-xts", nid: bits === 128 ? 913 : 914,
      blockSize: 1, ivLength: 16, keyLength: keyLength * 2,
    });
  }
  if (gcm !== undefined) {
    ciphers.set(prefix + "-gcm", {
      mode: "gcm", name: "id-aes" + bits + "-gcm", nid: gcm, blockSize: 1, ivLength: 12, keyLength,
    });
  }
}
ciphers.set("chacha20-poly1305", {
  mode: "stream", name: "chacha20-poly1305", nid: 1018, ivLength: 12, keyLength: 32,
});
if (rustExtensions) {
  ciphers.set("des-ede3-cbc", {mode:"cbc", name:"des-ede3-cbc", nid:44, blockSize:8, ivLength:8, keyLength:24});
  for (const [bits, ecb, wrap] of [[128,418,788],[192,422,789],[256,426,790]] as const) {
    const name = "aes-" + bits + "-ecb";
    const kw = "id-aes" + bits + "-wrap";
    ciphers.set(name, {name, mode:"ecb", nid:ecb, blockSize:16, keyLength:bits/8});
    ciphers.set(kw, {name:kw, mode:"wrap", nid:wrap, blockSize:8, ivLength:8, keyLength:bits/8});
  }
}
export const cipherNames = Object.freeze(Array.from(ciphers.keys()));

// Parameter discovery is independent of the streaming cipher provider.
// Keep getCiphers() limited to constructible transforms.
const parameters = new Map(ciphers);
for (const [bits, ccm, ocb] of [[128,896,958],[192,899,959],[256,902,960]] as const) {
  const keyLength = bits / 8;
  parameters.set(`aes-${bits}-ccm`, {
    mode:"ccm", name:`id-aes${bits}-ccm`, nid:ccm, blockSize:1, ivLength:12, keyLength,
  });
  parameters.set(`aes-${bits}-ocb`, {
    mode:"ocb", name:`aes-${bits}-ocb`, nid:ocb, blockSize:16, ivLength:12, keyLength,
  });
}

function invalid(parameter: string) {
  return Object.assign(new TypeError("Invalid " + parameter), {code: "ERR_INVALID_ARG_TYPE"});
}
function int32(value: number, name: string) {
  if (typeof value !== "number") throw invalid(name);
  if (!Number.isInteger(value) || value < -2147483648 || value > 2147483647) {
    throw Object.assign(new RangeError(name + " must be an int32"), {code: "ERR_OUT_OF_RANGE"});
  }
}

export function getCipherInfo(nameOrNid: string | number, options: Options = {}): Cipher | undefined {
  if (typeof nameOrNid !== "string") int32(nameOrNid, "nameOrNid");
  if (!options || typeof options !== "object" || Array.isArray(options)) throw invalid("options");
  const {keyLength, ivLength} = options;
  if (keyLength !== undefined) int32(keyLength, "keyLength");
  if (ivLength !== undefined) int32(ivLength, "ivLength");
  const key = typeof nameOrNid === "string" ? nameOrNid.toLowerCase().replace(/^aes(128|192|256)$/, "aes-$1-cbc") : nameOrNid;
  for (const [algorithm, info] of parameters) {
    if (key !== algorithm && key !== info.name && key !== info.nid) continue;
    if (keyLength !== undefined && keyLength !== info.keyLength) return undefined;
    if (ivLength !== undefined && ivLength !== info.ivLength) {
      const valid = info.mode === "gcm" ? gcmNonceSize(ivLength)
        : info.mode === "ccm" ? ivLength >= 7 && ivLength <= 13
        : info.mode === "ocb" && ivLength >= 1 && ivLength <= 15;
      if (!valid) return undefined;
      return {...info, ivLength};
    }
    return {...info};
  }
  return undefined;
}
