//! A worker taking a command owns its completion. Until then the queue
//! must return an explicit negative receipt on rejection or cancellation.
use crate::JsCmd;
use std::sync::mpsc;

pub(super) fn native_input(command: &JsCmd) -> bool {
    matches!(
        command,
        JsCmd::NativeEdit { .. }
            | JsCmd::WindowFocus { .. }
            | JsCmd::DispatchEvents {
                native: true,
                reply: None,
                ..
            }
    )
}

pub(crate) fn cancel(command: JsCmd, reason: &str) {
    fn reject<T>(reply: mpsc::Sender<Result<T, String>>, message: &str) {
        // These are unbounded reply channels. A departed caller is harmless.
        let _ = reply.send(Err(message.into()));
    }

    match command {
        JsCmd::WindowFocus { .. } | JsCmd::RangeObservation { .. } => {}
        JsCmd::UpdateLifecycle { reply, .. } => reject(reply, reason),
        JsCmd::ReadLifecycle { reply, .. } => reject(reply, reason),
        #[cfg(feature = "node-compat")]
        JsCmd::NodeReady(_) => {}
        JsCmd::StorageChanged => {}
        JsCmd::FrameworkInvoke(request) => request.reject(reason),
        #[cfg(feature = "devtools")]
        JsCmd::TracedInput { reply, .. } => reject(reply, reason),
        JsCmd::DispatchEvents {
            reply: Some(reply), ..
        }
        | JsCmd::SetBreakpoint { reply, .. }
        | JsCmd::RemoveHostOverride { reply, .. } => reject(reply, reason),
        JsCmd::RunMatchedInit { reply } => reject(reply, reason),
        JsCmd::RunMatchedStep { reply, .. } => reject(reply, reason),
        JsCmd::HotReload { reply, .. } => reject(reply, reason),
        JsCmd::EvalSource { reply, .. } => reject(reply, reason),
        JsCmd::ReadProviders { reply, .. }
        | JsCmd::EditProvider { reply, .. }
        | JsCmd::DispatchStoreAction { reply, .. }
        | JsCmd::InstallHostOverride { reply, .. }
        | JsCmd::StorageUsage { reply }
        | JsCmd::StorageCleanup { reply, .. }
        | JsCmd::StorageExportHome { reply, .. }
        | JsCmd::StorageUninstall { reply, .. } => reject(reply, reason),
        JsCmd::DispatchEvents { reply: None, .. }
        | JsCmd::NativeEdit { .. }
        | JsCmd::WindowFind { .. }
        | JsCmd::DebugSync
        | JsCmd::ControlAttached(_) => {}
    }
}
