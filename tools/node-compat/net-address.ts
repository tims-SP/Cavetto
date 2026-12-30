// Spec: docs/specs/node-compat.md. Pure address helpers confer no DNS/TCP grants.
import {received} from "./argument-errors.ts";

type Family = "ipv4" | "ipv6";
type Options = {address?: string, family?: string, port?: number, flowlabel?: number};
type Parsed = {family: Family, bits: bigint, address: string};

function invalid(message: string, code = "ERR_INVALID_ADDRESS") {
  const ErrorType = code === "ERR_INVALID_ADDRESS" ? Error :
    code === "ERR_OUT_OF_RANGE" || code === "ERR_SOCKET_BAD_PORT" ? RangeError : TypeError;
  const error = Object.assign(new ErrorType(message),{code});
  Object.defineProperty(error,"toString",{value() {return this.name+" ["+this.code+"]: "+this.message;},configurable:true,writable:true});
  return error;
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
  if (family !== "ipv6" || !groups) throw invalid("Invalid socket address");
  const bits = groups.reduce((n, g) => n * 65536n + BigInt(g), 0n);
  return {family, bits, address: format(groups, bits)};
}

function expectString(value:unknown,name:string):asserts value is string {
  if (typeof value !== "string")
    throw invalid('The "'+name+'" argument must be of type string. Received '+received(value),"ERR_INVALID_ARG_TYPE");
}
function expectArray(value:unknown,name:string) {
  if (!Array.isArray(value))
    throw invalid('The "'+name+'" argument must be an instance of Array. Received '+received(value),"ERR_INVALID_ARG_TYPE");
}
function familyOf(value:string) {
  const family = typeof value === "string" && value.toLowerCase();
  if (family !== "ipv4" && family !== "ipv6") throw invalid("Invalid address family","ERR_INVALID_ARG_VALUE");
  return family;
}
function integer(value:number, key:string, max:number) {
  if (typeof value !== "number") throw invalid('The "'+key+'" argument must be of type number. Received '+received(value),"ERR_INVALID_ARG_TYPE");
  if (!Number.isInteger(value) || value < 0 || value > max)
    throw invalid('The value of "'+key+'" is out of range. It must be '+(Number.isInteger(value) ? '>= 0 && <= '+max : 'an integer')+'. Received '+value,"ERR_OUT_OF_RANGE");
}

const inspect = Symbol.for("nodejs.util.inspect.custom");
type Inspect = (value:unknown,options:object)=>string;
let socketIP: (value:unknown) => Parsed | undefined;
export let cloneSocketAddress: (value: object) => SocketAddress | undefined;
export class SocketAddress {
  readonly #ip: Parsed;
  readonly #port:number;
  readonly #label:number;
  static {
    // Match by the same immutable address that backs the local clone,
    // independent of a subclass or own address/family accessors.
    socketIP = value => value !== null && typeof value === "object" && #ip in value ? value.#ip : undefined;
    // A local copy must neither call a shadowed toJSON nor consult public getters.
    cloneSocketAddress = value => #ip in value ? new SocketAddress({
      address: value.#ip.address, family: value.#ip.family, port: value.#port, flowlabel: value.#label,
    }) : undefined;
  }
  constructor(options: Options = {}) {
    if (!options || typeof options !== "object" || Array.isArray(options)) throw invalid("Invalid options","ERR_INVALID_ARG_TYPE");
    const {family="ipv4",port=0,flowlabel=0} = options;
    const type = familyOf(family);
    const {address = type === "ipv4" ? "127.0.0.1" : "::"} = options;
    expectString(address,"options.address");
    if (typeof port !== "number" && (typeof port !== "string" || !String(port).trim()))
      throw invalid("options.port should be >= 0 and < 65536. Received "+received(port)+".","ERR_SOCKET_BAD_PORT");
    const num = Number(port);
    if (!Number.isInteger(num) || num < 0 || num > 65535) throw invalid("options.port should be >= 0 and < 65536. Received "+received(port)+".","ERR_SOCKET_BAD_PORT");
    integer(flowlabel,"options.flowlabel",type === "ipv4" ? 0x7fffffff : 0xfffff);
    this.#ip = parse(address,type);
    this.#port = num + 0;
    this.#label = type === "ipv4" ? 0 : flowlabel + 0;
  }
  get address() { return this.#ip.address; }
  get family() { return this.#ip.family; }
  get port() { return this.#port; }
  get flowlabel() { return this.#label; }
  static isSocketAddress(value: unknown):value is SocketAddress {
    return socketIP(value) !== undefined;
  }
  static parse(input: string) {
    expectString(input,"input");
    try {
      const url = new URL("http://" + input);
      const address = url.hostname.replace(/^\[|\]$/g, "");
      return new SocketAddress({address, port: Number(url.port), family: address.includes(":") ? "ipv6" : "ipv4"});
    } catch { return undefined; }
  }
  toJSON() {
    return {address:this.address,port:this.port,family:this.family,flowlabel:this.flowlabel};
  }
  [inspect](depth:number,options:object,render:Inspect) {
    return depth < 0 ? "[SocketAddress]" : "SocketAddress "+render(this.toJSON(),options);
  }
}

type Input = string | SocketAddress;
type Rule = {low:bigint,high:bigint,rule:string};
function address(value:Input,type:string,key="address") {
  const ip = socketIP(value);
  if (ip) return ip;
  expectString(value,key);
  expectString(type,"family");
  return parse(value,familyOf(type));
}
function cidr(value:string) {
  expectString(value,"cidr");
  const i = value.lastIndexOf("/");
  const network = value.slice(0,i), suffix = value.slice(i+1);
  const prefix = parseInt(suffix,10);
  if (i < 0 || Number.isNaN(prefix) || String(prefix) !== suffix) throw invalid("Invalid CIDR","ERR_INVALID_ARG_VALUE");
  return [network,prefix,network.includes(":") ? "ipv6" : "ipv4"] as const;
}
function label(ip:Parsed) {
  return "IPv"+ip.family.slice(-1)+" "+ip.address;
}
function subnetRule(value:Input,prefix:number,type:string) {
  const ip = address(value,type,"network");
  const width = ip.family === "ipv4" ? 32 : 128;
  integer(prefix,"prefix",width);
  const mask = (1n << BigInt(width - prefix)) - 1n;
  return {low:ip.bits & ~mask,high:ip.bits | mask,rule:"Subnet: "+label(ip)+"/"+prefix};
}
// Two address families are comparable only if the IPv6 operand is mapped.
function comparable(a:Parsed,b:Parsed) {
  return a.family === b.family || (a.family === "ipv6" ? a.bits : b.bits) >> 32n === 0xffffn;
}
function rangeRule(start:Input,end:Input,type:string) {
  const a = address(start,type,"start"), b = address(end,type,"end");
  return {a,b,low:a.bits,high:b.bits,rule:"Range: "+label(a)+"-"+b.address};
}
function remove(rules:Rule[],rule:Rule) {
  const pos = rules.findIndex(r=>r.rule===rule.rule);
  if (pos >= 0) rules.splice(pos,1);
}

// A local clone has a distinct wrapper around the same mutable rule set.
// IPv4 is represented by its IPv4-mapped IPv6 bits for cross-family checks.
export let cloneBlockList: (value: object) => BlockList | undefined;
export class BlockList {
  static readonly PRIVATE_RANGES = Object.freeze(["10.0.0.0/8","172.16.0.0/12","192.168.0.0/16","127.0.0.0/8",
    "::1/128","169.254.0.0/16","fe80::/10","fc00::/7"]);
  #state = {addresses:new Map<bigint,string>(),subnets:[] as Rule[],ranges:[] as ReturnType<typeof rangeRule>[]};
  static isBlockList(value:unknown):value is BlockList {
    return !!value && typeof value === "object" && #state in value;
  }
  static {
    cloneBlockList = list => {
      if (!(#state in list)) return;
      const copy = new BlockList();
      copy.#state = list.#state;
      return copy;
    };
  }
  get size() {
    const {addresses,subnets,ranges} = this.#state;
    return addresses.size+subnets.length+ranges.length;
  }
  get rules() {
    const {addresses,subnets,ranges} = this.#state;
    return [...Array.from(addresses.values()).reverse(),...subnets.map(r=>r.rule).reverse(),...ranges.map(r=>r.rule).reverse()];
  }
  addAddress(value:Input,type="ipv4") {
    const ip = address(value,type);
    this.#state.addresses.set(ip.bits,"Address: "+label(ip));
  }
  addAddresses(values:readonly Input[],type="ipv4") {
    expectArray(values,"addresses");
    expectString(type,"family");
    const parsed = Array.from(values,(value,i)=>address(value,type,"addresses["+i+"]"));
    for (const ip of parsed) this.#state.addresses.set(ip.bits,"Address: "+label(ip));
  }
  addRange(start:Input,end:Input,type="ipv4") {
    const entry = rangeRule(start,end,type);
    if (comparable(entry.a,entry.b) && entry.low > entry.high) throw invalid("Start must come before end","ERR_INVALID_ARG_VALUE");
    this.#state.ranges.push(entry);
  }
  addSubnet(value:Input,prefix:number,type="ipv4") {
    this.#state.subnets.push(subnetRule(value,prefix,type));
  }
  addCIDR(value:string) { this.addSubnet(...cidr(value)); }
  addCIDRs(values:readonly string[]) {
    expectArray(values,"cidrs");
    for (const entry of Array.from(values,cidr)) this.addSubnet(...entry);
  }
  removeAddress(value:Input,type="ipv4") { this.#state.addresses.delete(address(value,type).bits); }
  removeRange(start:Input,end:Input,type="ipv4") { remove(this.#state.ranges,rangeRule(start,end,type)); }
  removeSubnet(value:Input,prefix:number,type="ipv4") { remove(this.#state.subnets,subnetRule(value,prefix,type)); }
  removeCIDR(value:string) { this.removeSubnet(...cidr(value)); }
  check(value:Input,type="ipv4") {
    let ip = socketIP(value);
    if (!ip) {
      expectString(value,"address");
      expectString(type,"family");
      const family = type.toLowerCase() === "ipv4" ? "ipv4" : "ipv6";
      if (family === "ipv6" && value.indexOf("%") > 39) return false;
      if (isIP(value) !== (family === "ipv4" ? 4 : 6)) return false;
      ip = parse(value,family);
    }
    const matches = (r:Rule)=>ip.bits >= r.low && ip.bits <= r.high;
    const {addresses,subnets,ranges} = this.#state;
    return addresses.has(ip.bits) || subnets.some(matches) ||
      ranges.some(r=>matches(r) && comparable(r.a,ip) && comparable(ip,r.b));
  }
  clear() {
    this.#state.addresses.clear();
    this.#state.ranges.length = this.#state.subnets.length = 0;
  }
  toJSON() { return this.rules; }
  fromJSON(input:string | string[]) {
    const entries:unknown = typeof input === "string" ? JSON.parse(input) : input;
    if (!Array.isArray(entries) || !entries.every(v=>typeof v === "string"))
      throw invalid("Expected serialized rules or an array of strings","ERR_INVALID_ARG_TYPE");
    for (const rule of entries as string[]) {
      const m = /^(Address|Subnet|Range): (IPv[46]) ([0-9a-f:.]+)(?:\/(\d+)|-([0-9a-f:.]+))?$/i.exec(rule);
      if (!m) continue;
      const [,kind,type,first,prefix,end] = m;
      if (kind === "Address" && !end && !prefix) this.addAddress(first!,type);
      if (kind === "Subnet" && prefix) this.addSubnet(first!,Number(prefix),type);
      if (kind === "Range" && end) this.addRange(first!,end,type);
    }
  }
  [inspect](depth:number,options:object,render:Inspect) {
    return depth < 0 ? "[BlockList]" : "BlockList "+render({rules:this.rules},options);
  }
}
for (const [name,ctor] of Object.entries({SocketAddress,BlockList})) Object.defineProperty(ctor,"name",{value:name});
