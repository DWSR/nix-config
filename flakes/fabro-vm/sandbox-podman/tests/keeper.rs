use sandbox_podman::helper_wire::{
    FileRequest, KeeperRequest, KeeperResponse, PROTOCOL_VERSION, Request, Response, WireError,
    read_response, write_request,
};
use std::process::{Command, Stdio};

fn start_keeper() -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_sandbox-helper"))
        .arg("keeper")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn keeper_answers_a_probe_then_exits_cleanly_on_eof() {
    let mut helper = start_keeper();
    let mut stdin = helper.stdin.take().unwrap();
    write_request(&mut stdin, &Request::Keeper(KeeperRequest::Probe)).unwrap();
    drop(stdin);

    let output = helper.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", output.status);
    let mut reply = output.stdout.as_slice();
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Keeper(KeeperResponse {
            protocol: PROTOCOL_VERSION
        })
    );
    assert!(reply.is_empty(), "keeper emitted trailing bytes");
}

#[test]
fn keeper_refuses_an_unimplemented_operation_without_dying() {
    let mut helper = start_keeper();
    let mut stdin = helper.stdin.take().unwrap();
    // A workspace search, whose own task has not landed yet. It carries no
    // payload, so answering before its task exists cannot desynchronize the
    // frame stream.
    let unsupported = Request::File(FileRequest::Grep {
        path: "/workspace".into(),
        pattern: "needle".into(),
        literal: true,
        glob: None,
        case_insensitive: false,
        recursive: true,
        max_matches: 10,
        max_entries: 100,
    });
    write_request(&mut stdin, &unsupported).unwrap();
    write_request(&mut stdin, &Request::Keeper(KeeperRequest::Probe)).unwrap();
    drop(stdin);

    let output = helper.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", output.status);
    let mut reply = output.stdout.as_slice();
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Error(WireError::Unsupported)
    );
    assert_eq!(
        read_response(&mut reply).unwrap(),
        Response::Keeper(KeeperResponse {
            protocol: PROTOCOL_VERSION
        })
    );
}

#[cfg(target_os = "linux")]
#[test]
fn keeper_starts_only_with_the_dumpable_flag_cleared() {
    // The keeper refuses to serve when it cannot clear and re-read its own
    // dumpable flag, so a successful probe on Linux proves the control took
    // effect. The flag is read back in the helper because kernels from 6.x on
    // no longer expose it through `/proc/<pid>` ownership.
    let mut helper = start_keeper();
    let mut stdin = helper.stdin.take().unwrap();
    write_request(&mut stdin, &Request::Keeper(KeeperRequest::Probe)).unwrap();
    drop(stdin);

    let output = helper.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", output.status);
    assert_eq!(
        read_response(&mut output.stdout.as_slice()).unwrap(),
        Response::Keeper(KeeperResponse {
            protocol: PROTOCOL_VERSION
        })
    );
}
