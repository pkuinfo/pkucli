//! 掉线后的重试规则与输出脱敏
//!
//! 各服务 CLI 发现会话失效时会静默重新登录一次再重试，但**写操作从不重发**：预约、取消、提交、
//! 发短信、收藏、发消息……掉线时可能已经生效，也可能没有，自动重发就可能做两次。写操作遇到掉线
//! 只清掉本地会话，返回 [`write_not_resent`]，让用户重新登录后自己再运行一次。读操作可以重试一次。

use anyhow::anyhow;
use reqwest::Method;
use serde_json::Value;

/// GET / HEAD / OPTIONS 以外的方法都算写操作
pub fn is_write_method(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// 写操作遇到会话失效时的错误（调用方先清掉本地会话）
pub fn write_not_resent(service: &str, login_cmd: &str) -> anyhow::Error {
    anyhow!(
        "{service}会话已失效。为避免重复提交，这次操作没有自动重发；请先运行 `{login_cmd}` 重新登录，确认结果后再重新运行这条命令"
    )
}

/// 名字像会话凭证 / 身份标识的字段：`--json` 原样输出服务端数据前删掉
pub fn is_secret_key(key: &str) -> bool {
    let k: String = key
        .chars()
        .filter(|c| *c != '_' && *c != '-')
        .flat_map(char::to_lowercase)
        .collect();
    k.contains("token")
        || k.contains("sessionkey")
        || k.contains("sessionid")
        || k.contains("cookie")
        || k.contains("password")
        || k.contains("secret")
        || k == "sid"
        || k == "personid"
        || k == "jsessionid"
}

/// 递归删除 [`is_secret_key`] 命中的字段
pub fn scrub_secrets(v: &Value) -> Value {
    match v {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| !is_secret_key(k))
                .map(|(k, x)| (k.clone(), scrub_secrets(x)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(scrub_secrets).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn write_methods() {
        assert!(!is_write_method(&Method::GET));
        assert!(!is_write_method(&Method::HEAD));
        assert!(!is_write_method(&Method::OPTIONS));
        assert!(is_write_method(&Method::POST));
        assert!(is_write_method(&Method::PUT));
        assert!(is_write_method(&Method::PATCH));
        assert!(is_write_method(&Method::DELETE));
    }

    #[test]
    fn write_error_names_the_login_command() {
        let e = write_not_resent("班车预约", "shuttle login -p").to_string();
        assert!(e.contains("没有自动重发"));
        assert!(e.contains("`shuttle login -p`"));
    }

    #[test]
    fn scrubs_secret_fields_recursively() {
        let v = json!({
            "id": 1,
            "sid": "S",
            "personId": "2600000001",
            "person_id": "2600000001",
            "sessionKey": "K",
            "access_token": "T",
            "x": [{ "Token": "T", "name": "张三" }],
            "inside": { "JSESSIONID": "J", "keep": true }
        });
        assert_eq!(
            scrub_secrets(&v),
            json!({ "id": 1, "x": [{ "name": "张三" }], "inside": { "keep": true } })
        );
    }

    #[test]
    fn keeps_ordinary_fields() {
        for k in [
            "id",
            "sqxxid",
            "side",
            "consider",
            "status",
            "appointment_id",
        ] {
            assert!(!is_secret_key(k), "{k}");
        }
    }
}
