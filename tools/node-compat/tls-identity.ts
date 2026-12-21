// Spec: docs/specs/node-compat.md
// Public identity check on a parsed peer certificate. Native handshake
// verification and the host trust store are independent of this helper.
import {isIP,isIPv6,SocketAddress} from "./net-address.ts";
import {strictHostname} from "./url-domain.ts";

type Certificate={subjectaltname?:string;subject?:{CN?:string|readonly string[]}};
function withoutDot(value:string) {return value.endsWith(".")?value.slice(0,-1):value;}

function canonical(address:string) {
  switch(isIP(address)) {
    case 4:return address;
    case 6:return new SocketAddress({address,family:"ipv6"}).address;
    default:return undefined;
  }
}

function coded<T extends Error>(error:T,code:string) {
  Object.defineProperty(error,"toString",{
    value(){return this.name+" ["+this.code+"]: "+this.message;},
    configurable:true,writable:true,
  });
  return Object.assign(error,{code});
}

// An alternative name may contain quoted JSON fragments, including embedded
// commas. Parse the separators before decoding the quoted portions.
function alternatives(source:string) {
  if(!source.includes('"')) return source.split(", ");
  const names:string[]=[];
  let field="";
  for(let i=0;i<source.length;) {
    if(source.startsWith(", ",i)) {
      names.push(field);
      field="";
      i+=2;
    } else if(source[i]==='"') {
      const begin=i++;
      while(i<source.length && source[i]!=='"') i+=source[i]==="\\" ? 2 : 1;
      try {
        field+=JSON.parse(source.slice(begin,++i)) as string;
      } catch {
        throw coded(new SyntaxError("Invalid subject alternative name string"),"ERR_TLS_CERT_ALTNAME_FORMAT");
      }
    } else field+=source[i++];
  }
  names.push(field);
  return names;
}

function matches(labels:string[],pattern:string) {
  if(!pattern || /[^\x21-\x7e]/.test(pattern)) return false;
  const parts=withoutDot(pattern).toLowerCase().split(".");
  if(parts.length!==labels.length || parts.includes("")) return false;
  for(let i=1;i<parts.length;i++) if(parts[i]!==labels[i]) return false;
  const left=parts[0]!,actual=labels[0]!;
  const star=left.indexOf("*");
  if(star<0 || left.includes("xn--")) return actual===left;
  if(parts.length<3 || left.lastIndexOf("*")!==star || actual.length<left.length-1) return false;
  return actual.startsWith(left.slice(0,star)) && actual.endsWith(left.slice(star+1));
}

export function checkServerIdentity(hostname:string,cert:Certificate) {
  const host=withoutDot(String(hostname));
  function mismatch(reason:string) {
    const error=coded(new Error("Hostname/IP does not match certificate's altnames: "+reason),
      "ERR_TLS_CERT_ALTNAME_INVALID");
    return Object.assign(error,{reason,host,cert});
  }
  const value=host.startsWith("[") && host.endsWith("]") && isIPv6(host.slice(1,-1))
    ? host.slice(1,-1) : host;
  const ip=canonical(value);
  if(!ip && /[\0\t\n\r #%/:<>?@[\\\]^|]/.test(host))
    return mismatch("Host contains a forbidden host code point");
  const dns:string[]=[],ips:(string|undefined)[]=[];
  if(cert.subjectaltname) {
    for(const field of alternatives(cert.subjectaltname)) {
      if(field.startsWith("DNS:")) dns.push(field.slice(4));
      else if(field.startsWith("IP Address:")) ips.push(canonical(field.slice(11)));
    }
  }
  if(ip) return ips.includes(ip)?undefined:mismatch("IP: "+host+" is not in the cert's list: "+ips.join(", "));
  const normalized=host.endsWith(".") ? host : strictHostname(host);
  if(isIP(normalized)) return mismatch("Host is a non-canonical IP address");
  const labels=(normalized || host).toLowerCase().split(".");
  if(dns.length) return dns.some(name=>matches(labels,name))?undefined:
    mismatch("Host: "+host+". is not in the cert's altnames: "+cert.subjectaltname);
  const cn=cert.subject?.CN;
  if(!cn) return mismatch("Cert does not contain a DNS name");
  if(typeof cn==="string"?matches(labels,cn):cn.some(name=>matches(labels,name))) return;
  return mismatch("Host: "+host+". is not cert's CN: "+cn);
}
