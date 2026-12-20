// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import {AsnParser} from "@peculiar/asn1-schema";
import {AuthorityInfoAccessSyntax,id_ad_ocsp,id_ad_caIssuers} from "@peculiar/asn1-x509";
import type {Name} from "@peculiar/asn1-x509";
import type {KeyObject} from "node:crypto";

// Keep repeated attributes in wire order. Distinguished names can contain
// arbitrary strings, so never split the formatted subject on punctuation.
export function legacyName(name:Name, labels:Map<string,string>) {
  const output:Record<string,string|string[]> = Object.create(null);
  for(const set of name) for(const {type,value} of set) {
    const label=labels.get(type)??type;
    if(!label || value.anyValue!==undefined) continue;
    const text=value.toString();
    const prev=output[label];
    if(prev===undefined) output[label]=text;
    else if(Array.isArray(prev)) prev.push(text);
    else output[label]=[prev,text];
  }
  return output;
}

export function accessLocations(input:BufferSource | undefined) {
  if(!input) return undefined;
  const legacy:Record<string,string[]> = Object.create(null);
  const lines:string[]=[];
  for(const item of AsnParser.parse(input,AuthorityInfoAccessSyntax)) {
    const method=item.accessMethod===id_ad_ocsp?"OCSP":
      item.accessMethod===id_ad_caIssuers?"CA Issuers":item.accessMethod;
    const location=item.accessLocation;
    const kind=location.uniformResourceIdentifier!==undefined?"URI":
      location.dNSName!==undefined?"DNS":location.rfc822Name!==undefined?"email":undefined;
    const text=location.uniformResourceIdentifier??location.dNSName??location.rfc822Name;
    if(kind===undefined || text===undefined) continue;
    const key=method+" - "+kind;
    (legacy[key]??=[]).push(text);
    const escaped=/[^ -~]|[",\\]/.test(text)?JSON.stringify(text).replaceAll(",","\\u002c"):text;
    lines.push(key+":"+escaped);
  }
  return {legacy,text:lines.join("\n")};
}

export function legacyKey(key:KeyObject) {
  const details=key.asymmetricKeyDetails;
  let modulus,exponent,pubkey,bits,asn1Curve,nistCurve;
  if(key.asymmetricKeyType==="rsa" || key.asymmetricKeyType==="rsa-pss") {
    const jwk=key.export({format:"jwk"});
    if(jwk.n) modulus=Buffer.from(jwk.n,"base64url").toString("hex").toUpperCase();
    if(details?.publicExponent!==undefined) exponent="0x"+details.publicExponent.toString(16);
    bits=details?.modulusLength;
    pubkey=key.export({format:"der",type:"spki"});
  } else if(key.asymmetricKeyType==="ec") {
    const jwk=key.export({format:"jwk"});
    if(jwk.x && jwk.y) pubkey=Buffer.concat([Buffer.from([4]),Buffer.from(jwk.x,"base64url"),Buffer.from(jwk.y,"base64url")]);
    asn1Curve=details?.namedCurve;
    if(jwk.crv?.startsWith("P-")) {
      nistCurve=jwk.crv;
      bits=Number(jwk.crv.slice(2));
    } else if(jwk.crv==="secp256k1") bits=256;
  }
  return {modulus,exponent,pubkey,bits,asn1Curve,nistCurve};
}
