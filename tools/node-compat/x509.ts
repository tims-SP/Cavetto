// Spec: docs/specs/node-compat.md
// Parsing never grants trust. The TLS provider independently verifies every peer.
import {AsnParser, AsnSerializer} from "@peculiar/asn1-schema";
import {
  AuthorityKeyIdentifier,SubjectKeyIdentifier,KeyUsage,id_ce_authorityKeyIdentifier,id_ce_subjectKeyIdentifier,id_ce_keyUsage,id_pe_authorityInfoAccess,
  BasicConstraints, Certificate, ExtendedKeyUsage, SubjectAlternativeName,
  id_ce_basicConstraints, id_ce_extKeyUsage, id_ce_subjectAltName,
} from "@peculiar/asn1-x509";
import {checkName} from "./x509-names.ts";
import {accessLocations,legacyKey,legacyName} from "./x509-legacy.ts";
import type {Name} from "@peculiar/asn1-x509";
import {Buffer} from "node:buffer";
import type {KeyObject} from "node:crypto";

type Provider = Pick<typeof import("node:crypto"), "KeyObject" | "createHash" | "createPublicKey" | "verify">;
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

// Only sent intermediates are visible on the X509 view. The legacy detailed
// view separately includes an available trust anchor.
const issuers=new WeakMap<object,object>();
export function linkIssuer(leaf:object,issuer:object) { issuers.set(leaf,issuer); }

export function certificateClass(provider: Provider) {
  // A CA list is commonly compared several times. Reuse only immutable PEM
  // inputs and private parsed data. Never share KeyObjects or returned Buffers.
  const parsed = new Map<string,{raw:Buffer;cert:Certificate}>();
  class X509Certificate {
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
    get issuerCertificate() {return issuers.get(this);}
    get infoAccess() {return accessLocations(this.#extension(id_pe_authorityInfoAccess))?.text;}
    get validFromDate() { return new Date(this.#cert.tbsCertificate.validity.notBefore.getTime()); }
    get validToDate() { return new Date(this.#cert.tbsCertificate.validity.notAfter.getTime()); }
    get validFrom() { return displayTime(new Date(this.#cert.tbsCertificate.validity.notBefore.getTime())); }
    get validTo() { return displayTime(new Date(this.#cert.tbsCertificate.validity.notAfter.getTime())); }
    get signatureAlgorithmOid() { return this.#cert.signatureAlgorithm.algorithm; }
    get signatureAlgorithm() { return signatures.get(this.#cert.signatureAlgorithm.algorithm)?.[0]; }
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
    checkHost(name:string,options?:unknown) {
      return checkName("name",name,options,this.#cert.tbsCertificate.subject,this.#extension(id_ce_subjectAltName));
    }
    checkEmail(email:string,options?:unknown) {
      return checkName("email",email,options,this.#cert.tbsCertificate.subject,this.#extension(id_ce_subjectAltName));
    }
    checkIP(ip:string,options?:unknown) {
      return checkName("ip",ip,options,this.#cert.tbsCertificate.subject,this.#extension(id_ce_subjectAltName));
    }
    checkPrivateKey(key:KeyObject) {
      if(!(key instanceof provider.KeyObject)) throw Object.assign(new TypeError('The "pkey" argument must be an instance of KeyObject'),{code:"ERR_INVALID_ARG_TYPE"});
      if(key.type!=="private") throw Object.assign(new TypeError("Expected a private key"),{code:"ERR_INVALID_ARG_VALUE"});
      return this.publicKey.equals(provider.createPublicKey(key));
    }
    checkIssued(other:X509Certificate) {
      if(!other || typeof other!=="object" || !(#cert in other)) throw Object.assign(new TypeError("Expected an X509Certificate"),{code:"ERR_INVALID_ARG_TYPE"});
      // Compare issuer identifiers, without making a trust or signature claim.
      const issuer=this.#cert.tbsCertificate.issuer;
      if(!Buffer.from(AsnSerializer.serialize(issuer)).equals(Buffer.from(AsnSerializer.serialize(other.#cert.tbsCertificate.subject)))) return false;
      const usage=other.#extension(id_ce_keyUsage);
      if(usage && !AsnParser.parse(usage,KeyUsage).toJSON().includes("keyCertSign")) return false;
      const auth=this.#extension(id_ce_authorityKeyIdentifier);
      const subject=other.#extension(id_ce_subjectKeyIdentifier);
      const id=auth && AsnParser.parse(auth,AuthorityKeyIdentifier).keyIdentifier;
      if(id && subject && !Buffer.from(id.buffer).equals(Buffer.from(AsnParser.parse(subject,SubjectKeyIdentifier).buffer))) return false;
      return true;
    }
    verify(key: KeyObject) {
      const oid=this.#cert.signatureAlgorithm.algorithm;
      const signature = signatures.get(oid);
      const raw = this.#cert.tbsCertificateRaw;
      if (!signature || !raw) {
        throw Object.assign(new Error("Unsupported certificate signature"), {code: "ENOTSUP"});
      }
      if (oid !== this.#cert.tbsCertificate.signature.algorithm ||
          key.asymmetricKeyType !== signature[2]) return false;
      return provider.verify(signature[1], new Uint8Array(raw), key, new Uint8Array(this.#cert.signatureValue));
    }
    toLegacyObject() {
      const tbs=this.#cert.tbsCertificate;
      const {modulus,exponent,pubkey,bits,asn1Curve,nistCurve}=legacyKey(this.publicKey);
      return {
        subject:legacyName(tbs.subject,attributes),issuer:legacyName(tbs.issuer,attributes),
        subjectaltname:this.subjectAltName,infoAccess:accessLocations(this.#extension(id_pe_authorityInfoAccess))?.legacy,
        ca:this.ca,modulus,exponent,pubkey,bits,valid_from:this.validFrom,valid_to:this.validTo,
        fingerprint:this.fingerprint,fingerprint256:this.fingerprint256,fingerprint512:this.fingerprint512,
        ext_key_usage:this.keyUsage,serialNumber:this.serialNumber,raw:this.raw,asn1Curve,nistCurve,
      };
    }
    [Symbol.for("nodejs.util.inspect.custom")]() {
      const result:Record<string,unknown>={};
      for(const [name,getter] of inspected) result[name]=getter.call(this);
      return result;
    }
    #pem() {
      const body = this.#raw.toString("base64").match(/.{1,64}/g)?.join("\n");
      return `-----BEGIN CERTIFICATE-----\n${body}\n-----END CERTIFICATE-----\n`;
    }
    toString() { return this.#pem(); }
    toJSON() { return this.#pem(); }
  }
  const inspected=new Map<string,(this:X509Certificate)=>unknown>();
  for(const name of ["subject","subjectAltName","issuer","infoAccess","validFrom","validTo","validFromDate","validToDate","fingerprint","fingerprint256","fingerprint512","keyUsage","serialNumber","signatureAlgorithm","signatureAlgorithmOid"]) {
    const getter=Object.getOwnPropertyDescriptor(X509Certificate.prototype,name)?.get;
    if(getter) inspected.set(name,getter);
  }
  return X509Certificate;
}
