use crate::{storage::ARTICLE_LIMIT, Runtime, Target};
use serde_json::json;

pub(super) struct Plan {
    pub(super) name: String,
    pub(super) success_status: u16,
    pub(super) conflict_statuses: Vec<u16>,
}

pub(super) fn plan(
    runtime: &mut Runtime,
    target: Target,
    sha256: &str,
    bytes: usize,
    purpose: &str,
) -> Result<Plan, String> {
    if !(1..=ARTICLE_LIMIT).contains(&bytes)
        || sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err("invalid Files WebDAV article".into());
    }

    let (method, success_status, conflict_statuses): (&str, u16, Vec<u16>) = match purpose {
        "create" => ("PUT", 201, vec![409, 412]),
        "readback" | "verify" => ("GET", 200, Vec::new()),
        _ => return Err("invalid Files WebDAV purpose".into()),
    };

    let protocol = runtime
        .message(target, &json!({"type": "files_webdav_protocol"}))
        .map_err(|_| "Files WebDAV protocol unavailable".to_string())?;
    if protocol != json!({"version": 1}) {
        return Err("unsupported Files WebDAV protocol".into());
    }

    let reply = runtime
        .message(
            target,
            &json!({
                "type": "files_webdav",
                "value": {
                    "sha256": sha256,
                    "bytes": bytes,
                    "purpose": purpose
                }
            }),
        )
        .map_err(|_| "Files WebDAV plan unavailable".to_string())?;

    let name = format!("article-{}.txt", &sha256[..16]);
    let mut expected = json!({
        "version": 1,
        "name": name,
        "method": method,
        "timeoutMs": 30000,
        "successStatus": success_status
    });
    if purpose == "create" {
        expected["contentType"] = json!("text/plain;charset=UTF-8");
        expected["ifNoneMatch"] = json!("*");
        expected["conflictStatuses"] = json!(conflict_statuses);
    }
    if reply != expected {
        return Err("invalid Files WebDAV plan".into());
    }

    Ok(Plan {
        name,
        success_status,
        conflict_statuses,
    })
}
