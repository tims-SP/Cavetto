// Spec: docs/specs/node-compat.md. Pure address helpers confer no DNS/TCP grants.
type Family = "ipv4" | "ipv6";
type Options = {address?: string, family?: string, port?: number, flowlabel?: number};
type Parsed = {family: Family, bits: bigint, address: string};

function invalid(message: string, code = "ERR_INVALID_ADDRESS") {
  return Object.assign(TypeError(message), {code});
}

export function isIPv4(value: unknown): value is string {
  if (typeof value !== "string" || value.length > 15) return false;
  const groups = value.split(".");
  return groups.length === 4 && groups.every(g => /^(?:0|[1-9]\d{0,2})$/.test(g) && Number(g) < 256);
}

function ipv6Groups(value: unknown): number[] | undefined {
  if (typeof value !== "string" || !value.includes(":")) return;
  const zone = value.indexOf("%");
  if (zone !== -1 && !/^[0-9a-zA-Z.:-]+$/.test(value.slice(zone + 1))) return;
  let text = zone < 0 ? value : value.slice(0, zone);
  if (text.length > 45) return;
  if (text.includes(".")) {
    const start = text.lastIndexOf(":") + 1;
    const tail = text.slice(start);
    if (!isIPv4(tail)) return;
    const hex = tail.split(".").map(n => Number(n).toString(16).padStart(2, "0")).join("");
    text = text.slice(0, start) + hex.slice(0, 4) + ":" + hex.slice(4);
  }
  const halves = text.split("::");
  if (halves.length > 2) return;
  const left = halves[0] ? halves[0].split(":") : [];
  const right = halves[1] ? halves[1].split(":") : [];
  const missing = 8 - left.length - right.length;
  if (halves.length === 1 ? missing !== 0 : missing <= 0) return;
  const groups = [...left, ...Array<string>(missing).fill("0"), ...right];
  if (groups.some(group => !/^[\da-f]{1,4}$/i.test(group))) return;
  return groups.map(group => parseInt(group, 16));
}

export function isIPv6(value: unknown) { return ipv6Groups(value) !== undefined; }
export function isIP(value: unknown) { return isIPv4(value) ? 4 : isIPv6(value) ? 6 : 0; }

function format(groups: number[], bits: bigint) {
  const prefix = bits >> 32n;
  if (prefix === 65535n || (prefix === 0n && bits > 65535n)) {
    const suffix = [24n, 16n, 8n, 0n].map(n => Number(bits >> n & 255n)).join(".");
    return (prefix ? "::ffff:" : "::") + suffix;
  }
  const strings = groups.map(n => n.toString(16));
  let start = -1, best = 1;
  for (let i = 0; i < groups.length;) {
    if (groups[i] !== 0) { i++; continue; }
    const begin = i;
    while (groups[i] === 0) i++;
    if (i - begin > best) { start = begin; best = i - begin; }
  }
  return start < 0 ? strings.join(":") :
    strings.slice(0, start).join(":") + "::" + strings.slice(start + best).join(":");
}

function parse(value: string, type = "ipv4"): Parsed {
  const family = type.toLowerCase();
  if (family === "ipv4" && isIPv4(value)) {
    const bits = value.split(".").reduce((n, g) => n * 256n + BigInt(g), 0xffffn);
    return {family, bits, address: value};
  }
  const groups = ipv6Groups(value);
  if (family !== "ipv6" || !groups) throw invalid("invalid IP address");
  const bits = groups.reduce((n, g) => n * 65536n + BigInt(g), 0n);
  return {family, bits, address: format(groups, bits)};
}

export class SocketAddress {
  readonly address: string;
  readonly family: Family;
  readonly port: number;
  readonly flowlabel: number;
  constructor(options: Options = {}) {
    const type = options.family?.toLowerCase() ?? "ipv4";
    const ip = parse(options.address ?? (type === "ipv4" ? "127.0.0.1" : "::"), type);
    this.address = ip.address;
    this.family = ip.family;
    this.port = Number(options.port ?? 0);
    if (!Number.isInteger(this.port) || this.port < 0 || this.port > 65535) throw invalid("invalid port", "ERR_SOCKET_BAD_PORT");
    const label = options.flowlabel ?? 0;
    if (!Number.isInteger(label) || label < 0 || label > 0xfffff) throw invalid("invalid flowlabel", "ERR_OUT_OF_RANGE");
    this.flowlabel = type === "ipv4" ? 0 : label;
    Object.freeze(this);
  }
  static isSocketAddress(value: unknown) { return value instanceof SocketAddress; }
  static parse(input: string) {
    if (typeof input !== "string") throw invalid("expected a string", "ERR_INVALID_ARG_TYPE");
    try {
      const url = new URL("http://" + input);
      const address = url.hostname.replace(/^\[|\]$/g, "");
      return new SocketAddress({address, port: Number(url.port), family: address.includes(":") ? "ipv6" : "ipv4"});
    } catch { return undefined; }
  }
}

function address(value: string | SocketAddress, type: string) {
  return value instanceof SocketAddress ? parse(value.address, value.family) : parse(value, type);
}

export class BlockList {
  readonly #ranges: {low: bigint, high: bigint, rule: string}[] = [];
  static isBlockList(value: unknown) { return value instanceof BlockList; }
  get rules() { return this.#ranges.map(v => v.rule); }
  addAddress(value: string | SocketAddress, type = "ipv4") {
    const ip = address(value, type);
    this.#ranges.push({low: ip.bits, high: ip.bits, rule: "Address: IPv" + ip.family.slice(-1) + " " + ip.address});
  }
  addRange(start: string | SocketAddress, end: string | SocketAddress, type = "ipv4") {
    const a = address(start, type), b = address(end, type);
    if (a.family !== b.family || a.bits > b.bits) throw invalid("invalid range", "ERR_INVALID_ARG_VALUE");
    const rule = "Range: IPv" + a.family.slice(-1) + " " + a.address + "-" + b.address;
    this.#ranges.push({low: a.bits, high: b.bits, rule});
  }
  addSubnet(value: string | SocketAddress, prefix: number, type = "ipv4") {
    const ip = address(value, type);
    const width = ip.family === "ipv4" ? 32 : 128;
    if (!Number.isInteger(prefix) || prefix < 0 || prefix > width) throw invalid("invalid prefix", "ERR_OUT_OF_RANGE");
    const mask = (1n << BigInt(width - prefix)) - 1n;
    const rule = "Subnet: IPv" + ip.family.slice(-1) + " " + ip.address + "/" + prefix;
    this.#ranges.push({low: ip.bits & ~mask, high: ip.bits | mask, rule});
  }
  check(value: string | SocketAddress, type = "ipv4") {
    if (typeof value === "string" && isIP(value) !== (type.toLowerCase() === "ipv4" ? 4 : 6)) return false;
    const {bits} = address(value, type);
    return this.#ranges.some(range => bits >= range.low && bits <= range.high);
  }
}
