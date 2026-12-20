// Spec: docs/specs/node-compat.md
//! Node `module.stripTypeScriptTypes` text transform backed by SWC.
//! Only returns JavaScript text and an optional map; nothing is compiled or evaluated.
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const STACK: usize = 16 * 1024 * 1024;

fn run(code: String, transform: bool, source_map: bool) -> Value {
    use swc_common::{
        errors::{DiagnosticBuilder, Emitter, Handler, HANDLER},
        sync::Lrc,
        Globals, SourceMap, GLOBALS,
    };
    let options = match serde_json::from_value(json!({
        "mode": if transform { "transform" } else { "strip-only" },
        "sourceMap": source_map,
        // Amaro 1.1.11 defaults (src/transform.ts)
        "deprecatedTsModuleAsError": true,
        "transform": {
            "verbatimModuleSyntax": true,
            "nativeClassProperties": true,
            "noEmptyExport": true,
            "importNotUsedAsValues": "preserve",
        },
    })) {
        Ok(options) => options,
        Err(error) => {
            return json!({"error": "ERR_INVALID_TYPESCRIPT_SYNTAX", "message": error.to_string()})
        }
    };
    #[derive(Clone, Default)]
    struct FirstDiagnostic(Arc<Mutex<Option<String>>>);

    impl Emitter for FirstDiagnostic {
        fn emit(&mut self, db: &mut DiagnosticBuilder<'_>) {
            let message = db
                .message
                .iter()
                .map(|m| m.0.as_str())
                .collect::<String>();
            if let Ok(mut first) = self.0.lock() {
                if first.is_none() {
                    *first = Some(message);
                }
            }
        }
    }

    GLOBALS.set(&Globals::new(), || {
        let cm: Lrc<SourceMap> = Default::default();
        let first = FirstDiagnostic::default();
        let emitter_first = first.0.clone();
        let handler = Handler::with_emitter(true, false, Box::new(first));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            HANDLER.set(&handler, || {
                swc_ts_fast_strip::operate(&cm, &handler, code, options)
            })
        }));
        match result {
            Ok(Ok(output)) => json!({"code": output.code, "map": output.map}),
            Ok(Err(error)) => {
                let message = emitter_first
                    .lock()
                    .ok()
                    .and_then(|first| first.clone())
                    .unwrap_or(error.message);
                let code = match error.code {
                    swc_ts_fast_strip::ErrorCode::UnsupportedSyntax => "ERR_UNSUPPORTED_TYPESCRIPT_SYNTAX",
                    swc_ts_fast_strip::ErrorCode::InvalidSyntax => "ERR_INVALID_TYPESCRIPT_SYNTAX",
                    _ => "ERR_INVALID_TYPESCRIPT_SYNTAX",
                };
                json!({"error": code, "message": message})
            }
            Err(_) => json!({"error": "ERR_INVALID_TYPESCRIPT_SYNTAX", "message": "TypeScript parser stack exhausted"}),
        }
    })
}

pub(super) fn strip(a: &Value) -> Result<Value, String> {
    let code = a[0]
        .as_str()
        .ok_or("ERR_INVALID_ARG_TYPE: code must be a string")?
        .to_owned();
    let transform = a[1]
        .as_bool()
        .ok_or("ERR_INVALID_ARG_TYPE: transform must be a boolean")?;
    let source_map = a[2]
        .as_bool()
        .ok_or("ERR_INVALID_ARG_TYPE: sourceMap must be a boolean")?;
    let worker = std::thread::Builder::new()
        .name("node-strip-types".into())
        .stack_size(STACK)
        .spawn(move || run(code, transform, source_map))
        .map_err(|_| "EOOM: cannot start TypeScript parser".to_string())?;
    worker
        .join()
        .map_err(|_| "EIO: TypeScript parser stopped".to_string())
}
