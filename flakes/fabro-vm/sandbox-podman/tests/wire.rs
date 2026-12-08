//! Independent contract fixtures for the pinned ephemeral wire types.
//!
//! The JSON files under `tests/fixtures/` are transcribed by hand from the
//! pinned iii 0.26.0 ephemeral schema, error table, and adapter handshake.
//! They are deliberately not generated from the Rust types: each case pins the
//! 16 public operation IDs, an accepted argument alternative, the defaults the
//! schema applies, and the exact success and error serialization the adapter
//! must produce.

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

use sandbox_podman::wire::{
    adapter_function_id, public_operation_id, AdapterInfo, ChannelDirection, ChmodRequest,
    CommandForm, ContractVersion, CreateRequest, CreateResponse, EnvShape, ExecRequest,
    ExecResponse, FsEntry, FsMatch, GrepRequest, ListRequest, LsRequest, MkdirRequest, MvRequest,
    ReadRequest, ReadResponse, RmRequest, RouterInfo, RunRequest, RunResponse, SandboxErrorBody,
    SandboxErrorCode, SandboxSummary, SedRequest, SedSelection, StatRequest, StatResponse,
    StopRequest, StreamChannelRef, WriteBody, WriteRequest, ALL_CODES, ADAPTER_INFO_SUFFIX,
    ADAPTER_NAME, CONTRACT_MAJOR, CONTRACT_MINOR, DOCS_BASE, INVOCATION_FAILED,
    OPERATION_SUFFIXES, PUBLIC_PREFIX, ROUTER_INFO_ID,
};

const OPERATIONS: &str = include_str!("fixtures/operations.json");
const WIRE: &str = include_str!("fixtures/wire.json");

fn operations_fixture() -> Value {
    serde_json::from_str(OPERATIONS).expect("operations fixture must be valid JSON")
}

fn wire_fixture() -> Value {
    serde_json::from_str(WIRE).expect("wire fixture must be valid JSON")
}

fn case_list<'a>(fixture: &'a Value, field: &str) -> &'a Vec<Value> {
    fixture[field]
        .as_array()
        .unwrap_or_else(|| panic!("fixture field {field} must be an array"))
}

fn string_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("expected a JSON string array")
        .iter()
        .map(|entry| entry.as_str().expect("expected a string").to_string())
        .collect()
}

fn from_value<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone())
        .unwrap_or_else(|error| panic!("fixture shape must deserialize: {error}\n{value}"))
}

fn to_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("wire type must serialize")
}

/// Deserialize a request fixture and print it back; optionality and defaults
/// show up as explicit fields, exactly as the adapter sends and receives them.
fn normalized_request(operation: &str, input: &Value) -> Value {
    match operation {
        "create" => to_value(&from_value::<CreateRequest>(input)),
        "exec" => to_value(&from_value::<ExecRequest>(input)),
        "stop" => to_value(&from_value::<StopRequest>(input)),
        "list" => to_value(&from_value::<ListRequest>(input)),
        "catalog::list" => {
            to_value(&from_value::<sandbox_podman::wire::CatalogListRequest>(input))
        }
        "run" => to_value(&from_value::<RunRequest>(input)),
        "fs::ls" => to_value(&from_value::<LsRequest>(input)),
        "fs::stat" => to_value(&from_value::<StatRequest>(input)),
        "fs::mkdir" => to_value(&from_value::<MkdirRequest>(input)),
        "fs::rm" => to_value(&from_value::<RmRequest>(input)),
        "fs::chmod" => to_value(&from_value::<ChmodRequest>(input)),
        "fs::mv" => to_value(&from_value::<MvRequest>(input)),
        "fs::grep" => to_value(&from_value::<GrepRequest>(input)),
        "fs::sed" => to_value(&from_value::<SedRequest>(input)),
        "fs::write" => to_value(&from_value::<WriteRequest>(input)),
        "fs::read" => to_value(&from_value::<ReadRequest>(input)),
        other => panic!("fixture names an unknown operation {other}"),
    }
}

fn normalized_response(operation: &str, example: &Value) -> Value {
    match operation {
        "create" => to_value(&from_value::<CreateResponse>(example)),
        "exec" => to_value(&from_value::<ExecResponse>(example)),
        "stop" => to_value(&from_value::<sandbox_podman::wire::StopResponse>(example)),
        "list" => to_value(&from_value::<sandbox_podman::wire::ListResponse>(example)),
        "catalog::list" => to_value(&from_value::<sandbox_podman::wire::CatalogListResponse>(
            example,
        )),
        "run" => to_value(&from_value::<RunResponse>(example)),
        "fs::ls" => to_value(&from_value::<sandbox_podman::wire::LsResponse>(example)),
        "fs::stat" => to_value(&from_value::<StatResponse>(example)),
        "fs::mkdir" => to_value(&from_value::<sandbox_podman::wire::MkdirResponse>(example)),
        "fs::rm" => to_value(&from_value::<sandbox_podman::wire::RmResponse>(example)),
        "fs::chmod" => to_value(&from_value::<sandbox_podman::wire::ChmodResponse>(example)),
        "fs::mv" => to_value(&from_value::<sandbox_podman::wire::MvResponse>(example)),
        "fs::grep" => to_value(&from_value::<sandbox_podman::wire::GrepResponse>(example)),
        "fs::sed" => to_value(&from_value::<sandbox_podman::wire::SedResponse>(example)),
        "fs::write" => to_value(&from_value::<sandbox_podman::wire::WriteResponse>(example)),
        "fs::read" => to_value(&from_value::<ReadResponse>(example)),
        other => panic!("fixture names an unknown operation {other}"),
    }
}

#[test]
fn operation_ids_match_the_pinned_contract() {
    let fixture = operations_fixture();
    let listed = string_list(&fixture["operations"]);
    let expected: Vec<String> = OPERATION_SUFFIXES
        .iter()
        .map(|suffix| format!("{PUBLIC_PREFIX}{suffix}"))
        .collect();

    assert_eq!(listed, expected, "the pinned 16 IDs and their order");
    assert_eq!(listed.len(), 16);

    let mut unique = listed.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 16, "every operation ID is unique");

    for suffix in OPERATION_SUFFIXES {
        assert_eq!(public_operation_id(suffix), format!("sandbox::{suffix}"));
        assert_eq!(adapter_function_id(suffix), format!("sandbox-podman::{suffix}"));
        assert_eq!(
            adapter_function_id(&format!("sandbox::{suffix}")),
            format!("sandbox-podman::{suffix}"),
            "the worker prefix strips the public prefix"
        );
    }

    assert_eq!(ADAPTER_INFO_SUFFIX, "adapter::info");
    assert_eq!(ROUTER_INFO_ID, "sandbox::adapter::info");
    assert_eq!(
        adapter_function_id(ADAPTER_INFO_SUFFIX),
        "sandbox-podman::adapter::info"
    );
}

#[test]
fn discovery_metadata_reports_the_bound_adapter_and_contract() {
    let fixture = operations_fixture();
    let info = AdapterInfo::current();

    assert_eq!(info.adapter, fixture["adapter"].as_str().unwrap());
    assert_eq!(info.adapter, ADAPTER_NAME);
    assert_eq!(info.adapter_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(
        info.contract,
        ContractVersion {
            major: CONTRACT_MAJOR,
            minor: CONTRACT_MINOR,
        }
    );
    assert_eq!(info.contract.major, fixture["contract"]["major"].as_u64().unwrap() as u32);
    assert_eq!(info.contract.minor, fixture["contract"]["minor"].as_u64().unwrap() as u32);
    assert!(info.features.is_empty(), "the adapter advertises no extras");
    assert!(!info.supports("worker.lease"));

    let value = to_value(&info);
    assert_eq!(value["adapter"], "sandbox-podman");
    assert_eq!(value["adapter_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["contract"], json!({ "major": 1, "minor": 2 }));
    assert!(
        value.get("features").is_none(),
        "an empty feature list stays off the wire"
    );

    let router = RouterInfo {
        adapter: Some(ADAPTER_NAME.to_string()),
        namespace: Some(fixture["namespace"].as_str().unwrap().to_string()),
        contract: ContractVersion::CURRENT,
        info: Some(info),
    };
    let value = to_value(&router);
    let mut keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["adapter", "contract", "info", "namespace"]);
    assert_eq!(value["namespace"], "podman-sandbox");

    let unbound = RouterInfo {
        adapter: None,
        namespace: None,
        contract: ContractVersion::CURRENT,
        info: None,
    };
    assert_eq!(
        to_value(&unbound),
        json!({
            "adapter": null,
            "namespace": null,
            "contract": { "major": 1, "minor": 2 },
            "info": null
        })
    );
}

#[test]
fn request_shapes_deserialize_and_reserialize_with_pinned_defaults() {
    for case in case_list(&wire_fixture(), "requests") {
        let operation = case["operation"].as_str().unwrap();
        assert_eq!(
            normalized_request(operation, &case["input"]),
            case["canonical"],
            "request shape for {operation}"
        );
    }
}

#[test]
fn response_shapes_deserialize_and_reserialize_unchanged() {
    for case in case_list(&wire_fixture(), "responses") {
        let operation = case["operation"].as_str().unwrap();
        assert_eq!(
            normalized_response(operation, &case["example"]),
            case["example"],
            "response shape for {operation}"
        );
    }
}

#[test]
fn exec_argument_alternatives_follow_the_pinned_precedence() {
    for case in case_list(&wire_fixture(), "exec_forms") {
        let request: ExecRequest = from_value(&case["input"]);
        let expected = match case["form"].as_str() {
            Some("argv") => Some(CommandForm::Argv),
            Some("cmd_args") => Some(CommandForm::CmdArgs),
            Some("shell_line") => Some(CommandForm::ShellLine),
            None => None,
            Some(other) => panic!("unknown command form {other}"),
        };
        assert_eq!(
            request.command_form(),
            expected,
            "{}",
            case["name"].as_str().unwrap()
        );
    }
}

#[test]
fn environment_inputs_normalize_to_sorted_key_value_entries() {
    for case in case_list(&wire_fixture(), "env_forms") {
        let shape: EnvShape = from_value(&case["input"]);
        match case.get("error") {
            Some(bad) => {
                let bad = bad.as_str().unwrap();
                let message = shape
                    .into_kv_vec()
                    .expect_err("an invalid variable name must be rejected");
                assert!(
                    message.contains(bad),
                    "the error names the rejected key: {message}"
                );
            }
            None => assert_eq!(shape.into_kv_vec().unwrap(), string_list(&case["kv"])),
        }
    }
}

#[test]
fn write_content_alternatives_are_exclusive() {
    for case in case_list(&wire_fixture(), "write_forms") {
        let request: WriteRequest = from_value(&case["input"]);
        match case["body"].as_str().unwrap() {
            "utf8" => assert_eq!(
                request.body().unwrap(),
                WriteBody::Utf8(case["text"].as_str().unwrap())
            ),
            "stream" => {
                let WriteBody::Stream(channel) = request.body().unwrap() else {
                    panic!("content object must select the stream form");
                };
                assert_eq!(channel.channel_id, case["channel"].as_str().unwrap());
                assert_eq!(channel.direction, ChannelDirection::Write);
            }
            "base64" => assert_eq!(
                request.body().unwrap(),
                WriteBody::Base64(case["text"].as_str().unwrap())
            ),
            "error" => assert!(
                request.body().is_err(),
                "a write needs exactly one of content and content_b64"
            ),
            other => panic!("unknown write body {other}"),
        }
    }
}

#[test]
fn sed_selects_exactly_one_of_path_and_files() {
    for case in case_list(&wire_fixture(), "sed_forms") {
        let request: SedRequest = from_value(&case["input"]);
        match case["selection"].as_str().unwrap() {
            "path" => assert_eq!(
                request.selection().unwrap(),
                SedSelection::Path(case["input"]["path"].as_str().unwrap())
            ),
            "files" => {
                let SedSelection::Files(files) = request.selection().unwrap() else {
                    panic!("files input must select the files form");
                };
                assert_eq!(*files, string_list(&case["input"]["files"]));
            }
            "error" => assert!(
                request.selection().is_err(),
                "sed needs exactly one of path and files"
            ),
            other => panic!("unknown sed selection {other}"),
        }
    }
}

#[test]
fn file_entry_aliases_and_conversions_follow_the_pinned_wire() {
    let aliased: FsMatch = from_value(&json!({
        "file": "/workspace/a.txt",
        "line": 3,
        "content": "needle"
    }));
    assert_eq!(aliased.path, "/workspace/a.txt");
    assert_eq!(
        to_value(&aliased),
        json!({ "path": "/workspace/a.txt", "line": 3, "content": "needle" })
    );

    let entry = FsEntry {
        name: "a.txt".to_string(),
        is_dir: false,
        size: 3,
        mode: "0644".to_string(),
        mtime: 1_700_000_000,
        is_symlink: false,
    };
    assert_eq!(StatResponse::from(entry.clone()).name, entry.name);

    let read: ReadResponse = from_value(&json!({
        "content": {
            "channel_id": "channel-1",
            "access_key": "fixture-key",
            "direction": "read"
        },
        "size": 0,
        "mode": "0644",
        "mtime": 1700000000
    }));
    assert!(read.body.is_none(), "a missing inline body stays optional");

    let summary: SandboxSummary = from_value(&json!({
        "sandbox_id": "sbx-1",
        "image": "python",
        "age_secs": 1,
        "exec_in_progress": false,
        "exec_in_flight": 0,
        "exec_slots_free": 1,
        "stopped": false
    }));
    assert!(summary.name.is_none(), "the display name is optional");
    assert!(to_value(&summary).get("name").is_some());

    let channel: StreamChannelRef = from_value(&json!({
        "channel_id": "channel-1",
        "access_key": "fixture-key",
        "direction": "write"
    }));
    assert_eq!(channel.direction, ChannelDirection::Write);
    assert_eq!(to_value(&ChannelDirection::Read), json!("read"));
}

#[test]
fn error_codes_match_the_pinned_catalog() {
    let fixture = operations_fixture();
    let errors = fixture["errors"].as_object().expect("errors table");

    assert_eq!(errors.len(), ALL_CODES.len(), "every pinned code is pinned");
    for code in ALL_CODES {
        let name = code.as_str();
        let entry = errors
            .get(name)
            .unwrap_or_else(|| panic!("the fixture must list {name}"));
        assert_eq!(entry["type"], code.error_type(), "type of {name}");
        assert_eq!(entry["retryable"], code.retryable(), "retryability of {name}");
        assert_eq!(code.docs_url(), format!("{DOCS_BASE}{name}"));
    }
}

#[test]
fn error_envelope_carries_the_flat_payload_as_json_text() {
    let body = SandboxErrorBody::new(
        SandboxErrorCode::S001,
        "image is not approved",
        Some(json!({ "field": "image" })),
        Some("use a catalog key"),
    );
    let value = to_value(&body);

    assert_eq!(value["code"], INVOCATION_FAILED);
    assert_eq!(value["code"], "invocation_failed");
    let message = value["message"].as_str().expect("message is a JSON string");
    assert_eq!(
        serde_json::from_str::<Value>(message).unwrap(),
        json!({
            "type": "validation",
            "code": "S001",
            "message": "image is not approved",
            "docs_url": "https://iii.dev/docs/creating-workers/sandboxes#S001",
            "retryable": false,
            "fix": { "field": "image" },
            "fix_note": "use a catalog key"
        })
    );
    assert_eq!(body.code(), Some(SandboxErrorCode::S001));

    let bare = SandboxErrorBody::new(SandboxErrorCode::S400, "output budget", None, None);
    let payload = bare.payload();
    assert_eq!(payload["type"], "config");
    assert_eq!(payload["fix"], Value::Null);
    assert_eq!(payload["fix_note"], Value::Null);

    assert_eq!(
        sandbox_podman::wire::code_of(&format!("handler error: {message}")),
        Some(SandboxErrorCode::S001),
        "the SDK prefix is tolerated"
    );
    assert_eq!(
        sandbox_podman::wire::code_of(message),
        Some(SandboxErrorCode::S001)
    );
    assert_eq!(sandbox_podman::wire::code_of("not a sandbox error"), None);
    assert_eq!(sandbox_podman::wire::code_of("{\"code\":\"S999\"}"), None);
}
