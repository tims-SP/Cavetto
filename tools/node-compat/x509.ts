// Spec: docs/specs/node-compat.md
// Parsing never grants trust. The TLS provider independently verifies every peer.
import {AsnParser, AsnSerializer} from "@peculiar/asn1-schema";
import {
  BasicConstraints, Certificate, ExtendedKeyUsage, SubjectAlternativeName,
  id_ce_basicConstraints, id_ce_extKeyUsage, id_ce_subjectAltName,
} from "@peculiar/asn1-x509";
import type {Name} from "@peculiar/asn1-x509";
import {Buffer} from "node:buffer";
import type {KeyObject} from "node:crypto";

type Provider = Pick<typeof import("node:crypto"), "createHash" | "createPublicKey" | "verify">;
const attributes = new Map([
  ["2.5.4.3", "CN"], ["2.5.4.5", "serialNumber"], ["2.5.4.6", "C"],
  ["2.5.4.7", "L"], ["2.5.4.8", "ST"], ["2.5.4.10", "O"], ["2.5.4.11", "OU"],
  ["1.2.840.113549.1.9.1", "emailAddress"],
]);
const signatures = new Map<string, [string, string | null, string]>([
  ["1.2.840.113549.1.1.11", ["sha256WithRSAEncryption", "sha256", "rsa"]],
  ["1.2.840.113549.1.1.12", ["sha384WithRSAEncryption", "sha384", "rsa"]],
  ["1.2.840.113549.1.1.13", ["sha512WithRSAEncryption", "sha512", "rsa"]],
  ["1.2.840.10045.4.3.2", ["ecdsa-with-SHA256", "sha256", "ec"]],
  ["1.2.840.10045.4.3.3", ["ecdsa-with-SHA384", "sha384", "ec"]],
  ["1.3.101.112", ["ED25519", null, "ed25519"]],
]);

function nameOf(name: Name) {
  return Array.from(name, set => Array.from(set, item => {
    const value = item.value.toString().replace(/[\r\n]/g, c => c === "\n" ? "\\0A" : "\\0D");
    return (attributes.get(item.type) ?? item.type) + "=" + value;
  }).join(" + ")).join("\n");
}
function displayTime(date: Date) {
  const month = date.toUTCString().slice(8, 11);
  return `${month} ${String(date.getUTCDate()).padStart(2)} ${date.toISOString().slice(11, 19)} ${date.getUTCFullYear()} GMT`;
}
function safeValue(text: string) {
  return /[^ -~]|[",\\]/.test(text) ? JSON.stringify(text).replaceAll(",", "\\u002c") : text;
}

type Input = string | ArrayBuffer | ArrayBufferView;
function decode(input: Input) {
  const bytes = typeof input === "string" ? Buffer.from(input) :
    input instanceof ArrayBuffer ? Buffer.from(input) :
    Buffer.from(input.buffer, input.byteOffset, input.byteLength);
  if (bytes.length > 1024 * 1024) throw new RangeError("Certificate exceeds 1 MiB");
  if (bytes[0] === 0x30) return Buffer.from(bytes);
  const match = /-----BEGIN CERTIFICATE-----([A-Za-z0-9+/=\s]+)-----END CERTIFICATE-----/.exec(bytes.toString());
  if (!match?.[1]) throw new Error("Invalid PEM certificate");
  return Buffer.from(match[1], "base64");
}

export function certificateClass(provider: Provider) {
  // A CA list is commonly compared several times. Reuse only immutable PEM
  // inputs and private parsed data. Never share KeyObjects or returned Buffers.
  const parsed = new Map<string,{raw:Buffer;cert:Certificate}>();
  return class X509Certificate {
    readonly #raw: Buffer;
    readonly #cert: Certificate;
    #key: KeyObject | undefined;
    constructor(input: Input) {
      const cached = typeof input === "string" ? parsed.get(input) : undefined;
      if (cached) {
        this.#raw = cached.raw;
        this.#cert = cached.cert;
        return;
      }
      this.#raw = decode(input);
      this.#cert = AsnParser.parse(this.#raw, Certificate);
      if (!Buffer.from(AsnSerializer.serialize(this.#cert)).equals(this.#raw)) {
        throw new Error("Invalid certificate encoding");
      }
      if (typeof input === "string" && input.length <= 4096) {
        if (parsed.size >= 192) {
          const first = parsed.keys().next();
          if (!first.done) parsed.delete(first.value);
        }
        parsed.set(input,{raw:this.#raw,cert:this.#cert});
      }
    }

    get raw() { return Buffer.from(this.#raw); }
    get serialNumber() {
      const hex = Buffer.from(this.#cert.tbsCertificate.serialNumber).toString("hex");
      return hex.replace(/^(?:00)+(?=..)/, "").toUpperCase();
    }
    get subject() { return nameOf(this.#cert.tbsCertificate.subject); }
    get issuer() { return nameOf(this.#cert.tbsCertificate.issuer); }
    get validFromDate() { return new Date(this.#cert.tbsCertificate.validity.notBefore.getTime()); }
    get validToDate() { return new Date(this.#cert.tbsCertificate.validity.notAfter.getTime()); }
    get validFrom() { return displayTime(this.validFromDate); }
    get validTo() { return displayTime(this.validToDate); }
    get signatureAlgorithmOid() { return this.#cert.signatureAlgorithm.algorithm; }
    get signatureAlgorithm() { return signatures.get(this.signatureAlgorithmOid)?.[0]; }
    #extension(id: string) {
      return this.#cert.tbsCertificate.extensions?.find(item => item.extnID === id)?.extnValue;
    }
    get keyUsage() {
      const extension = this.#extension(id_ce_extKeyUsage);
      return extension ? Array.from(AsnParser.parse(extension, ExtendedKeyUsage)) : undefined;
    }
    get ca() {
      const extension = this.#extension(id_ce_basicConstraints);
      return !!extension && AsnParser.parse(extension, BasicConstraints).cA;
    }
    get subjectAltName() {
      const extension = this.#extension(id_ce_subjectAltName);
      if (!extension) return undefined;
      const entries = AsnParser.parse(extension, SubjectAlternativeName);
      return Array.from(entries, entry => {
        if (entry.dNSName) return "DNS:" + safeValue(entry.dNSName);
        if (entry.iPAddress) return "IP Address:" + entry.iPAddress;
        if (entry.rfc822Name) return "email:" + safeValue(entry.rfc822Name);
        if (entry.uniformResourceIdentifier) return "URI:" + safeValue(entry.uniformResourceIdentifier);
        return "<unsupported>";
      }).join(", ");
    }
    #digest(name: string) {
      const digest = provider.createHash(name).update(this.#raw).digest("hex");
      return digest.toUpperCase().match(/../g)?.join(":");
    }
    get fingerprint() { return this.#digest("sha1"); }
    get fingerprint256() { return this.#digest("sha256"); }
    get fingerprint512() { return this.#digest("sha512"); }
    get publicKey() {
      if (!this.#key) {
        const key = Buffer.from(AsnSerializer.serialize(this.#cert.tbsCertificate.subjectPublicKeyInfo));
        this.#key = provider.createPublicKey({format: "der", type: "spki", key});
      }
      return this.#key;
    }
    verify(key: KeyObject) {
      const signature = signatures.get(this.signatureAlgorithmOid);
      const raw = this.#cert.tbsCertificateRaw;
      if (!signature || !raw) {
        throw Object.assign(new Error("Unsupported certificate signature"), {code: "ENOTSUP"});
      }
      if (this.signatureAlgorithmOid !== this.#cert.tbsCertificate.signature.algorithm ||
          key.asymmetricKeyType !== signature[2]) return false;
      return provider.verify(signature[1], new Uint8Array(raw), key, new Uint8Array(this.#cert.signatureValue));
    }
    toString() {
      const body = this.#raw.toString("base64").match(/.{1,64}/g)?.join("\n");
      return `-----BEGIN CERTIFICATE-----\n${body}\n-----END CERTIFICATE-----\n`;
    }
    toJSON() { return this.toString(); }
  };
}
