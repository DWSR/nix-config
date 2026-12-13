//! Bounded workspace byte transfer: one file read and one staged atomic write.
//!
//! Both directions run through the descriptor-rooted seam, so no path is ever
//! rebuilt and reopened: a read describes one regular file by descriptor and
//! refuses a symlink, a device, a named pipe, or a mount crossing, and a write
//! stages its bytes in the target's own directory and renames them into place
//! through [`publish`]. One transfer is bounded by the workspace byte budget in
//! both directions, and the declared size is what the frames must carry: a
//! stream that disagrees with its own declaration is a protocol failure, not a
//! short file.
//!
//! Every request-level failure is a [`WireError`] category carrying no path,
//! name, or content.

use crate::helper::mutate::MODE_BITS;
use crate::helper::publish::publish;
use crate::helper::workspace::{
    FILE_LIMIT, Workspace, attached, classify, describe, kind, mtime_ms, open_file_nofollow,
};
use crate::helper_wire::{
    CHUNK_LIMIT, EntryKind, FileRequest, FileResponse, Response, WireError, read_chunk, write_chunk,
    write_response,
};
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;

impl Workspace {
    /// One regular file's bytes with the metadata snapshot they were read under:
    /// `(size, mode, mtime_ms, bytes)`. The descriptor's own metadata decides, so
    /// a file swapped for another kind between resolution and open cannot be read.
    pub(super) fn read(&self, path: &str) -> Result<(u32, u32, i64, Vec<u8>), WireError> {
        let (parent, name) = self.split(path, false)?;
        // Describe the entry before opening it, so a device or a named pipe is
        // refused without being opened at all; the descriptor's own metadata
        // below is then the guard against a file swapped in between.
        let entry = kind(describe(parent.as_fd(), &name)?.st_mode);
        if entry == EntryKind::Symlink {
            return Err(WireError::InvalidPath);
        }
        if entry != EntryKind::File {
            return Err(WireError::NotFile);
        }
        let mut file = std::fs::File::from(open_file_nofollow(parent.as_fd(), &name)?);
        let metadata = file.metadata().map_err(classify)?;
        let mode = metadata.mode();
        if kind(mode) != EntryKind::File {
            return Err(WireError::NotFile);
        }
        let size = metadata.len();
        if size > FILE_LIMIT {
            return Err(WireError::LimitExceeded);
        }
        // Exactly the declared size, so a file that shrank since its metadata was
        // read is a failure rather than an answer shorter than its own header.
        // Defensive: reachable only under a concurrent truncate by a workload.
        let mut bytes = vec![0; usize::try_from(size).map_err(|_| WireError::LimitExceeded)?];
        file.read_exact(&mut bytes).map_err(classify)?;
        Ok((
            u32::try_from(size).map_err(|_| WireError::LimitExceeded)?,
            mode & MODE_BITS,
            mtime_ms(metadata.mtime(), metadata.mtime_nsec()),
            bytes,
        ))
    }

    /// Stage `bytes` in the target's own directory and publish them atomically
    /// with the requested mode. `parents` creates missing intermediates like
    /// `mkdir -p`; the final name is validated by the same seam every mutation
    /// uses.
    pub(super) fn write(
        &self,
        path: &str,
        mode: u32,
        parents: bool,
        bytes: &[u8],
    ) -> Result<u32, WireError> {
        let (parent, name) = self.split(path, parents)?;
        publish(parent.as_fd(), &name, bytes, mode & MODE_BITS)?;
        u32::try_from(bytes.len()).map_err(|_| WireError::LimitExceeded)
    }
}

/// Answer one file request. `Read` and `Write` carry data chunks, so they are
/// answered here with the request and reply streams; every other request is
/// payload-free and goes to the workspace dispatch.
///
/// `Ok(None)` means the reply and its data chunks were already written.
pub fn dispatch(
    workspace: &mut Option<Workspace>,
    request: &FileRequest,
    input: &mut impl Read,
    output: &mut impl Write,
) -> io::Result<Option<Response>> {
    match request {
        FileRequest::Read { path } => match attached(workspace).and_then(|opened| opened.read(path))
        {
            Ok((size, mode, mtime_ms, bytes)) => {
                // The declared size first, then exactly those bytes, so a caller
                // can correlate what it receives with what was announced.
                let reply = FileResponse::Read {
                    size,
                    mode,
                    mtime_ms,
                };
                write_response(output, &Response::File(reply))?;
                for chunk in bytes.chunks(CHUNK_LIMIT) {
                    write_chunk(output, chunk)?;
                }
                Ok(None)
            }
            Err(error) => Ok(Some(Response::Error(error))),
        },
        FileRequest::Write {
            path,
            mode,
            parents,
            size,
        } => Ok(Some(write(workspace, path, *mode, *parents, *size, input)?)),
        _ => Ok(Some(crate::helper::workspace::dispatch(workspace, request))),
    }
}

/// Consume the declared bytes and answer the write. The whole declaration is
/// always consumed, so a refused request never desynchronizes the frame stream.
fn write(
    workspace: &mut Option<Workspace>,
    path: &str,
    mode: u32,
    parents: bool,
    size: u32,
    input: &mut impl Read,
) -> io::Result<Response> {
    if u64::from(size) > FILE_LIMIT {
        // Over the transfer budget: the declared bytes are still consumed, one
        // chunk at a time and without keeping them, so the frame that follows is
        // read where it really starts.
        consume(input, size, None)?;
        return Ok(Response::Error(WireError::LimitExceeded));
    }
    let mut bytes = Vec::new();
    consume(input, size, Some(&mut bytes))?;
    let outcome = attached(workspace).and_then(|opened| opened.write(path, mode, parents, &bytes));
    Ok(match outcome {
        Ok(bytes_written) => Response::File(FileResponse::Written { bytes_written }),
        Err(error) => Response::Error(error),
    })
}

/// Read one write's data chunks until exactly `size` bytes have arrived, keeping
/// them only when a buffer is given. A chunk that would overshoot the
/// declaration, or a stream that ends inside it, is a protocol failure: the
/// request and the frames that follow it no longer agree.
fn consume(input: &mut impl Read, size: u32, mut keep: Option<&mut Vec<u8>>) -> io::Result<()> {
    let mut left = u64::from(size);
    while left > 0 {
        let chunk = read_chunk(input)?;
        if chunk.len() as u64 > left {
            return Err(invalid("write received more bytes than it declared"));
        }
        left -= chunk.len() as u64;
        if let Some(kept) = keep.as_deref_mut() {
            kept.extend_from_slice(&chunk);
        }
    }
    Ok(())
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
