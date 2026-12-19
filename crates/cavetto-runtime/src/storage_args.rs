//! Spec: docs/specs/dev-runtime-control-plane.md.
//! Check the entire selection before forwarding a privileged storage operation.

use serde::Deserialize;
use serde_json::Value;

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

fn nonempty(s: &str) -> Result<(), Invalid> {
    if s.trim().is_empty() || s.contains('\0') {
        return Err(invalid("expected a nonempty name or path without NUL"));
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
        nonempty(app)?;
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
    nonempty(options.dest_dir)?;
    if let Some(paths) = &options.paths {
        for path in paths {
            nonempty(path)?;
        }
    }
    Ok(options)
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
    nonempty(options.app)?;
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
