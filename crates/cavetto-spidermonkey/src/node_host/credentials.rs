// Spec: docs/specs/node-compat.md

use std::ffi::CString;

use nix::errno::Errno;
use nix::unistd::{initgroups, setegid, seteuid, setgid, setgroups, setuid, Gid, Group, Uid, User};
use serde_json::{json, Value};

// Process-wide mutations are only available to a dedicated host entry.
// Validate the complete wire shape before resolving names or calling libc.

fn os_error(err: Errno) -> Value {
    let code = format!("{err:?}");
    json!({
        "code": code,
        "errno": err as i32,
        "message": format!("{err:?}, {}", err.desc()),
    })
}

fn raw_id(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .filter(|&n| n < u32::MAX as u64)
        .map(|n| n as u32)
}

fn resolve_user(value: &Value) -> Result<Uid, Value> {
    let id = match value {
        Value::String(s) => User::from_name(s).map_err(os_error)?.map(|entry| entry.uid),
        _ => raw_id(value).map(Uid::from_raw),
    };
    id.ok_or_else(|| unknown("User", value))
}

fn resolve_group(value: &Value) -> Result<Gid, Value> {
    let id = match value {
        Value::String(s) => Group::from_name(s)
            .map_err(os_error)?
            .map(|entry| entry.gid),
        _ => raw_id(value).map(Gid::from_raw),
    };
    id.ok_or_else(|| unknown("Group", value))
}

fn unknown(kind: &str, value: &Value) -> Value {
    json!({ "unknown": kind, "value": value })
}

fn credentials(name: &str, args: &[Value]) -> Result<(), Value> {
    let res = match name {
        "setuid" => setuid(resolve_user(&args[0])?),
        "seteuid" => seteuid(resolve_user(&args[0])?),
        "setgid" => setgid(resolve_group(&args[0])?),
        "setegid" => setegid(resolve_group(&args[0])?),
        "setgroups" => {
            let groups = args
                .iter()
                .map(resolve_group)
                .collect::<Result<Vec<_>, _>>()?;
            setgroups(&groups)
        }
        "initgroups" => {
            let user = &args[0];
            // Numeric uids require a passwd record. A supplied name is
            // handed to initgroups directly, including non-local accounts.
            let name = match user.as_str() {
                Some(name) => name.to_owned(),
                None => {
                    User::from_uid(resolve_user(user)?)
                        .map_err(os_error)?
                        .ok_or_else(|| unknown("User", user))?
                        .name
                }
            };
            let extra = resolve_group(&args[1])?;
            let c_name = CString::new(name).map_err(|_| unknown("User", user))?;
            initgroups(&c_name, extra)
        }
        _ => return Err(os_error(Errno::EINVAL)),
    };
    res.map_err(os_error)
}

pub(super) fn apply(name: &str, values: &Value) -> Result<Value, String> {
    let args = match values {
        Value::Array(arr) => arr,
        _ => return Err("credentials arguments must be an array".to_string()),
    };
    let expected = match name {
        "setuid" | "setgid" | "seteuid" | "setegid" => 1,
        "initgroups" => 2,
        "setgroups" => args.len(),
        _ => return Err("EINVAL: credential operation".into()),
    };
    if args.len() != expected
        || args
            .iter()
            .any(|v| !v.is_string() && !v.as_u64().is_some_and(|n| n <= u32::MAX as u64))
    {
        return Err("EINVAL: invalid credential arguments".into());
    }
    Ok(match credentials(name, args) {
        Ok(()) => Value::Null,
        Err(err) => err,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_array_arguments() {
        assert!(apply("setuid", &json!(1)).is_err());
        assert!(apply("setgroups", &json!("1")).is_err());
        assert!(apply("initgroups", &json!(null)).is_err());
    }

    #[test]
    fn rejects_wrong_arity() {
        assert!(apply("setuid", &json!([])).is_err());
        assert!(apply("setuid", &json!([1, 2])).is_err());
        assert!(apply("setgroups", &json!([4294967296u64])).is_err());
        assert!(apply("initgroups", &json!([1])).is_err());
        assert!(apply("initgroups", &json!([1, 2, 3])).is_err());
    }

    #[test]
    fn rejects_invalid_value_types() {
        assert!(apply("setuid", &json!([null])).is_err());
        assert!(apply("setuid", &json!([true])).is_err());
        assert!(apply("setuid", &json!([{}])).is_err());
        assert!(apply("setgroups", &json!([[1]])).is_err());
        assert!(apply("initgroups", &json!([{}, "root"])).is_err());
        assert!(apply("initgroups", &json!(["root", {}])).is_err());
    }

    #[test]
    fn rejects_unknown_operation() {
        assert!(apply("frobnicate", &json!([])).is_err());
    }

    #[test]
    fn unknown_credentials_reported() {
        let sentinel = json!(u32::MAX);
        assert_eq!(resolve_group(&sentinel), Err(unknown("Group", &sentinel)));
        assert_eq!(resolve_user(&sentinel), Err(unknown("User", &sentinel)));
    }
}
