set -eu
curl -fsSL https://static.crates.io/crates/mozjs/mozjs-0.29.1.crate -o mozjs.crate
sha256sum -c mozjs.sha256
tar xf mozjs.crate
sed -i '/^        InitSelfHostedCode(js_context/i\        assert!(crate::jsapi::UseInternalJobQueues(js_context.as_ptr()));' mozjs-0.29.1/src/rust.rs
