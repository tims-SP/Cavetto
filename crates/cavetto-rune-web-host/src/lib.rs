//! Spec: docs/specs/runtime-and-core.md (CON-WASI-WORKER, CTR-SPIDERMONKEY-RUNTIME)
//! Bind one Rune page on the UI thread to independent SpiderMonkey WASI Workers.
//! Worker commands and native input share the same immutable Scene publications.

#[cfg(target_arch = "wasm32")]
mod motion;

#[cfg(target_arch = "wasm32")]
mod page;

pub fn web_host_wasm_target_triple() -> &'static str {
    "wasm32-unknown-unknown"
}

pub fn web_ui_backend_identity() -> cavetto_scene_mutation::ui_backend::UiBackendIdentity {
    cavetto_scene_mutation::ui_backend::UiBackendIdentity {
        backend_id: "rune".into(),
        implementation: "cavetto-rune-web-host".into(),
        backend_label: "web-rune-wasm32".into(),
        supports_offscreen_capture: false,
        supports_window_loop: true,
        platform_os: "web".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_reports_wasm_target_triple_and_backend_identity() {
        assert_eq!(web_host_wasm_target_triple(), "wasm32-unknown-unknown");
        let id = web_ui_backend_identity();
        assert_eq!(id.backend_id, "rune");
        assert!(id.supports_window_loop);
        assert_eq!(id.platform_os, "web");
        assert!(!id.supports_offscreen_capture);
    }
}
