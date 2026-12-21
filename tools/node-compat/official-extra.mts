// Spec: docs/specs/node-compat.md
import {createRequire} from "node:module";
// Independent from the frozen 142-file baseline. Use the upstream files intact.
import {execFileSync, spawnSync} from "node:child_process";
import {writeFileSync, existsSync, openSync, closeSync, mkdirSync, mkdtempSync, readFileSync, statSync, rmSync} from "node:fs";
import {basename, dirname, join, resolve} from "node:path";
import {networkInterfaces,tmpdir} from "node:os";
import {build, type Plugin} from "esbuild";
import config from "./build.cjs";
import programs from "./precompiled-programs.cjs";
import loaderConfig from "./loader-build.cjs";

const [, , sourceRoot, executable, ...selection] = process.argv;
if (!sourceRoot || !executable) throw Error("Expected Node checkout and node_async executable");
const checkout = resolve(sourceRoot);
const binary = resolve(executable);
const here = import.meta.dirname;
const manifest = JSON.parse(readFileSync(join(here,"official-cohorts.json"),"utf8"));
const sha = execFileSync("git",["-C",checkout,"rev-parse","HEAD"],{encoding:"utf8"}).trim();
if (sha !== manifest.node_source_commit || process.versions.node !== "24.24.0") throw Error("Reference version mismatch");
const hasIPv6 = Object.values(networkInterfaces()).some(entries=>entries?.some(e=>e.internal && e.address==="::1"));
const headerListeners=new Set([
  "diagnostics-channel-http-server-start", "diagnostics-channel-http", "diagnostics-channel-net",
  "diagnostics-channel-http2-client-stream-body-multiple-buffers",
  "diagnostics-channel-http2-client-stream-body-multiple-buffers-and-strings",
  "diagnostics-channel-http2-client-stream-body-no-chunks",
  "diagnostics-channel-http2-client-stream-body-single-buffer",
  "diagnostics-channel-http2-client-stream-body-single-string",
  "diagnostics-channel-http2-client-stream-close",
  "diagnostics-channel-http2-client-stream-close-error",
  "diagnostics-channel-http2-client-stream-created",
  "diagnostics-channel-http2-client-stream-error",
  "diagnostics-channel-http2-client-stream-finish",
  "diagnostics-channel-http2-client-stream-start",
  "diagnostics-channel-http2-server-stream-close",
  "diagnostics-channel-http2-server-stream-close-error",
  "diagnostics-channel-http2-server-stream-created",
  "diagnostics-channel-http2-server-stream-created-start-timing",
  "diagnostics-channel-http2-server-stream-error",
  "diagnostics-channel-http2-server-stream-finish",
  "diagnostics-channel-http2-server-stream-start",

  "http2-status-code-invalid","http2-client-priority-before-connect",
  "http2-invalidheaderfield","http2-invalidheaderfields-client","http2-zero-length-header",
  "http2-server-set-header","http2-removed-header-stays-removed","http2-server-session-destroy","http2-session-destroy-stream-handler",
  "http2-trailers", "http2-no-wanttrailers-listener", "http2-endafterheaders",
  "http2-sent-headers", "http2-multiheaders-raw", "http2-multiheaders",
  "http2-raw-headers-defaults", "http2-raw-headers", "http2-info-headers",
  "http2-misused-pseudoheaders", "http2-single-headers-validation",
  "http2-single-headers-validation-disabled",
]);
const cases = selection.length ? selection : [
  "tls-get-ca-certificates-bundled",
  "tls-get-ca-certificates-bundled-subset",
  "tls-get-ca-certificates-default",
  "tls-get-ca-certificates-error",
  "crypto-mac", "crypto-mac-errors", "crypto-mac-vectors",
  "webcrypto-keygen-kmac", "webcrypto-sign-verify-kmac", "webcrypto-kmac-empty-output",
  "crypto-pqc-keygen-ml-kem",
  "crypto-pqc-key-objects-ml-kem",
  "module-create-require", "module-create-require-multibyte", "require-json",
  "mark-promise-handled",
  "crypto-dh-constructor", "crypto-dh-generate-keys", "crypto-dh-errors", "crypto-dh-group-setters",
  "crypto-dh-known-groups", "crypto-dh-padding", "crypto-dh-shared", "crypto-dh-modp2",
  "crypto-dh-modp2-views", "crypto-dh-curves", "crypto-dh-odd-key", "crypto-dh",
  "crypto-pkcs12", "crypto-prime", "crypto-ecdh-convert-key", "crypto-certificate", "crypto-randomuuidv7", "crypto-argon2", "webcrypto-derivebits-argon2",
  "crypto-x509-hidden-slots", "tls-peer-certificate-multi-keys",
  "tls-set-default-ca-certificates-basic",
  "tls-set-default-ca-certificates-error",
  "tls-max-send-fragment", "tls-set-default-ca-certificates-mixed-types",
  "tls-set-default-ca-certificates-array-buffer",
  "tls-set-default-ca-certificates-recovery",
  "tls-check-server-identity", "tls-basic-validations", "tls-alpn-protocols-validation", "tls-session-timeout-errors",
  "net-boundsocket-transfer-worker",
  "net-socket-tos", "net-connect-reset", "net-connect-reset-after-destroy",
  "net-connect-reset-before-connected", "net-connect-reset-until-connected", "net-server-reset",
  "net-socket-reset-send", "net-socket-reset-twice", "net-server-unref",
  "net-server-unref-persistent", "net-socket-timeout-unref", "http2-invalidheaderfield",
  "http2-invalidheaderfields-client", "http2-zero-length-header", "http2-server-set-header",
  "http2-removed-header-stays-removed", "http2-server-session-destroy", "http2-session-destroy-stream-handler",
  "http2-status-code-invalid", "http2-client-priority-before-connect",
  "http2-trailers", "http2-no-wanttrailers-listener", "http2-endafterheaders",
  "http2-sensitive-headers", "http2-sent-headers", "http2-multiheaders-raw", "http2-multiheaders",
  "http2-raw-headers-defaults", "http2-raw-headers", "http2-info-headers",
  "http2-misused-pseudoheaders", "http2-single-headers-validation",
  "http2-single-headers-validation-disabled",
  "http-agent-keepalive", "http-agent-keepalive-delay",
  "http-header-value-relaxed", "http-outgoing-renderHeaders",
  "http-raw-headers", "http-set-trailers",
  "net-socket-no-halfopen-enforcer",
  "http2-perform-server-handshake", "http2-generic-streams",
  "http2-generic-streams-sendfile", "http2-stream-backpressure-unread-peer",
  "http2-backpressure", "http2-respond-file",
  "http2-respond-file-204", "http2-respond-file-304",
  "http2-respond-file-404", "http2-respond-file-compat",
  "http2-respond-file-error-dir", "http2-respond-file-errors",
  "http2-respond-file-fd", "http2-respond-file-fd-errors",
  "http2-respond-file-fd-invalid", "http2-respond-file-fd-leak",
  "http2-respond-file-fd-range", "http2-respond-file-filehandle",
  "http2-respond-file-push", "http2-respond-file-range",
  "http2-compat-aborted", "http2-compat-client-upload-reject",
  "http2-compat-errors", "http2-compat-expect-continue",
  "http2-compat-expect-continue-check", "http2-compat-expect-handling",
  "http2-compat-get-headers", "http2-compat-method-connect",
  "http2-compat-serverrequest", "http2-compat-serverrequest-end",
  "http2-compat-serverrequest-headers", "http2-compat-serverrequest-host",
  "http2-compat-serverrequest-pause", "http2-compat-serverrequest-pipe",
  "http2-compat-serverrequest-settimeout", "http2-compat-serverrequest-trailers",
  "http2-compat-serverresponse", "http2-compat-serverresponse-close",
  "http2-compat-serverresponse-createpushresponse", "http2-compat-serverresponse-destroy",
  "http2-compat-serverresponse-drain", "http2-compat-serverresponse-end",
  "http2-compat-serverresponse-end-after-statuses-without-body", "http2-compat-serverresponse-finished",
  "http2-compat-serverresponse-flushheaders", "http2-compat-serverresponse-headers",
  "http2-compat-serverresponse-headers-after-destroy", "http2-compat-serverresponse-headers-send-date",
  "http2-compat-serverresponse-settimeout", "http2-compat-serverresponse-statuscode",
  "http2-compat-serverresponse-statusmessage", "http2-compat-serverresponse-statusmessage-property",
  "http2-compat-serverresponse-statusmessage-property-set", "http2-compat-serverresponse-trailers",
  "http2-compat-serverresponse-write", "http2-compat-serverresponse-writehead",
  "http2-compat-serverresponse-writehead-array", "http2-compat-short-stream-client-server",
  "http2-compat-socket", "http2-compat-socket-destroy-delayed",
  "http2-compat-socket-set", "http2-compat-write-early-hints",
  "http2-compat-write-early-hints-invalid-argument-type", "http2-compat-write-early-hints-invalid-argument-value",
  "http2-compat-write-early-hints-invalid-header", "http2-compat-write-head-after-close",
  "http2-compat-write-head-destroyed", "http2-compat-write-information",
  "report-config", "http-agent-reuse-drained-socket-only",
  "http-agent-abort-controller", "http-agent-close", "http-agent-destroyed-socket",
  "http-agent-error-on-idle", "http-agent-false",
  "http-agent-getname", "http-agent-keep-alive-timeout-buffer",
  "http-agent-maxsockets", "http-agent-maxsockets-respected",
  "http-agent-maxtotalsockets", "http-agent-no-protocol",
  "http-agent-null", "http-agent-remove",
  "http-agent-scheduling", "http-agent-timeout",
  "http-agent-timeout-option", "http-agent-uninitialized",
  "http-agent-uninitialized-with-handle", "http-client-agent-abort-close-event",
  "http-client-agent-end-close-event", "http-dont-set-default-headers-with-set-header",
  "http-early-hints", "http-early-hints-invalid-argument",
  "http-headers-distinct-proto", "http-incoming-message-connection-setter",
  "http-incoming-message-destroy", "http-incoming-message-options",
  "http-information-headers", "http-information-processing",
  "http-outgoing-finished", "http-outgoing-writableFinished",
  "http-outgoing-properties", "http-outgoing-proto",
  "http-outgoing-settimeout", "http-request-join-authorization-headers",
  "http-request-signal", "http-response-setheaders",
  "http-response-splitting", "http-server-close-idle",
  "http-server-close-idle-wait-response", "http-server-de-chunked-trailer",
  "http-server-options-incoming-message", "http-server-raw-header-lookup",
  "http-set-header-chain", "http-write-head-after-set-header",
  "http-write-information", "https-agent-constructor",
  "https-agent-getname", "https-server-options-incoming-message",
  "fs-readdir-ucs2", "fs-opendir", "fs-read-stream-autoClose", "fs-read-stream-concurrent-reads",
  "fs-read-stream-double-close", "fs-read-stream-encoding", "fs-read-stream-err",
  "fs-read-stream-fd", "fs-read-stream-file-handle", "fs-read-stream-inherit",
  "fs-read-stream-patch-open", "fs-read-stream-resume",
  "fs-read-stream-throw-type-error", "fs-read-stream", "fs-stat-abort-test",
  "fs-stat", "fs-write-stream-autoclose-option", "fs-write-stream-change-open",
  "fs-write-stream-double-close", "fs-write-stream-encoding",
  "fs-write-stream-end", "fs-write-stream-err", "fs-write-stream-file-handle-2",
  "fs-write-stream-file-handle", "fs-write-stream-flush", "fs-write-stream-fs",
  "fs-write-stream-patch-open", "fs-write-stream-throw-type-error", "fs-write-stream",
  "module-globalpaths-nodepath", "module-setsourcemapssupport", "process-setsourcemapsenabled",
  "dgram-ref", "dgram-unref", "dgram-membership", "dgram-multicast-set-interface",
  "dgram-bind-sync", "dgram-connect-sync", "dgram-setTTL", "dgram-multicast-setTTL",
  "dgram-setBroadcast", "dgram-multicast-loopback", "dgram-createSocket-type", "dgram-sendto",
  "dgram-connect-send-callback-buffer", "dgram-connect-send-callback-buffer-length",
  "dgram-connect-send-callback-multi-buffer", "dgram-connect-send-multi-buffer-copy",
  "dgram-connect-send-empty-buffer", "dgram-connect-send-empty-array",
  "dgram-connect-send-default-host", "dgram-connect-send-empty-packet",
  "dgram-connect-send-multi-string-array", "dgram-address", "dgram-bind-default-address",
  "net-local-address-port", "net-remote-address", "net-remote-address-port",
  "net-socket-local-address", "net-socket-byteswritten", "net-bytes-read", "net-bytes-stats",
  "net-socket-ready-without-cb", "net-access-byteswritten", "net-reconnect",
  "net-bytes-written-large",
  "net-blocklist", "net-server-blocklist", "dgram-blocklist",
  "blocklist", "blocklist-clone", "eventemitter-asyncresource", "asyncresource-bind",
  "async-hooks-asyncresource-constructor", "async-hooks-constructor", "async-hooks-enable-disable",
  "abortsignal-cloneable", "process-exception-capture-errors", "domain-load-after-set-uncaught-exception-capture",
  "buffer-ascii", "buffer-badhex", "buffer-bigint64", "buffer-write", "buffer-tostring",
  "buffer-tostring-range", "buffer-isencoding", "buffer-isascii", "buffer-isutf8",
  "buffer-slice", "buffer-sharedarraybuffer", "buffer-swap", "buffer-generic-methods",
  "string-decoder-end", "string-decoder-fuzz", "file", "whatwg-encoding-custom-api-basics",
  "whatwg-encoding-custom-fatal-streaming",
  "whatwg-encoding-custom-textdecoder-api-invalid-label",
  "whatwg-encoding-custom-textdecoder-fatal", "whatwg-encoding-custom-textdecoder-ignorebom",
  "whatwg-encoding-custom-textdecoder-invalid-arg",
  "whatwg-encoding-custom-textdecoder-streaming",
  "whatwg-encoding-custom-textdecoder-utf16-surrogates", "util-text-decoder",
  "whatwg-encoding-custom-interop", "whatwg-encoding-custom-textdecoder",
  "sqlite-transactions", "sqlite-statement-sync-columns", "sqlite-typed-array-and-data-view",
  "sqlite-named-parameters", "sqlite-data-types", "sqlite-limits", "sqlite-config",
  "sqlite-custom-functions", "sqlite-aggregate-function", "sqlite-authz", "sqlite-udf-close",
  "assert-calltracker-calls", "assert-calltracker-report", "assert-calltracker-verify", "assert-class-destructuring",
  "whatwg-webstreams-compression", "webstreams-compression-bad-chunks",
  "webstreams-compression-buffer-source", "webstreams-decompression-reject-trailing",
  "blob-file-backed", "fs-watchfile-ref-unref", "fs-watch-file-enoent-after-deletion", "fs-watchfile",
  "fs-statfs", "fs-promises-statfs-validate-path", "fs-fchmod",
  "util-stripvtcontrolcharacters", "icu-transcode", "readline-emit-keypress-events",
  "blob-createobjecturl", "mime-api", "util-types-exists", "urlpattern", "urlpattern-types", "urlpattern-invalidthis",
  "net-socket-connect-invalid-autoselectfamily", "net-socket-connect-invalid-autoselectfamilyattempttimeout",
  "dns-resolve-null-bytes", "http2-getpackedsettings", "path-glob", "stream-duplexpair", "os-eol", "os-constants-signals", "http-is-valid-header", "domain-add-remove", "domain-ee-error-listener", "domain-ee-implicit", "domain-ee",
  "domain-enter-exit", "domain-intercept", "querystring-escape", "querystring-maxKeys-non-finite",
  "querystring-multichar-separator", "sea-assets-not-in-sea", "sea-get-asset-keys", "util-parse-env",
  "process-available-memory", "process-constrained-memory",
  "process-beforeexit", "process-exit-from-before-exit", "timers-unrefed-in-beforeexit", "beforeexit-event-exit",
  "process-env-allowed-flags", "process-release", "process-cpuUsage",
  "process-threadCpuUsage-main-thread", "resource-usage",
  "process-getactiveresources", "process-getactiveresources-track-interval-lifetime",
  "process-getactiveresources-track-multiple-timers", "process-getactiveresources-track-timer-lifetime",
  "process-getactiveresources-track-active-requests", "process-umask-mask",
  "process-umask", "process-getactiveresources-track-active-handles",
  "process-env-delete", "process-env-ignore-getter-setter",
  "process-env-symbols", "process-chdir",
  "process-chdir-errormessage", "process-ref-unref",
  "process-emit", "process-uptime",
  "os", "os-process-priority",
  "diff", "console", "console-table", "console-clear", "console-instance", "console-methods",
  "console-log-throw-primitive", "console-async-write-error", "console-sync-write-error",
  "console-not-call-toString", "console-count", "console-stdio-setters", "console-self-assign",
  "console-assign-undefined", "console-tty-colors-per-stream", "console-tty-colors", "console-group",
  "cluster-setup-primary-argv", "cluster-setup-primary-cumulative",
  "cluster-setup-primary-emit", "cluster-setup-primary-multiple",
  "cluster-worker-constructor", "cluster-disconnect-with-no-workers",
  "fastutf8stream-destroy", "fastutf8stream-end", "fastutf8stream-flush-mocks",
  "fastutf8stream-flush-sync", "fastutf8stream-flush", "fastutf8stream-fsync",
  "fastutf8stream-full-write-utf8", "fastutf8stream-minlength", "fastutf8stream-mode",
  "fastutf8stream-partial-write-utf8", "fastutf8stream-periodicflush", "fastutf8stream-reopen",
  "fastutf8stream-retry", "fastutf8stream-sync", "fastutf8stream-write-arraybufferview",
  "fastutf8stream-write-buffer", "fastutf8stream-write",
  "fs-chown-negative-one", "fs-chown-type-check", "fs-fchown-negative-one",
  "fs-fchown", "fs-lchown-negative-one", "fs-lchown",
  "fs-link", "fs-readlink-type-check", "fs-symlink-buffer-path",
  "fs-symlink-dir", "fs-symlink-longpath", "fs-symlink",
  "fs-readdir-types-symlinks", "fs-symlink-dir-junction", "fs-symlink-dir-junction-relative",
  "http-import-websocket", "websocket", "http-proxy",
  "event-target", "worker-message-event", "broadcastchannel-custom-inspect",
  "worker-broadcastchannel-wpt", "diagnostics-channel-web-locks",
  "worker-messaging-errors-handler", "worker-messaging-errors-invalid", "worker-messaging-errors-timeout",
  "worker-cpu-usage", "worker-process-env", "worker-process-env-shared", "worker-thread-name", "worker-message-transfer-port-mark-as-untransferable",
  "worker-message-mark-as-uncloneable", "worker-message-port-constructor",
  "worker-message-port-receive-message", "global-domexception",
  "domexception-cause", "domexception-subclass",
  "structuredClone-domexception", "btoa-atob",
  "global-encoder",
  "runner-aliases", "runner-custom-assertions", "runner-get-test-context",
  "runner-option-precedence", "runner-option-validation", "runner-root-after-with-refed-handles",
  "runner-subtest-after-hook", "runner-test-fullname", "runner-typechecking", "runner-wait-for",
  "perf-hooks-histogram", "perf-hooks-histogram-diff", "perf-hooks-histogram-import",
  "perf-hooks-histogram-qrde", "perf-hooks-histogram-qrde-oracle",
  "perf-hooks-histogram-snapshot", "perf-hooks-sliding-window-histogram",
  "perf-hooks-timerify-basic", "perf-hooks-timerify-constructor", "perf-hooks-timerify-error",
  "perf-hooks-timerify-invalid-args", "perf-hooks-timerify-multiple-wrapping",
  "perf-hooks-timerify-return-value",
  "perf-hooks-resourcetiming", "perf-hooks-resourcetiming-attributes",
  "performance-resourcetimingbuffersize", "performance-resourcetimingbufferfull",
  "repl-definecommand", "repl-end-emits-exit", "repl-reset-event",
  "repl-tab-complete-on-editor-mode", "wasi-options-validation",
];
if (!selection.length) {
  const cohorts = Object.values(manifest.cohorts) as {selection:string[]}[];
  const seen = new Set(cohorts.flatMap(c => c.selection.map(name => name.replace(/^test-|\.m?js$/g,""))));
  for (const test of cases) {
    if (seen.has(test)) throw Error("Duplicate upstream case: "+test);
    seen.add(test);
  }
}
const makeHarness = (exposeInternals:boolean): Plugin => ({
  name: "extra-upstream-helpers",
  setup(b) {
    // These files gate their public API assertions on the reference
    // provider version. Probe the actual Rust-backed capability instead.
    // Never install a synthetic process.versions.openssl in the application.
    b.onResolve({filter:/^\.\.\/common\/crypto$/},arg=>{
      if(/test-crypto-pqc-(keygen|key-objects)-ml-kem\.js$/.test(arg.importer))
        return {path:"ml-kem",namespace:"extra-crypto-capability"};
      if(/test-crypto-dh(-(errors|known-groups|odd-key|curves))?\.js$/.test(arg.importer))
        return {path:"dh",namespace:"extra-crypto-capability"};
      if(arg.importer.endsWith("/test-crypto-pkcs12.js"))
        return {path:"pkcs12",namespace:"extra-crypto-capability"};
      if(/test-(crypto-mac(-errors|-vectors)?|webcrypto-(keygen-kmac|sign-verify-kmac|kmac-empty-output))\.js$/.test(arg.importer))
        return {path:"mac",namespace:"extra-crypto-capability"};
      if(/test-(crypto-argon2|webcrypto-derivebits-argon2)\.js$/.test(arg.importer))
        return {path:"argon2",namespace:"extra-crypto-capability"};
    });
    b.onLoad({filter:/.*/,namespace:"extra-crypto-capability"},args=>({contents:`
      const c=process.getBuiltinModule("crypto");
      // Run the stricter legacy-format rejection assertion on the Rust provider.
      if(${args.path==="pkcs12"})exports.hasOpenSSL3=typeof c.parsePKCS12==="function";
      exports.hasOpenSSL=(major,minor)=>{
        if(${args.path==="ml-kem"}){
          if(major!==3||minor!==5)throw Error("Unexpected ML-KEM feature guard");
          return c.generateKeyPairSync("ml-kem-768").publicKey.asymmetricKeyType==="ml-kem-768";
        }
        if(${args.path==="dh"}){
          if(major!==3||minor!==undefined)throw Error("Unexpected DH feature guard");
          return typeof c.getDiffieHellman==="function"&&typeof c.createDiffieHellman==="function";
        }
        if(${args.path==="mac"}){
          if(major!==3||minor!==undefined)throw Error("Unexpected MAC feature guard");
          return typeof c.getMacs==="function"&&typeof c.createMac==="function"&&c.getMacs().length>0;
        }
        if(major!==3||minor!==2)throw Error("Unexpected Argon2 feature guard");
        return typeof c.argon2==="function" && typeof c.argon2Sync==="function";
      };
      exports.hasFIPS=()=>c.getFips()===1;
    `}));
    b.onResolve({filter:/^\.\.\/common\/(crypto|tls)$/},arg=>({path:resolve(checkout,"test/common",arg.path.split("/").at(-1)+".js")}));
    b.onResolve({filter:/^_http_agent$/},()=>({path:"_http_agent",namespace:"extra-agent"}));
    b.onLoad({filter:/.*/,namespace:"extra-agent"},()=>({contents:'exports.Agent=process.getBuiltinModule("http").Agent'}));
    b.onResolve({filter:/^internal\/http$/},()=>({path:join(here,"http-symbols.ts")}));
    b.onResolve({filter:/^_http_common$/},()=>({path:join(here,"http-validation.ts")}));
    b.onResolve({filter:/^internal\/readline\/utils$/},args=>{
      if (/test-readline-(?:csi\.js|promises-csi\.mjs)$/.test(args.importer))
        return {path:join(here,"official-readline.cjs")};
    });
    b.onResolve({filter:/^internal\/util\/inspect$/},args=>{
      if (/test-readline-(?:promises-)?(?:interface|tab-complete)\.js$/.test(args.importer))
        return {path:join(here,"official-width.ts")};
    });
    // Keep probes that require private event symbols unsupported.
    b.onResolve({filter:/^internal\/event_target$/},args=>{
      if (/test-timers-(timeout|interval|immediate)-promisified\.js$/.test(args.importer) ||
          (exposeInternals && /test-(?:events-(?:customevent|on-async-iterator|static-geteventlisteners)|eventtarget-brandcheck)\.js$/.test(args.importer)))
        return {path:join(here,"official-event-target.cjs")};
    });
    // The socket test inspects the live session timer via this internal key.
    b.onResolve({filter:/^internal\/timers$/},()=>({path:join(here,"timer-key.ts")}));
    if (exposeInternals) {
      b.onResolve({filter:/^internal\/fs\/utils$/},()=>({path:join(here,"official-fs-utils.cjs")}));
      b.onResolve({filter:/^internal\/assert\/myers_diff$/},()=>({path:join(here,"myers-diff.ts")}));
      b.onResolve({filter:/^internal\/errors$/},()=>({path:join(here,"official-bindings.cjs")}));
    }
    b.onResolve({filter:/^internal\/test\/binding$/},args=>{
      if (/test-timers-(ordering|immediate-queue)\.js$/.test(args.importer))
        return {path:"timers",namespace:"extra-timers-binding"};
      if (exposeInternals) return {path:join(here,"official-bindings.cjs")};
    });
    b.onLoad({filter:/.*/,namespace:"extra-timers-binding"},()=>({contents:'exports.internalBinding=name=>{if(name!=="timers")throw Error("Unsupported internalBinding: "+name);return {getLibuvNow:()=>Number(process.hrtime.bigint()/1000000n)};};',loader:"js"}));
    b.onResolve({filter:/^\.\.\/common\/countdown$/},()=>({path:join(checkout,"test/common/countdown.js")}));
    b.onResolve({filter:/^\.\/$/},args=>args.importer===join(checkout,"test/common/countdown.js")?{path:"../common",namespace:"extra-helper"}:undefined);
    // Keep Node's watch helper intact, resolving its relative imports to
    // the same virtual common, fixtures and tmpdir as the test itself.
    b.onResolve({filter:/^\.\/(index|fixtures|tmpdir)\.js$/}, args=>{
      if (args.importer!==join(checkout,"test/common/watch.js")) return;
      const helper=args.path.slice(2,-3);
      return {path:helper==="index"?"../common":"../common/"+helper,namespace:"extra-helper"};
    });
    b.onResolve({filter:/^internal\/util$/},()=>({path:join(here,"official-util.cjs")}));
    b.onResolve({filter:/^\.\.\/(?:\.\.\/test\/)?common(?:\/(?:index\.m?js|(?:tmpdir|fixtures)(?:\.js)?))?$/}, arg => {
      const helper=arg.path.split("/").pop()!.replace(/\.m?js$/,"");
      return {path:helper==="index"||helper==="common"?"../common":"../common/"+helper,namespace:"extra-helper"};
    });
    b.onLoad({filter:/.*/, namespace:"extra-helper"}, args=>({
      resolveDir:here,loader:"js",
      contents:args.path.endsWith("/tmpdir") ?
        'const path="/official-tmp";if(process.argv.length>2)require("fs").mkdirSync(path,{recursive:true});module.exports={path,fileURL:(...names)=>require("url").pathToFileURL(require("path").resolve(path,...names)),resolve:(...parts)=>require("path").resolve(path,...parts),refresh:()=>require("fs").mkdirSync(path,{recursive:true})}'
        : args.path.endsWith("fixtures")
        ? 'module.exports={utf8TestText:'+JSON.stringify(utf8TestText)+',fixturesDir:"/test/fixtures",readKey:(file,encoding)=>require("fs").readFileSync(require("path").join("/test/fixtures/keys",file),encoding),fileURL:(...names)=>require("url").pathToFileURL(require("path").join("/test/fixtures",...names)),path:(...names)=>require("path").join("/test/fixtures",...names),readSync:(name,encoding)=>require("fs").readFileSync(require("path").join("/test/fixtures",name),encoding)}'
        : 'module.exports=require("./official-common.cjs").common',
    }));
  }
});
const {utf8TestText}=createRequire(import.meta.url)(join(checkout,"test/common/fixtures.js"));
const dir = mkdtempSync(join(tmpdir(),"cavetto-official-extra-"));
let failures = 0;
try {
  for (const test of cases) {
    if (!/^[a-z0-9_-]+$/i.test(test)) throw Error("Invalid case");
    const folder = resolve(checkout,"test",test.startsWith("wasi-") ? "wasi" : test.startsWith("report-") ? "report" : "parallel");
    const esm = !existsSync(join(folder,"test-"+test+".js"));
    const name = "test-"+test+(esm ? ".mjs" : ".js");
    const source = join(folder,name);
    const text = readFileSync(source,"utf8");
    // A test that opens its own checkout-relative name needs the same
    // relationship between cwd and __filename on both sides.
    const relativeSource=text.includes("./test/"+basename(folder)+"/"+name);
    const flags = text.match(/^\/\/ Flags: (.+)/m)?.[1]?.trim().split(/\s+/) ?? [];
    const harness = makeHarness(flags.includes("--expose-internals"));
    // The embedded application has no Node CLI. Translate diagnostic
    // startup flags to their public setters before running the test body.
    const reports = new Map([
      ["--report-on-fatalerror","reportOnFatalError"],["--report-on-signal","reportOnSignal"],
      ["--report-uncaught-exception","reportOnUncaughtException"],["--report-compact","compact"],
      ["--report-exclude-env","excludeEnv"],["--report-exclude-network","excludeNetwork"],
    ]);
    const reportSettings = flags.flatMap(flag=>reports.has(flag)?[reports.get(flag)!]:[]);
    // Only these two permission fixtures read their own prebundled entry.
    // The child-process flag selects a single fixed replacement grant.
    const permissionExec = test==="process-execve-permission-granted" || test==="process-execve-permission-fail";
    const execFlags = permissionExec ? ["--permission","--allow-fs-read=*","--allow-child-process"] : [];
    if (flags.some(flag=>!reports.has(flag)&&!execFlags.includes(flag)&&!["--pending-deprecation","--no-warnings","--expose-internals","--no-use-openssl-ca","--no-use-system-ca"].includes(flag))) throw Error("Unsupported flags: "+name);
    // Pipes themselves add a PipeWrap to getActiveResourcesInfo. Redirect
    // output to a regular file so that the reference sees no extra handles.
    const log = join(dir,name+".log");
    const fd = openSync(log,"w");
    let reference;
    try {
      reference = spawnSync(process.execPath,[...flags,source],{cwd:relativeSource?checkout:undefined,stdio:["ignore",fd,fd],timeout:5000});
    } finally {closeSync(fd);}
    const referenceOutput = readFileSync(log,"utf8");
    const cycles=join(checkout,"test/fixtures/cycles/root.js");
    const needsCycle=text.includes("fixtures.path('/cycles/root.js')") || text.includes("fixtures.path('cycles')");
    const fixtures = text.includes("packages/root-types-field") ?
      Object.fromEntries(["index.js","package.json"].map(file => {
        const path = "packages/root-types-field/"+file;
        return [path,readFileSync(join(checkout,"test/fixtures",path),"base64")];
      })) : needsCycle ? {"cycles/root.js":readFileSync(cycles,"base64")} :
      text.includes("fixtures.fixturesDir") ? {"x.txt":readFileSync(join(checkout,"test/fixtures/x.txt"),"base64")} :
      test === "perf-hooks-histogram-qrde-oracle" ?
      {"qrde-r-oracle.json":readFileSync(join(checkout,"test/fixtures/qrde-r-oracle.json"),"base64")} :
      test === "util-parse-env" ?
      {"dotenv/valid.env":readFileSync(join(checkout,"test/fixtures/dotenv/valid.env"),"base64")} : {};
    if (text.includes("fixtures.path('keys')")) {
      // Preserve the non-empty directory in the upstream fixture tree.
      const file = "keys/agent1-cert.pem";
      Object.assign(fixtures,{[file]:readFileSync(join(checkout,"test/fixtures",file),"base64")});
    }
    if (text.includes("fixtures.fileURL('a.js')")) {
      Object.assign(fixtures,{"a.js":readFileSync(join(checkout,"test/fixtures/a.js"),"base64")});
    }
    for (const file of ["a.js","file-to-read-with-bom.txt","file-to-read-without-bom.txt","elipses.txt","printA.js","baz.js","empty.js","loop.js","empty.txt","x.txt","person-large.jpg"]) {
      if (text.includes("fixtures.path('"+file+"')")) {
        Object.assign(fixtures,{[file]:readFileSync(join(checkout,"test/fixtures",file),"base64")});
      }
    }
    for (const match of text.matchAll(/fixtures\.path\(['"]keys['"],\s*['"]([\w.-]+)['"]/g)) {
      const file = "keys/"+match[1];
      Object.assign(fixtures,{[file]:readFileSync(join(checkout,"test/fixtures",file),"base64")});
    }
    for (const match of text.matchAll(/fixtures\.readKey\(['"]([\w.-]+)['"]/g)) {
      const file = "keys/"+match[1];
      Object.assign(fixtures,{[file]:readFileSync(join(checkout,"test/fixtures",file),"base64")});
    }
    if(test==="module-create-require" || test==="module-create-require-multibyte" || test==="require-json"){
      const names=test==="require-json"?["invalid.json"]:["experimental.json","copy/utf/新建文件夹/experimental.json"];
      for(const file of names){
        Object.assign(fixtures,{[file]:readFileSync(join(checkout,"test/fixtures",file),"base64")});
      }
    }
    if(test==="crypto-pqc-key-objects-ml-kem"){
      for(const size of [512,768,1024]){
        const names=["public","private","private_seed_only","private_priv_only"]
          .map(suffix=>"ml_kem_"+size+"_"+suffix+".pem");
        for(const file of [...names,"ml-kem-"+size+".json"]){
          Object.assign(fixtures,{["keys/"+file]:readFileSync(join(checkout,"test/fixtures/keys",file),"base64")});
        }
      }
    }
    // PKCS#12 tests also pass fixture names indirectly via option objects.
    if (test === "crypto-pkcs12") {
      for (const match of text.matchAll(/name:\s*['"]([\w.-]+\.pfx)['"]/g)) {
        const file = "keys/"+match[1];
        Object.assign(fixtures,{[file]:readFileSync(join(checkout,"test/fixtures",file),"base64")});
      }
    }
    // Install only the pinned test identity in the loopback host. The
    // application still has to match the certificate and key fingerprints.
    const tls:Record<string,string> = {};
    if (["diagnostics-channel-net-client-socket-tls","tls-secure-session","tls-server-setkeycert","tls-alpn-server-client","tls-socket-constructor-alpn-options-parsing"].includes(test)) {
      const key=(file:string)=>readFileSync(join(checkout,"test/fixtures/keys",file),"utf8");
      const dynamic=test==="tls-alpn-server-client";
      const primary=dynamic?"agent2":"agent1";
      const peer=test==="tls-server-setkeycert"?"agent2":primary;
      tls.BENCH_SERVER_CERT=key(primary+"-cert.pem");
      tls.BENCH_SERVER_KEY=key(primary+"-key.pem");
      tls.BENCH_HOST_CA=dynamic?tls.BENCH_SERVER_CERT:key("ca1-cert.pem");
      tls.BENCH_TLS_ALIASES=JSON.stringify({localhost:peer,"127.0.0.1":peer});
      if (dynamic) {
        for (const file of ["agent2-key.pem","agent2-cert.pem"]) {
          Object.assign(fixtures,{["keys/"+file]:Buffer.from(key(file)).toString("base64")});
        }
      }
      if (test==="tls-server-setkeycert") {
        tls.BENCH_SNI_CERT=key("agent2-cert.pem");
        tls.BENCH_SNI_KEY=key("agent2-key.pem");
        tls.BENCH_HOST_CA+="\n"+tls.BENCH_SNI_CERT;
      }
    }
    if (test.startsWith("tls-") && text.includes("rsa_cert.crt")) {
      const key = (name:string) => readFileSync(join(checkout,"test/fixtures/keys",name),"utf8");
      tls.BENCH_SERVER_CERT = key("rsa_cert.crt");
      tls.BENCH_SERVER_KEY = key("rsa_private.pem");
      tls.BENCH_HOST_CA = tls.BENCH_SERVER_CERT;
    }
    if (test.startsWith("tls-") && text.includes("agent8-key.pem")) {
      const key = (name:string) => readFileSync(join(checkout,"test/fixtures/keys",name),"utf8");
      tls.BENCH_SERVER_CERT = key("agent8-cert.pem");
      tls.BENCH_SERVER_KEY = key("agent8-key.pem");
      tls.BENCH_HOST_CA = key("fake-startcom-root-cert.pem");
    }
    if ((test.startsWith("https-") || test==="tls-max-send-fragment"
        || test==="tls-alpn-callback-sync-write" || test==="tls-alpn-callback-sync-end" || test==="tls-server-connection-server") && text.includes("agent1-key.pem")) {
      const key = (name:string) => readFileSync(join(checkout,"test/fixtures/keys",name),"utf8");
      tls.BENCH_SERVER_CERT = key("agent1-cert.pem");
      tls.BENCH_SERVER_KEY = key("agent1-key.pem");
      tls.BENCH_HOST_CA = key("ca1-cert.pem");
      tls.BENCH_TLS_ALIASES = JSON.stringify({localhost:"agent1","example.org":"agent1"});
    }
    // Preserve the upstream source directory inside the virtual namespace.
    // Entries using CommonJS file metadata need a real module and local
    // require. Keep the upstream file intact and share the packaged-main
    // factory compiler and dynamic loader with native applications.
    const useFactory=!esm && /\bmodule\.filename\b/.test(text);
    const sourceDir=(relativeSource?"":"/official-source")+"/test/"+basename(folder);
    const outfile = join(dir,name);
    const entry = useFactory ? "runCommonJS(h);" : (esm ? "await import" : "require") + "("+JSON.stringify(source)+");";
    const childFixture = test==="url-parse-deprecation" ? "/test/fixtures/node_modules/url-deprecations.js" : undefined;
    // The fixed entry grant runs the same bundle in a separate process.
    // Do not forward the parent selector in the child's environment.
    const dispatch = childFixture ? `
        if (process.env.BENCH_DRIVER==="official-parent") {
          delete process.env.BENCH_DRIVER;
          process.argv[1]=${JSON.stringify(sourceDir+"/"+name)};
          ${entry}
        } else {
          if(process.argv[1]!==${JSON.stringify(childFixture)})throw Error("Unexpected fixture entry");
          process.on("warning",w=>process.stderr.write("["+w.code+"] "+w.name+": "+w.message+"\\n"));
          require(${JSON.stringify(join(checkout,"test/fixtures/node_modules/url-deprecations.js"))});
        }` : entry;
    // Bundle the real CommonJS fixtures once. Only the selected test can
    // resolve these dynamic paths, without evaluating runtime source.
    const cjsFixtures = new Map<string,string>();
    if (test==="assert-first-line") {
      for (const basename of ["assert-first-line","assert-long-line"]) {
        const file=basename+".js";
        const path=resolve(checkout,"test/fixtures",file);
        cjsFixtures.set(path,"/test/fixtures/"+file);
        Object.assign(fixtures,{[file]:readFileSync(path,"base64")});
      }
    }
    const register = cjsFixtures.size ? `resolveFixture=(id)=>{
      switch (id) {
        ${[...cjsFixtures].map(([path,virtual])=>
          "case "+JSON.stringify(virtual.slice(0,-3))+":case "+JSON.stringify(virtual)+":return require("+JSON.stringify(path)+");").join("\n")}
        default:return globalThis.require(id);
      }
    };` : "";
    // The guest executable path is virtual. Stage its actual JS bootstrap in
    // app storage for tests needing a second readable file, never the host binary.
    const execFixture = /\bfs\.open\(process\.execPath\b/.test(text)
      ? `process.getBuiltinModule("fs").writeFileSync(process.execPath,Buffer.from(${JSON.stringify(readFileSync(join(here,"dist/bootstrap.js"),"base64"))},"base64"));`
      : "";
    const contents = `const h=require("./official-common.cjs");
      try {
        h.init(${JSON.stringify(fixtures)},${JSON.stringify(name)},${JSON.stringify(Buffer.from(text).toString("base64"))},"/test/fixtures",${JSON.stringify(sourceDir)});
        ${execFixture}
        ${needsCycle?`process.getBuiltinModule("fs").utimesSync("/test/fixtures/cycles/root.js",0,${statSync(cycles).mtimeMs/1000});`:""}
        if (${flags.includes("--pending-deprecation")}) process.execArgv.push("--pending-deprecation");
        for (const key of ${JSON.stringify(reportSettings)}) process.report[key]=true;
        ${register}
        ${dispatch}
        h.bodyDone();
      } catch(e) {h.fail(e)}`;
    const data=join(dir,test);
    mkdirSync(data);
    const filename=sourceDir+"/"+name;
    const define={__filename:JSON.stringify(filename),__dirname:JSON.stringify(sourceDir)};
    const entries=await config.literalWorkerEntries(source,text);
    if(/\bnew\s+Worker\(\s*__filename\b/.test(text)) {
      const child=await config.workerSource(source,{plugins:[harness],define,
        after:`const h=require("./official-common.cjs"),take=globalThis.__cavettoThreadTake;
          globalThis.__cavettoThreadTake=()=>{const result=take();if(JSON.parse(result).done)h.finish(0,true);return result};`});
      entries[filename]=child;
    }
    let factory="";
    if(useFactory){
      const shared:Plugin={name:"share-common",setup(b){
        b.onResolve({filter:/^\.\/official-common[.]cjs$/},()=>({path:"common",namespace:"shared-common"}));
        b.onLoad({filter:/.*/,namespace:"shared-common"},()=>({contents:"module.exports=officialHarness;",loader:"js"}));
      }};
      const plugins=[shared,harness];
      if(/\bimport\s*\(/.test(text)){
        const loader=await loaderConfig.loaderBuild([],checkout);
        Object.assign(entries,loader.workers);
        plugins.push(loader.factoryPlugin(source));
      }
      const code=await config.entryFactory(source,".cjs",{plugins});
      factory=`function runCommonJS(officialHarness){
        const api=process.getBuiltinModule("module");
        const filename=${JSON.stringify(filename)};
        const mod=new api.Module(filename);
        mod.filename=filename;
        (function(exports,require,module,__filename,__dirname){${code}\n})
          .call(mod.exports,mod.exports,api.createRequire(filename),mod,filename,${JSON.stringify(sourceDir)});
        mod.loaded=true;
      }`;
    }
    const banner=Object.keys(entries).length?{js:"// cavetto-workers "+JSON.stringify(entries)
      .replaceAll("\u2028","\\u2028").replaceAll("\u2029","\\u2029")}:undefined;
    const header=factory?{js:(banner?.js??"")+"\n"+factory}:banner;
    const bundle = {...config.base,stdin:{resolveDir:here,contents},outfile,define,...(header?{banner:header}:{}),
      plugins:[harness,config.app]};
    const sourceMaps = !esm && (cjsFixtures.size>0 || (text.includes("__filename") && text.includes(".stack")) || text.includes(".assert.ok("));
    if (esm) {
      // Resolve ESM and top-level await together, then run the self-contained
      // entry in an async scope on the classic-script host.
      const {outputFiles} = await build({...bundle, format:"esm",write:false});
      const [file] = outputFiles;
      if (!file || outputFiles.length !== 1) throw Error("Expected a single bundled entry");
      writeFileSync(outfile, "(async () => {\n"+file.text+"\n})();");
    } else if (sourceMaps) {
      // Keep stack locations consistent with the guest's virtual __filename.
      // Remap the upstream entry and fixture paths, retaining generated mappings.
      const {outputFiles} = await build({...bundle,write:false,sourcemap:"external",sourcesContent:false,
        ...(cjsFixtures.size ? {banner:{js:"(()=>{ let resolveFixture; const require=id=>resolveFixture(id);"},footer:{js:"})();"}} : {})});
      const js = outputFiles.find(file=>file.path===outfile);
      const data = outputFiles.find(file=>file.path===outfile+".map");
      if (!js || !data) throw Error("Expected a bundled entry and source map");
      const map = JSON.parse(data.text) as {sources:string[]};
      map.sources = map.sources.map(src=>resolve(dirname(outfile),src)===resolve(source)?filename:cjsFixtures.get(resolve(dirname(outfile),src))??src);
      const payload = Buffer.from(JSON.stringify(map)).toString("base64");
      writeFileSync(outfile,js.text+"\n//# sourceMappingURL=data:application/json;base64,"+payload+"\n");
    } else await build(bundle);
    const clusterSupervisor=test==="cluster-fork-windowsHide";
    const clusterEntry=!clusterSupervisor && (test.startsWith("cluster-") || test==="diagnostics-channel-process") && text.includes("cluster.fork");
    // Provision the literal child programs before launching the upstream
    // test. Only complete, predeclared argv arrays can select these bundles.
    const childDiagnostics=test==="diagnostics-channel-child-process";
    const commands=childDiagnostics?[["-e","process.exit(0)"]]
      :test==="assert-esm-cjs-message-verify"?[
        ["--input-type","commonjs","--eval",'const assert = require("assert");\nassert.ok(0 === 2);\n'],
        ["--input-type","module","--eval",'import assert from "assert";\nassert.ok(0 === 2);\n'],
      ]:test==="timers-interval-promisified"?[
        ["-pe","const assert = require('assert');" +
          'const interval = require(\'timers/promises\')' +
          '.setInterval(1000, null, { ref: false });' +
          'interval[Symbol.asyncIterator]().next()' +
          '.then(assert.fail)'],
      ]:test==="timers-timeout-promisified"?[
        ["-pe",'const assert = require(\'assert\');' +
          'require(\'timers/promises\').setTimeout(1000, null, { ref: false }).' +
          'then(assert.fail)'],
      ]:test==="timers-immediate-promisified"?[
        ["-pe","const assert = require('assert');" +
          'require(\'timers/promises\').setImmediate(null, { ref: false }).' +
          'then(assert.fail)'],
      ]:[];
    const timerWarning=test==="timers-negative-duration-warning"||test==="timers-nan-duration-warning";
    const table=timerWarning||commands.length?join(dir,name+".programs.json"):undefined;
    if (table && timerWarning) {
      // These upstream tests run their own packaged main with one of three literal arguments.
      const source=readFileSync(outfile,"utf8");
      const children=["timeout","interval","refresh"].map(mode=>[[filename,mode],source]);
      writeFileSync(table,JSON.stringify([filename,children]));
    } else if (table) {
      writeFileSync(table,JSON.stringify(await programs.compilePrograms(filename,commands)));
    }
    // A real inherited terminal is required on both sides. Never simulate a TTY.
    const terminal = process.platform === "linux" && process.stderr.isTTY &&
      (test === "util-styletext" || test === "util-styletext-hex");
    const run = spawnSync(binary,[join(here,"dist/bootstrap.js"),outfile,data,
      ...(terminal ? ["--node-compat-terminal"] : [])], {
      stdio: terminal ? ["pipe","pipe","inherit"] : "pipe",
      env:{...process.env,...tls,BENCH_DENY:"1",BENCH_APP_FILES:"1",
        BENCH_NODE_PROGRAMS:table,
        // Register the absent executable in the private fixture directory.
        // This exercises a genuine failed lookup after the command grant.
        BENCH_FIXED_COMMANDS:childDiagnostics?JSON.stringify({
          "does-not-exist":[join(dir,"does-not-exist"),[]],
        }):undefined,
        BENCH_EXEC_ARGV:(permissionExec ? flags.includes("--allow-child-process")
          : ["process-execve","process-execve-on-exit","process-execve-socket"].includes(test))
          ? JSON.stringify([filename,"replaced"]) : undefined,
        BENCH_CREDENTIALS:["process-euid-egid","process-uid-gid","process-initgroups","process-setgroups"].includes(test)?"1":"0",
        BENCH_SOURCE_MAPS:sourceMaps?"1":undefined,
        BENCH_CLUSTER_PRIMARY:clusterSupervisor?"1":"0",
        BENCH_CLUSTER_LISTEN:clusterEntry && test.startsWith("cluster-")?"1":"0",
        BENCH_CLUSTER:clusterEntry?"1":"0",
        BENCH_DRIVER:childFixture?"official-parent":process.env.BENCH_DRIVER,
        BENCH_NODE_ENTRY_ARGV:childFixture?JSON.stringify([childFixture]):clusterSupervisor?JSON.stringify([filename,"--cluster"]):clusterEntry?JSON.stringify([filename]):test==="fastutf8stream-flush-mocks"?JSON.stringify([filename,"child-stdout"]):
          (test==="fs-write-stream-patch-open" || test==="worker-process-env")?JSON.stringify([filename,"child"]):undefined,
        BENCH_UNIX_BINDINGS:test==="net-boundsocket" ? JSON.stringify([
          ...["addr","server","src","dst","reconnect","reconnect-src"].map(suffix=>"/official-tmp/node.sock-"+suffix),
          "\0node-test-boundsocket.{pid}",
        ]) : undefined,
        BENCH_DNS_HOSTS:test.startsWith("net-") ? "localhost" : process.env.BENCH_DNS_HOSTS,
        BENCH_UDP_LOCAL:test.startsWith("dgram-") ? "1" : "0",
        BENCH_TEST_IPV6:(test.startsWith("dgram-") || test==="net-boundsocket") && hasIPv6 ? "1" : "0",
        BENCH_OFFICIAL_LISTEN:((clusterEntry && test.startsWith("cluster-")) || tls.BENCH_SERVER_CERT || test === "process-execve-socket" || test === "net-server-blocklist" || test === "stream-destroy" || test.startsWith("http-") || test.startsWith("https-") || test.startsWith("http2-compat-") || test.startsWith("http2-respond-file") || headerListeners.has(test) || test === "process-beforeexit" || test === "process-getactiveresources-track-active-handles" || test === "runner-root-after-with-refed-handles" || test === "timers-unrefed-in-callback" || test.startsWith("net-")) ? "1" : "0"},encoding:"utf8",timeout:5000,
    });
    const line = run.stdout.match(/^result=(\{.*\})$/m)?.[1];
    const result = line ? JSON.parse(line) : {};
    const ref = reference.status !== 0 ? "FAIL" : /#\s*skip/i.test(referenceOutput) ? "SKIP" : "PASS";
    const verdict = run.error?.message.includes("ETIMEDOUT") ? "TIMEOUT" : run.status === 0 ? result.verdict ?? "FAIL" : "FAIL";
    if (verdict !== "PASS" || ref !== "PASS") failures++;
    const refReason = ref === "SKIP" ? referenceOutput.slice(0,400) : ref === "FAIL" ? [reference.error?.message, "status=" + reference.status, "signal=" + reference.signal, referenceOutput.slice(0,400)].filter(Boolean).join(" ") : undefined;
    console.log(JSON.stringify({name,ref,verdict,reason:refReason ?? result.error ?? result.reason ?? run.error?.message ?? run.stderr?.slice(-250) ?? ""}));
  }
} finally { rmSync(dir,{recursive:true,force:true}); }
if (failures) process.exitCode = 1;
