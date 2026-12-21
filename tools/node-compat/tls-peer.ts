// Spec: docs/specs/node-compat.md
import {Buffer} from "node:buffer";
import type {X509Certificate} from "node:crypto";
import {linkIssuer} from "./x509.ts";
import {getCACertificates} from "./tls-ca.ts";

type Constructor=typeof X509Certificate;
type Legacy=ReturnType<X509Certificate["toLegacyObject"]> & {issuerCertificate?:Legacy};

// A fresh view prevents caller mutations from affecting subsequent reads.
export function peerX509(Certificate:Constructor,encoded?:string[]) {
  let issuer:X509Certificate|undefined;
  for(let i=(encoded?.length??0)-1;i>=0;i--) {
    const der=encoded?.[i];
    if(!der) continue;
    const cert=new Certificate(Buffer.from(der,"base64"));
    if(issuer && cert.checkIssued(issuer)) linkIssuer(cert,issuer);
    issuer=cert;
  }
  return issuer;
}

export function legacyPeer(Certificate:Constructor,encoded:string[]|undefined,detailed:boolean) {
  if(!encoded?.length) return {};
  if(!detailed) return new Certificate(Buffer.from(encoded[0]!,"base64")).toLegacyObject();
  let current=peerX509(Certificate,encoded);
  if(!current) return {};
  const result:Legacy=current.toLegacyObject();
  let last=result;
  while(current.issuerCertificate) {
    current=current.issuerCertificate;
    last=last.issuerCertificate=current.toLegacyObject();
  }
  // Only the legacy detailed result includes the locally held issuer.
  // This is a display operation after the native handshake has succeeded.
  if(current.subject!==current.issuer) {
    for(const pem of getCACertificates("extra")) {
      const issuer=new Certificate(pem);
      if(current.checkIssued(issuer) && current.verify(issuer.publicKey)) {
        last=last.issuerCertificate=issuer.toLegacyObject();
        current=issuer;
        break;
      }
    }
  }
  if(current.subject===current.issuer && current.verify(current.publicKey)) last.issuerCertificate=last;
  return result;
}

export function ephemeralKey(group?:string) {
  switch(group) {
    case "X25519":return {type:"ECDH",name:group,size:253};
    case "secp256r1":return {type:"ECDH",name:"prime256v1",size:256};
    case "secp384r1":return {type:"ECDH",name:group,size:384};
    case "secp521r1":return {type:"ECDH",name:group,size:521};
    default:return group?{type:"TLSGroup",name:group}:{};
  }
}
