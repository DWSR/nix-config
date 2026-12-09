//! Independent contract fixtures for the pinned iii sandbox 1.2 wire shapes.
//!
//! The fixtures are written from the pinned `operation_schemas.json`,
//! `wire_examples.json`, and `sandbox_error_codes.json`; they do not reuse the
//! implementation's constants. Drift in an operation id, field name, default,
//! input alternative, success shape, or error payload fails here.

use sandbox_podman::wire::*;
use serde_json::{json, Value};

/// The sixteen ephemeral suffixes in the daemon's registration order.
const PINNED_OPERATION_SUFFIXES: [&str; 16] = [
    "create",
    "exec",
    "stop",
    "list",
    "catalog::list",
    "run",
    "fs::ls",
    "fs::stat",
    "fs::mkdir",
    "fs::rm",
    "fs::chmod",
    "fs::mv",
    "fs::grep",
    "fs::sed",
    "fs::write",
    "fs::read",
];

macro_rules! round_trip {
    ($ty:ty, $json:literal) => {{
        let value: Value = serde_json::from_str($json).unwrap();
        let typed: $ty = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), value);
    }};
}

#[test]
fn exposes_the_sixteen_pinned_operation_ids() {
    assert_eq!(EPHEMERAL_OPERATION_SUFFIXES, PINNED_OPERATION_SUFFIXES);
    assert_eq!(EPHEMERAL_OPERATION_SUFFIXES.len(), 16);
    for suffix in PINNED_OPERATION_SUFFIXES {
        assert_eq!(public_id(suffix), format!("sandbox::{suffix}"));
        assert_eq!(
            adapter_function_id(ADAPTER_NAME, suffix),
            format!("sandbox-podman::{suffix}")
        );
        assert_eq!(
            adapter_function_id(ADAPTER_NAME, &format!("sandbox::{suffix}")),
            format!("sandbox-podman::{suffix}")
        );
    }
    assert_eq!(
        adapter_function_id(ADAPTER_NAME, "adapter::info"),
        "sandbox-podman::adapter::info"
    );
}

#[test]
fn request_shapes_round_trip() {
    round_trip!(
        CreateRequest,
        r#"{"image":"python","cpus":1,"memory_mb":512,"name":"demo","network":false,"idle_timeout_secs":120,"env":{"LANG":"C"}}"#
    );
    round_trip!(
        ExecRequest,
        r#"{"sandbox_id":"sb-1","cmd":"python","args":["-V"],"argv":[],"stdin":"aGk=","env":["LANG=C"],"timeout_ms":10000,"workdir":"/workspace"}"#
    );
    round_trip!(
        RunRequest,
        r#"{"image":"python","code":"print(1)","lang":"python","files":[{"path":"/workspace/a.py","content":"print(1)"}],"env":{"A":"1"},"stdin":null,"timeout_ms":10000,"keep_sandbox":true}"#
    );
    round_trip!(LsRequest, r#"{"sandbox_id":"sb-1","path":"/workspace"}"#);
    round_trip!(
        StatRequest,
        r#"{"sandbox_id":"sb-1","path":"/workspace/a.py"}"#
    );
    round_trip!(
        SedRequest,
        r#"{"sandbox_id":"sb-1","files":["/workspace/a.txt"],"path":null,"recursive":false,"include_glob":[],"exclude_glob":[],"pattern":"a","replacement":"b","regex":false,"first_only":true,"ignore_case":true}"#
    );
    round_trip!(
        WriteRequest,
        r#"{"sandbox_id":"sb-1","path":"/workspace/a.txt","mode":"0600","parents":true,"content":"hi","content_b64":null}"#
    );
    round_trip!(
        ReadRequest,
        r#"{"sandbox_id":"sb-1","path":"/workspace/a.txt"}"#
    );
}

#[test]
fn success_shapes_round_trip() {
    round_trip!(
        ExecResponse,
        r#"{"stdout":"3.12\n","stderr":"","exit_code":0,"timed_out":false,"duration_ms":12,"success":true,"stdout_truncated":false,"stderr_truncated":true}"#
    );
    round_trip!(
        ListResponse,
        r#"{"sandboxes":[{"sandbox_id":"sb-1","name":"demo","image":"python","age_secs":3,"exec_in_progress":true,"exec_in_flight":1,"exec_slots_free":0,"stopped":false}]}"#
    );
    round_trip!(
        CatalogListResponse,
        r#"{"images":[{"name":"python","oci_ref":"localhost/sandbox-podman-reference@sha256:abc","kind":"custom"}]}"#
    );
    round_trip!(
        RunResponse,
        r#"{"stdout":"1\n","stderr":"","exit_code":0,"timed_out":false,"duration_ms":9,"success":true,"stdout_truncated":false,"stderr_truncated":false,"sandbox_id":"sb-1"}"#
    );
    round_trip!(
        LsResponse,
        r#"{"entries":[{"name":"a.py","is_dir":false,"size":7,"mode":"0644","mtime":1,"is_symlink":false}]}"#
    );
    round_trip!(
        StatResponse,
        r#"{"name":"a.py","is_dir":false,"size":7,"mode":"0644","mtime":1,"is_symlink":false}"#
    );
    round_trip!(
        GrepResponse,
        r#"{"matches":[{"path":"/workspace/a.rs","line":1,"content":"TODO"}],"truncated":false}"#
    );
    round_trip!(
        SedResponse,
        r#"{"results":[{"path":"/workspace/a.txt","replacements":1,"success":true}],"total_replacements":1}"#
    );
    round_trip!(
        WriteResponse,
        r#"{"bytes_written":2,"path":"/workspace/a.txt"}"#
    );
    round_trip!(
        ReadResponse,
        r#"{"content":{"channel_id":"ch-1","access_key":"key","direction":"read"},"body":"hi","size":2,"mode":"0644","mtime":1}"#
    );
}

#[test]
fn request_defaults_match_the_pinned_schema() {
    let create: CreateRequest = serde_json::from_value(json!({"image": "python"})).unwrap();
    assert_eq!((create.cpus, create.memory_mb), (None, None));
    assert_eq!((create.name, create.network), (None, None));
    assert_eq!(create.idle_timeout_secs, None);
    assert_eq!(create.env, EnvShape::Vec(Vec::new()));

    let exec: ExecRequest = serde_json::from_value(json!({"sandbox_id": "sb-1"})).unwrap();
    assert_eq!(
        (exec.cmd.as_str(), exec.args.len(), exec.argv.len()),
        ("", 0, 0)
    );
    assert_eq!(
        (exec.stdin, exec.timeout_ms, exec.workdir),
        (None, None, None)
    );
    assert_eq!(exec.env, EnvShape::Vec(Vec::new()));

    let stop: StopRequest = serde_json::from_value(json!({"sandbox_id": "sb-1"})).unwrap();
    assert!(!stop.wait);
    let _: ListRequest = serde_json::from_value(json!({})).unwrap();
    let _: CatalogListRequest = serde_json::from_value(json!({})).unwrap();

    let run: RunRequest =
        serde_json::from_value(json!({"image": "python", "code": "", "lang": "python"})).unwrap();
    assert!(run.files.is_empty());
    assert_eq!(
        (run.env, run.stdin, run.timeout_ms),
        (EnvShape::Vec(Vec::new()), None, None)
    );
    assert!(!run.keep_sandbox);

    let mkdir: MkdirRequest =
        serde_json::from_value(json!({"sandbox_id": "s", "path": "/workspace/d"})).unwrap();
    assert_eq!((mkdir.mode.as_str(), mkdir.parents), ("0755", false));
    let rm: RmRequest =
        serde_json::from_value(json!({"sandbox_id": "s", "path": "/workspace/a"})).unwrap();
    assert!(!rm.recursive);
    let chmod: ChmodRequest =
        serde_json::from_value(json!({"sandbox_id": "s", "path": "/workspace/a", "mode": "0644"}))
            .unwrap();
    assert_eq!((chmod.uid, chmod.gid, chmod.recursive), (None, None, false));
    let mv: MvRequest = serde_json::from_value(
        json!({"sandbox_id": "s", "src": "/workspace/a", "dst": "/workspace/b"}),
    )
    .unwrap();
    assert!(!mv.overwrite);

    let grep: GrepRequest =
        serde_json::from_value(json!({"sandbox_id": "s", "path": "/workspace", "pattern": "x"}))
            .unwrap();
    assert!(grep.recursive);
    assert!(!grep.ignore_case);
    assert!(grep.include_glob.is_empty() && grep.exclude_glob.is_empty());
    assert_eq!((grep.max_matches, grep.max_line_bytes), (10_000, 4096));

    let sed: SedRequest =
        serde_json::from_value(json!({"sandbox_id": "s", "pattern": "a", "replacement": "b"}))
            .unwrap();
    assert!(sed.files.is_empty());
    assert_eq!(sed.path, None);
    assert!(sed.recursive && sed.regex);
    assert!(!sed.first_only && !sed.ignore_case);

    let write: WriteRequest =
        serde_json::from_value(json!({"sandbox_id": "s", "path": "/workspace/a"})).unwrap();
    assert_eq!((write.mode.as_str(), write.parents), ("0644", false));
    assert_eq!((write.content, write.content_b64), (None, None));
}

#[test]
fn optional_success_fields_follow_the_pinned_schema() {
    let exec: ExecResponse = serde_json::from_value(json!({
        "stdout": "", "stderr": "", "timed_out": true, "duration_ms": 10, "success": false
    }))
    .unwrap();
    assert_eq!(exec.exit_code, None);
    assert!(!exec.stdout_truncated && !exec.stderr_truncated);

    let run: RunResponse = serde_json::from_value(json!({
        "stdout": "", "stderr": "", "timed_out": false, "duration_ms": 1, "success": true
    }))
    .unwrap();
    assert_eq!(run.sandbox_id, None);
    assert!(!serde_json::to_value(&run)
        .unwrap()
        .get("sandbox_id")
        .is_some());

    let read: ReadResponse = serde_json::from_value(json!({
        "content": {"channel_id": "ch", "access_key": "k", "direction": "write"},
        "size": 0, "mode": "0644", "mtime": 0
    }))
    .unwrap();
    assert_eq!(read.body, None);
    assert!(serde_json::to_value(&read).unwrap().get("body").is_none());

    let sed: FsSedFileResult =
        serde_json::from_value(json!({"file": "/workspace/a", "replacements": 0, "success": true}))
            .unwrap();
    assert_eq!(
        (sed.path.as_str(), sed.error.as_deref()),
        ("/workspace/a", None)
    );
    assert!(serde_json::to_value(&sed).unwrap().get("error").is_none());

    let matched: FsMatch =
        serde_json::from_value(json!({"file": "/workspace/a", "line": 2, "content": "x"})).unwrap();
    assert_eq!(matched.path, "/workspace/a");
}

#[test]
fn exec_argument_and_environment_alternatives_deserialize_as_pinned() {
    let argv: ExecRequest = serde_json::from_value(json!({
        "sandbox_id": "sb-1", "argv": ["python", "-c", "print(1)"]
    }))
    .unwrap();
    assert_eq!(argv.argv, ["python", "-c", "print(1)"]);
    assert_eq!((argv.cmd.as_str(), argv.args.len()), ("", 0));

    let cmd_args: ExecRequest = serde_json::from_value(json!({
        "sandbox_id": "sb-1", "cmd": "python", "args": ["-V"]
    }))
    .unwrap();
    assert_eq!((cmd_args.cmd.as_str(), cmd_args.args.len()), ("python", 1));
    assert!(cmd_args.argv.is_empty());

    let cmd_line: ExecRequest =
        serde_json::from_value(json!({"sandbox_id": "sb-1", "cmd": "python -V"})).unwrap();
    assert_eq!(cmd_line.cmd, "python -V");
    assert!(cmd_line.args.is_empty() && cmd_line.argv.is_empty());

    let map: ExecRequest = serde_json::from_value(json!({
        "sandbox_id": "sb-1", "env": {"B": "2", "A": "1"}
    }))
    .unwrap();
    assert_eq!(map.env.into_kv_vec().unwrap(), ["A=1", "B=2"]);
    let vec: ExecRequest =
        serde_json::from_value(json!({"sandbox_id": "sb-1", "env": ["A=1"]})).unwrap();
    assert_eq!(vec.env.into_kv_vec().unwrap(), ["A=1"]);
    let invalid: ExecRequest =
        serde_json::from_value(json!({"sandbox_id": "sb-1", "env": {"1BAD": "x"}})).unwrap();
    assert!(invalid.env.into_kv_vec().is_err());
}

#[test]
fn write_content_alternatives_deserialize_as_pinned() {
    let inline: WriteRequest = serde_json::from_value(json!({
        "sandbox_id": "sb-1", "path": "/workspace/a", "content": "hello"
    }))
    .unwrap();
    assert_eq!(
        inline.content,
        Some(WriteContent::Utf8("hello".to_string()))
    );

    let stream: WriteRequest = serde_json::from_value(json!({
        "sandbox_id": "sb-1", "path": "/workspace/a",
        "content": {"channel_id": "ch", "access_key": "k", "direction": "write"}
    }))
    .unwrap();
    assert_eq!(
        stream.content,
        Some(WriteContent::Stream(StreamChannelRef {
            channel_id: "ch".to_string(),
            access_key: "k".to_string(),
            direction: ChannelDirection::Write,
        }))
    );

    let b64: WriteRequest = serde_json::from_value(json!({
        "sandbox_id": "sb-1", "path": "/workspace/a", "content_b64": "aGk="
    }))
    .unwrap();
    assert_eq!(
        (b64.content, b64.content_b64.as_deref()),
        (None, Some("aGk="))
    );
}

#[test]
fn discovery_metadata_reports_the_pinned_contract() {
    let info = AdapterInfo::for_this_adapter();
    assert_eq!(info.adapter, "sandbox-podman");
    assert_eq!(info.contract, ContractVersion { major: 1, minor: 2 });
    assert_eq!(info.adapter_version, env!("CARGO_PKG_VERSION"));
    assert!(info.features.is_empty());

    let encoded = serde_json::to_value(&info).unwrap();
    assert_eq!(encoded["adapter"], "sandbox-podman");
    assert_eq!(encoded["contract"], json!({"major": 1, "minor": 2}));
    assert_eq!(encoded["features"], json!([]));
}

/// Independent copy of `sandbox_error_codes.json`: code, type, retryable.
const ERROR_FIXTURES: &str = "\
S001 validation false S002 validation false S003 validation false S004 validation false
S100 config false S101 internal false S102 transient true S200 execution false
S210 filesystem false S211 filesystem false S212 filesystem false S213 filesystem false
S214 filesystem false S215 filesystem false S216 filesystem false S217 filesystem false
S218 transient true S219 filesystem false S300 platform false S301 transient true
S302 config false S303 config false S304 platform false S400 config false
S501 validation false S502 validation false S503 validation false S504 validation false
S505 validation false S506 transient true";

#[test]
fn every_pinned_error_code_maps_to_its_type_and_retryability() {
    let fields: Vec<&str> = ERROR_FIXTURES.split_whitespace().collect();
    assert_eq!(fields.len(), ALL_SANDBOX_ERROR_CODES.len() * 3);
    for (index, code) in ALL_SANDBOX_ERROR_CODES.iter().enumerate() {
        let expected = &fields[index * 3..index * 3 + 3];
        assert_eq!(code.as_str(), expected[0]);
        assert_eq!(code.error_type(), expected[1]);
        assert_eq!(code.retryable(), expected[2] == "true");

        let round_trip: SandboxErrorCode =
            serde_json::from_value(Value::String(expected[0].to_string())).unwrap();
        assert_eq!(round_trip.as_str(), expected[0]);
    }
}

#[test]
fn sandbox_error_envelopes_match_the_pinned_sdk_shape() {
    let payload = SandboxErrorCode::S218.payload("channel aborted", None, None);
    assert_eq!(payload.error_type, "transient");
    assert!(payload.retryable);
    assert_eq!(
        payload.docs_url,
        "https://iii.dev/docs/creating-workers/sandboxes#S218"
    );

    let body = payload.to_error_body().unwrap();
    let envelope = serde_json::to_value(&body).unwrap();
    assert_eq!(envelope["code"], "invocation_failed");
    let message: Value = serde_json::from_str(envelope["message"].as_str().unwrap()).unwrap();
    assert_eq!(message["type"], "transient");
    assert_eq!(message["code"], "S218");
    assert_eq!(message["message"], "channel aborted");
    assert_eq!(message["retryable"], true);
    assert_eq!(message["fix"], Value::Null);
    assert_eq!(message["fix_note"], Value::Null);

    let fix =
        SandboxErrorCode::S001.payload("bad", Some(json!({"field": "image"})), Some("send image"));
    let body = fix.to_error_body().unwrap();
    let message: Value = serde_json::from_str(&body.message).unwrap();
    assert_eq!(message["fix"], json!({"field": "image"}));
    assert_eq!(message["fix_note"], "send image");
    assert_eq!(body.code, "invocation_failed");
}
