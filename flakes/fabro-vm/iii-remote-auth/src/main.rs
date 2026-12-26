use iii_sdk::{InitOptions, RegisterFunction, WorkerIdentityMode, register_worker};
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf};
use subtle::ConstantTimeEq;

fn authorized(input: &Value, token: &str) -> bool {
    !token.is_empty()
        && input["headers"]["authorization"]
            .as_str()
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|value| bool::from(value.as_bytes().ct_eq(token.as_bytes())))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(env::var_os("CREDENTIALS_DIRECTORY").ok_or("missing credentials")?);
    let token = fs::read_to_string(path.join("token"))?.trim().to_owned();
    if token.len() < 32 || !token.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err("expected a random alphanumeric bearer token of at least 32 characters".into());
    }

    let namespaces: Value = serde_json::from_str(&env::var("III_REMOTE_NAMESPACES")?)?;
    let client = register_worker(
        &env::var("III_URL")?,
        InitOptions {
            namespace: Some("default".into()),
            identity: WorkerIdentityMode::Explicit,
            ..Default::default()
        },
    );
    // Engine hooks cannot invoke private worker functions; these are not
    // observable or on the remote listener's allowlist.
    client.register_function(
        "remote-auth::authorize",
        RegisterFunction::new(move |input: Value| -> Result<Value, iii_sdk::Error> {
            if !authorized(&input, &token) {
                return Err("unauthorized".into());
            }
            Ok(json!({
                "namespaces": namespaces,
                "allow_function_registration": false,
            }))
        })
        .observable(false),
    );
    client.register_function(
        "remote-auth::deny-observer",
        RegisterFunction::new(|_: Value| -> Result<Value, iii_sdk::Error> {
            Err("observer registration is disabled".into())
        })
        .observable(false),
    );
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_the_exact_bearer_header_and_nonempty_token() {
        let headers = |value| json!({"headers": {"authorization": value}});
        assert!(authorized(&headers("Bearer abc"), "abc"));
        assert!(!authorized(&headers("Bearer abd"), "abc"));
        assert!(!authorized(&headers("abc"), "abc"));
        assert!(!authorized(&headers("Bearer abc "), "abc"));
        assert!(!authorized(&headers("Bearer "), ""));
        assert!(!authorized(
            &json!({"query_params": {"token": ["abc"]}}),
            "abc"
        ));
    }
}
