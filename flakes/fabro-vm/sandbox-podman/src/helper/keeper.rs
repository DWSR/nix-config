//! Fixed keeper: reads framed requests from the driver, answers the probe,
//! dispatches execution to the guest exec handler, and dispatches file requests
//! so that the byte transfers get the request and reply streams and the rest go
//! to the descriptor-rooted workspace handler. It exits cleanly when the
//! driver closes the request pipe and fails the session on any malformed frame,
//! so a desynchronized peer can never be served a wrong reply.

use crate::helper::{exec, file};
use crate::helper_wire::{self, KeeperRequest, KeeperResponse, PROTOCOL_VERSION, Request, Response};
use std::io::{self, ErrorKind, Read, Write};

/// Serve requests until the request pipe reaches EOF.
pub fn run(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    // Opened on the first file request, so a session that never touches the
    // workspace never needs its directory.
    let mut workspace = None;
    loop {
        let response = match helper_wire::read_request(&mut input) {
            Ok(Request::Keeper(KeeperRequest::Probe)) => Response::Keeper(KeeperResponse {
                protocol: PROTOCOL_VERSION,
            }),
            Ok(Request::Exec(request)) => exec::run(&request, &mut input, &mut output)?,
            Ok(Request::File(request)) => {
                match file::dispatch(&mut workspace, &request, &mut input, &mut output)? {
                    Some(response) => response,
                    // The reply and its data chunks are already written.
                    None => {
                        output.flush()?;
                        continue;
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        };
        helper_wire::write_response(&mut output, &response)?;
        output.flush()?;
    }
}
