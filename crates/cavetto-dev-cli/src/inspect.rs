//! Spec: docs/specs/dev-runtime-control-plane.md (CON-DEV-RUNTIME).
use serde_json::{json, Value};

#[derive(clap::Args)]
pub(crate) struct Arguments {
    pub sub: String,
    pub target: Option<String>,
    /// First property or array item in an expanded handle (Runtime default: 0).
    #[arg(long)]
    pub offset: Option<usize>,
    /// Expanded page size (Runtime default: 50, clamped by Runtime to 1..100).
    #[arg(long)]
    pub limit: Option<usize>,
}
impl Arguments {
    pub(crate) fn request(&self) -> Result<(&'static str, Value), String> {
        if self.sub != "expand" && (self.offset.is_some() || self.limit.is_some()) {
            return Err("inspect pagination is only valid with expand".into());
        }
        match self.sub.as_str() {
            "catalog" => Ok(("inspect.catalog", json!({}))),
            "read" => Ok(("inspect.read", json!({"moduleId":self.target}))),
            "expand" => {
                let mut params = json!({"handleId":self.target});
                if let Some(offset) = self.offset {
                    params["offset"] = json!(offset);
                }
                if let Some(limit) = self.limit {
                    params["limit"] = json!(limit);
                }
                Ok(("inspect.expand", params))
            }
            "history" => Ok(("inspect.history", json!({"moduleId":self.target}))),
            other => Err(format!("unknown inspect subcommand '{other}'")),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    #[derive(Parser)]
    struct Driver {
        #[command(flatten)]
        args: Arguments,
    }
    #[test]
    fn expand_cli_passes_offset_and_limit_to_runtime() {
        let cli = Driver::try_parse_from(["cli", "expand", "h1", "--offset", "50", "--limit", "1"])
            .unwrap();
        assert_eq!(
            cli.args.request().unwrap(),
            (
                "inspect.expand",
                json!({"handleId":"h1","offset":50,"limit":1})
            )
        );
    }
    #[test]
    fn legacy_defaults_and_errors_are_unchanged() {
        let cli = Driver::try_parse_from(["cli", "expand", "h1"]).unwrap();
        assert_eq!(
            cli.args.request().unwrap(),
            ("inspect.expand", json!({"handleId":"h1"}))
        );
        assert!(Driver::try_parse_from(["cli", "expand", "h1", "--offset", "-1"]).is_err());
        assert_eq!(
            Driver::try_parse_from(["cli", "read", "m", "--limit", "1"])
                .unwrap()
                .args
                .request()
                .unwrap_err(),
            "inspect pagination is only valid with expand"
        );
        assert_eq!(
            Driver::try_parse_from(["cli", "unknown"])
                .unwrap()
                .args
                .request()
                .unwrap_err(),
            "unknown inspect subcommand 'unknown'"
        );
    }
}
