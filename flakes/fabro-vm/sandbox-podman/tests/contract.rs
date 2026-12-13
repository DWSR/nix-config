//! Independent fixtures for the pinned iii sandbox contract. These state the wire
//! the engine and callers exchange, so a shape or default change fails here instead
//! of on a live binding.

use sandbox_podman::wire as wire;
use serde_json::json;

/// The wire is the contract: deserialize the fixture, serialize it back, and compare
/// against the expected JSON, so a default shows up as a real field.
macro_rules! assert_round_trip {
    ($ty:ty, $json:tt) => {
        assert_round_trip!($ty, $json, $json);
    };
    ($ty:ty, $input:tt, $expected:tt) => {{
        let typed: $ty =
            serde_json::from_value(json!($input)).expect(concat!(stringify!($ty), " deserializes"));
        let out = serde_json::to_value(&typed).expect(concat!(stringify!($ty), " serializes"));
        assert_eq!(out, json!($expected), stringify!($ty));
    }};
}

macro_rules! round_trips {
    ($($ty:ty, $input:tt $(, $expected:tt)?;)+) => {
        $(assert_round_trip!($ty, $input $(, $expected)?);)+
    };
}

fn channel_ref() -> serde_json::Value {
    json!({ "channel_id": "chan-1", "access_key": "key-1", "direction": "read" })
}

#[test]
fn the_discovered_catalog_is_the_pinned_sixteen_in_registration_order() {
    let suffixes: Vec<&str> = wire::OPERATIONS.iter().map(|op| op.suffix).collect();
    assert_eq!(
        suffixes,
        [
            "create", "exec", "stop", "list", "catalog::list", "run", "fs::ls", "fs::stat",
            "fs::mkdir", "fs::rm", "fs::chmod", "fs::mv", "fs::grep", "fs::sed", "fs::write",
            "fs::read",
        ]
    );
    for op in wire::OPERATIONS {
        assert_eq!(op.public_id(), format!("sandbox::{}", op.suffix));
        assert!(!op.description.is_empty(), "{} has no description", op.suffix);
    }

    assert_eq!(
        wire::adapter_function_id("sandbox-podman", "sandbox::fs::read"),
        "sandbox-podman::fs::read"
    );
    assert_eq!(
        wire::adapter_function_id("sandbox-podman", "fs::read"),
        "sandbox-podman::fs::read"
    );
    assert_eq!(
        wire::adapter_function_id("sandbox-podman", wire::ADAPTER_INFO_SUFFIX),
        "sandbox-podman::adapter::info"
    );

    for accepted in ["sandbox-podman", "podman-sandbox", "a1"] {
        assert!(wire::is_valid_adapter_name(accepted), "{accepted}");
    }
    // `sandbox` would forward the `sandbox::` prefix to the engine's own router.
    for rejected in ["", "sandbox", "Sandbox", "sandbox_podman", "a::b", "a b"] {
        assert!(!wire::is_valid_adapter_name(rejected), "{rejected}");
    }
}

#[test]
fn adapter_info_announces_contract_1_2_and_the_bound_adapter() {
    let info = wire::AdapterInfo {
        adapter: "sandbox-podman".into(),
        adapter_version: "0.1.0".into(),
        contract: wire::ContractVersion::CURRENT,
        features: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(&info).unwrap(),
        json!({ "adapter": "sandbox-podman", "adapter_version": "0.1.0",
                "contract": { "major": 1, "minor": 2 } }),
        "an adapter with no extra capability advertises no features field"
    );

    // The router fills `contract` even when no adapter is bound, so it is required.
    let router: wire::RouterInfo = serde_json::from_value(json!({
        "adapter": "sandbox-podman",
        "namespace": "podman-sandbox",
        "contract": { "major": 1, "minor": 2 },
    }))
    .unwrap();
    assert!(router.info.is_none());
    assert_eq!(
        serde_json::to_value(&router).unwrap(),
        json!({ "adapter": "sandbox-podman", "namespace": "podman-sandbox",
                "contract": { "major": 1, "minor": 2 }, "info": null })
    );
}

#[test]
fn env_accepts_both_shapes_and_normalises_a_map_in_key_order() {
    let listed: wire::EnvShape = serde_json::from_value(json!(["A=1", "B=2"])).unwrap();
    assert_eq!(listed.into_kv_vec().unwrap(), ["A=1", "B=2"]);

    let mapped: wire::EnvShape = serde_json::from_value(json!({ "B": "2", "A": "1" })).unwrap();
    assert_eq!(mapped.into_kv_vec().unwrap(), ["A=1", "B=2"]);

    // An omitted env is the empty vec, not a missing field.
    let omitted: wire::CreateRequest = serde_json::from_value(json!({ "image": "python" })).unwrap();
    assert_eq!(omitted.env.into_kv_vec().unwrap(), Vec::<String>::new());

    let invalid: wire::EnvShape =
        serde_json::from_value(json!({ "A": "1", "bad name": "2" })).unwrap();
    let error = invalid.into_kv_vec().unwrap_err();
    assert!(error.contains("bad name"), "{error}");
    assert!(error.contains("[A-Za-z_][A-Za-z0-9_]*"), "{error}");
}

#[test]
fn write_and_read_bodies_are_discriminated_by_json_shape_not_by_a_tag() {
    let text: wire::WriteRequest = serde_json::from_value(json!({
        "sandbox_id": "s", "path": "/workspace/a", "content": "hi",
    }))
    .unwrap();
    match &text.content {
        Some(wire::WriteContent::Utf8(body)) => assert_eq!(body, "hi"),
        other => panic!("a bare string is inline UTF-8, got {other:?}"),
    }
    // Binary inline data must be named `content_b64`; it is not a content variant.
    let base64: wire::WriteRequest = serde_json::from_value(json!({
        "sandbox_id": "s", "path": "/workspace/a", "content_b64": "aGk=",
    }))
    .unwrap();
    assert!(base64.content.is_none());

    let stream: wire::WriteRequest = serde_json::from_value(json!({
        "sandbox_id": "s", "path": "/workspace/a", "content": channel_ref(),
    }))
    .unwrap();
    match &stream.content {
        Some(wire::WriteContent::Stream(reference)) => {
            assert_eq!(reference.channel_id, "chan-1");
            assert_eq!(serde_json::to_value(&reference.direction).unwrap(), json!("read"));
        }
        other => panic!("a channel object is a stream, got {other:?}"),
    }

    let inline: wire::ReadResponse = serde_json::from_value(json!({
        "content": channel_ref(), "size": 2, "mode": "0644", "mtime": 7, "body": "hi",
    }))
    .unwrap();
    assert_eq!(inline.body.as_deref(), Some("hi"));
    // A bodyless reply omits `body` instead of sending null.
    assert_round_trip!(
        wire::ReadResponse,
        { "content": channel_ref(), "size": 2, "mode": "0644", "mtime": 7 }
    );
}

#[test]
fn exec_carries_all_three_command_shapes() {
    let argv: wire::ExecRequest =
        serde_json::from_value(json!({ "sandbox_id": "s", "argv": ["node", "/w/app.js"] })).unwrap();
    assert_eq!(argv.argv, ["node", "/w/app.js"]);
    assert_eq!(argv.cmd, "");
    assert!(argv.args.is_empty());

    let cmd_and_args: wire::ExecRequest =
        serde_json::from_value(json!({ "sandbox_id": "s", "cmd": "node", "args": ["-v"] })).unwrap();
    assert_eq!(cmd_and_args.cmd, "node");
    assert_eq!(cmd_and_args.args, ["-v"]);

    let shell_line: wire::ExecRequest =
        serde_json::from_value(json!({ "sandbox_id": "s", "cmd": "node /w/app.js" })).unwrap();
    assert_eq!(shell_line.cmd, "node /w/app.js");
    assert!(shell_line.args.is_empty(), "the adapter shlex-splits this form");
}

#[test]
fn every_operation_request_round_trips_its_pinned_json() {
    round_trips!(
        wire::CreateRequest, { "image": "python" },
            { "image": "python", "cpus": null, "memory_mb": null, "name": null,
              "network": null, "idle_timeout_secs": null, "env": [] };
        wire::ExecRequest, { "sandbox_id": "s", "cmd": "node", "args": ["-v"], "timeout_ms": 10 },
            { "sandbox_id": "s", "cmd": "node", "args": ["-v"], "argv": [], "stdin": null,
              "env": [], "timeout_ms": 10, "workdir": null };
        wire::StopRequest, { "sandbox_id": "s" }, { "sandbox_id": "s", "wait": false };
        wire::ListRequest, {};
        wire::CatalogListRequest, {};
        wire::RunRequest, { "image": "python", "code": "print(1)", "lang": "python" },
            { "image": "python", "code": "print(1)", "lang": "python", "files": [], "env": [],
              "stdin": null, "timeout_ms": null, "keep_sandbox": false };
        wire::LsRequest, { "sandbox_id": "s", "path": "/w" };
        wire::StatRequest, { "sandbox_id": "s", "path": "/w/a" };
        wire::MkdirRequest, { "sandbox_id": "s", "path": "/w/d" },
            { "sandbox_id": "s", "path": "/w/d", "mode": "0755", "parents": false };
        wire::RmRequest, { "sandbox_id": "s", "path": "/w/a" },
            { "sandbox_id": "s", "path": "/w/a", "recursive": false };
        wire::ChmodRequest, { "sandbox_id": "s", "path": "/w/a", "mode": "0600" },
            { "sandbox_id": "s", "path": "/w/a", "mode": "0600", "uid": null, "gid": null,
              "recursive": false };
        wire::MvRequest, { "sandbox_id": "s", "src": "/w/a", "dst": "/w/b" },
            { "sandbox_id": "s", "src": "/w/a", "dst": "/w/b", "overwrite": false };
        wire::GrepRequest, { "sandbox_id": "s", "path": "/w", "pattern": "fn " },
            { "sandbox_id": "s", "path": "/w", "pattern": "fn ", "recursive": true,
              "ignore_case": false, "include_glob": [], "exclude_glob": [],
              "max_matches": 10_000, "max_line_bytes": 4096 };
        wire::SedRequest, { "sandbox_id": "s", "path": "/w", "pattern": "a", "replacement": "b" },
            { "sandbox_id": "s", "files": [], "path": "/w", "recursive": true,
              "include_glob": [], "exclude_glob": [], "pattern": "a", "replacement": "b",
              "regex": true, "first_only": false, "ignore_case": false };
        wire::WriteRequest, { "sandbox_id": "s", "path": "/w/a", "content": "hi" },
            { "sandbox_id": "s", "path": "/w/a", "mode": "0644", "parents": false,
              "content": "hi", "content_b64": null };
        wire::ReadRequest, { "sandbox_id": "s", "path": "/w/a" };
    );
}

#[test]
fn every_operation_result_round_trips_its_pinned_json() {
    let entry = json!({
        "name": "app.js", "is_dir": false, "size": 12, "mode": "0644",
        "mtime": 1_700_000_000, "is_symlink": false,
    });
    round_trips!(
        wire::CreateResponse, { "sandbox_id": "s", "image": "python" };
        wire::ExecResponse,
            { "stdout": "out", "stderr": "", "exit_code": 0, "timed_out": false,
              "duration_ms": 3, "success": true },
            { "stdout": "out", "stderr": "", "exit_code": 0, "timed_out": false,
              "duration_ms": 3, "success": true, "stdout_truncated": false,
              "stderr_truncated": false };
        wire::StopResponse, { "sandbox_id": "s", "stopped": true };
        wire::ListResponse, { "sandboxes": [{ "sandbox_id": "s", "image": "python",
            "age_secs": 4, "exec_in_progress": false, "exec_in_flight": 0, "exec_slots_free": 1,
            "stopped": false }] },
            { "sandboxes": [{ "sandbox_id": "s", "name": null, "image": "python", "age_secs": 4,
              "exec_in_progress": false, "exec_in_flight": 0, "exec_slots_free": 1,
              "stopped": false }] };
        wire::CatalogListResponse,
            { "images": [{ "name": "python", "oci_ref": "sha256:0", "kind": "custom" }] };
        // A one-shot run reclaims its sandbox, so the id is absent, not null.
        wire::RunResponse,
            { "stdout": "1", "stderr": "", "exit_code": 0, "timed_out": false,
              "duration_ms": 9, "success": true },
            { "stdout": "1", "stderr": "", "exit_code": 0, "timed_out": false,
              "duration_ms": 9, "success": true, "stdout_truncated": false,
              "stderr_truncated": false };
        wire::LsResponse, { "entries": [entry] };
        wire::StatResponse, entry;
        wire::MkdirResponse, { "created": true };
        wire::RmResponse, { "removed": true };
        wire::ChmodResponse, { "updated": 2 };
        wire::MvResponse, { "moved": true };
        // `file` is the older spelling of a path; a reply always says `path`.
        wire::GrepResponse, { "matches": [{ "file": "/w/a", "line": 1, "content": "fn " }],
            "truncated": false },
            { "matches": [{ "path": "/w/a", "line": 1, "content": "fn " }], "truncated": false };
        // A successful file omits `error` instead of sending null.
        wire::SedResponse, { "results": [{ "file": "/w/a", "replacements": 1, "success": true }],
            "total_replacements": 1 },
            { "results": [{ "path": "/w/a", "replacements": 1, "success": true }],
              "total_replacements": 1 };
        wire::WriteResponse, { "bytes_written": 2, "path": "/w/a" };
    );

    // A retained run reports the handle; a timeout reports no exit status.
    let retained: wire::RunResponse = serde_json::from_value(json!({
        "stdout": "", "stderr": "", "exit_code": null, "timed_out": true,
        "duration_ms": 20_000, "success": false, "sandbox_id": "s",
    }))
    .unwrap();
    assert_eq!(retained.exec.exit_code, None);
    assert!(retained.exec.timed_out);
    assert_eq!(retained.sandbox_id.as_deref(), Some("s"));
}

#[test]
fn error_envelope_carries_the_pinned_flat_fields() {
    let validation = wire::error_payload(wire::SandboxErrorCode::S001, "unknown option", None, None);
    assert_eq!(
        validation,
        json!({
            "type": "validation",
            "code": "S001",
            "message": "unknown option",
            "docs_url": "https://iii.dev/docs/creating-workers/sandboxes#S001",
            "retryable": false,
            "fix": null,
            "fix_note": null,
        })
    );

    let transient = wire::error_payload(
        wire::SandboxErrorCode::S218,
        "upload channel closed",
        Some(json!({ "retry": true })),
        Some("retry the write"),
    );
    assert_eq!(transient["type"], json!("transient"));
    assert_eq!(transient["retryable"], json!(true));
    assert_eq!(
        transient["docs_url"],
        json!("https://iii.dev/docs/creating-workers/sandboxes#S218")
    );
    assert_eq!(transient["fix"], json!({ "retry": true }));
    assert_eq!(transient["fix_note"], json!("retry the write"));

    // The SDK prefixes handler errors, so the code is recovered from the JSON.
    assert_eq!(
        wire::code_of(&format!("handler error: {validation}")),
        Some(wire::SandboxErrorCode::S001)
    );
    assert_eq!(wire::code_of(&validation.to_string()), Some(wire::SandboxErrorCode::S001));
    assert_eq!(wire::code_of("handler error: boom"), None);
    assert_eq!(wire::code_of(""), None);
}

#[test]
fn error_codes_keep_their_pinned_type_and_retryability() {
    use sandbox_podman::wire::SandboxErrorCode as Code;

    // Every code the design's error table produces, grouped by its pinned type.
    let cases: [(&str, &[Code]); 6] = [
        ("validation", &[Code::S001, Code::S002, Code::S003, Code::S004]),
        ("config", &[Code::S100, Code::S302, Code::S303, Code::S400]),
        ("internal", &[Code::S101]),
        ("transient", &[Code::S218, Code::S301]),
        (
            "filesystem",
            &[
                Code::S210, Code::S211, Code::S212, Code::S213, Code::S214, Code::S215,
                Code::S216, Code::S217,
            ],
        ),
        ("platform", &[Code::S300, Code::S304]),
    ];
    for (kind, codes) in cases {
        for code in codes {
            let name = code.as_str();
            assert_eq!(code.error_type(), kind, "{name}");
            assert_eq!(code.retryable(), kind == "transient", "{name}");
            assert_eq!(serde_json::to_value(code).unwrap(), json!(name));
            assert_eq!(serde_json::from_value::<Code>(json!(name)).unwrap(), *code);
        }
    }
}
