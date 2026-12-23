//! Spec: docs/specs/dev-runtime-control-plane.md.
//! Check the entire selection before forwarding a privileged storage operation.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

type Invalid = (&'static str, String, bool);

fn invalid(message: impl ToString) -> Invalid {
    ("INVALID_ARGUMENT", message.to_string(), false)
}

fn parse<'a, T: Deserialize<'a>>(params: &'a Value) -> Result<T, Invalid> {
    if !params.is_object() {
        return Err(invalid("expected storage options as an object"));
    }
    T::deserialize(params).map_err(invalid)
}

// An omitted RPC params field is null. MCP also forwards its envelope
// leaseEpoch in the arguments. Neither is a storage selection.
pub(super) fn no_options(params: &Value, lease_epoch: Option<u64>) -> Result<(), Invalid> {
    if params.is_null()
        || params.as_object().is_some_and(|options| {
            options.iter().all(|(key, value)| {
                key == "leaseEpoch" && lease_epoch.is_some() && value.as_u64() == lease_epoch
            })
        })
    {
        return Ok(());
    }
    Err(invalid("this storage operation takes no options"))
}

// Match cavetto-core's package::validate_app, including bundled IDs.
fn app_id(app: &str) -> Result<(), Invalid> {
    const MAX_APP_BYTES: usize = 128;
    if app.is_empty()
        || app.len() > MAX_APP_BYTES
        || !app.as_bytes()[0].is_ascii_alphanumeric()
        || !app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(invalid("invalid app id"));
    }
    Ok(())
}

fn all_caches() -> &'static str {
    "all_caches"
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cleanup<'a> {
    #[serde(default = "all_caches")]
    pub scope: &'a str,
    pub app: Option<&'a str>,
}

pub(super) fn cleanup(params: &Value) -> Result<Cleanup<'_>, Invalid> {
    let options: Cleanup<'_> = parse(params)?;
    if let Some(app) = options.app {
        app_id(app)?;
    }
    match options.scope {
        "system_caches" | "system" | "all_caches" | "caches" if options.app.is_some() => Err(
            invalid("an app filter requires app_caches or retained_app_sandbox"),
        ),
        "retained_app_sandbox" | "retained" if options.app.is_none() => {
            Err(invalid("retained_app_sandbox requires an app"))
        }
        "system_caches"
        | "system"
        | "all_caches"
        | "caches"
        | "app_caches"
        | "apps"
        | "retained_app_sandbox"
        | "retained" => Ok(options),
        _ => Err(invalid("unknown cleanup scope")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Export<'a> {
    #[serde(alias = "destDir")]
    pub dest_dir: &'a str,
    pub paths: Option<Vec<String>>,
}

pub(super) fn export(params: &Value) -> Result<Export<'_>, Invalid> {
    let options: Export<'_> = parse(params)?;
    if options.dest_dir.trim().is_empty() || options.dest_dir.contains('\0') {
        return Err(invalid("expected a nonempty destination without NUL"));
    }
    if let Some(paths) = &options.paths {
        // Home exports publish one file at a time. Reject aliases before
        // trimming or Path::components could collapse them onto another file.
        let mut seen = HashSet::new();
        for path in paths {
            if !valid_home_path(path) {
                return Err(invalid("expected a relative Cavetto Home file path"));
            }
            if !seen.insert(path) {
                return Err(invalid("duplicate Cavetto Home file path"));
            }
        }
    }
    Ok(options)
}

fn valid_home_path(path: &str) -> bool {
    // Keep the depth bound of cavetto-core::storage::validate_relative_home_path.
    const MAX_HOME_DEPTH: usize = 6;
    path == path.trim()
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path.split('/').enumerate().all(|(i, part)| {
            i < MAX_HOME_DEPTH
                && !part.trim().is_empty()
                && !part.starts_with('.')
                && !matches!(part.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..])
        })
}

fn retain() -> &'static str {
    "retain"
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Uninstall<'a> {
    pub app: &'a str,
    #[serde(default = "retain")]
    pub level: &'a str,
}

pub(super) fn uninstall(params: &Value) -> Result<Uninstall<'_>, Invalid> {
    let options: Uninstall<'_> = parse(params)?;
    app_id(options.app)?;
    match options.level {
        "retain" | "retain_app_data" | "retain-app-data" | "delete_app_data"
        | "delete-app-data" | "delete" => Ok(options),
        _ => Err(invalid("unknown uninstall level")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_absent_options_use_defaults_and_an_empty_list_stays_empty() {
        assert_eq!(cleanup(&json!({})).unwrap().scope, "all_caches");
        assert_eq!(
            cleanup(&json!({"scope":"apps","app":null})).unwrap().app,
            None
        );
        assert_eq!(
            cleanup(&json!({"scope":"retained","app":"x"})).unwrap().app,
            Some("x")
        );
        assert_eq!(uninstall(&json!({"app":"x"})).unwrap().level, "retain");
        assert_eq!(
            export(&json!({"dest_dir":"dest","paths":null}))
                .unwrap()
                .paths,
            None
        );
        assert_eq!(
            export(&json!({"destDir":"dest","paths":[]})).unwrap().paths,
            Some(vec![])
        );
    }
}
