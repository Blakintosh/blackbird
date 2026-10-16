//! Inbound named pipes: the launcher's end of Dragon's `-progress` stream (BB-BUILD-10).
//!
//! The pipe is created before the linker starts; the linker connects as a client and writes lines. [`InboundPipe::accept`]
//! blocks until it does, so it runs on its own thread; [`release`] unblocks a wait the linker never ended (it exited
//! without connecting, or the build was cancelled).

use std::fs::File;
use std::os::windows::io::OwnedHandle;

use windows::Win32::Foundation::{ERROR_NO_DATA, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::core::PCWSTR;

use crate::Error;
use crate::handle::{own, raw, wide};

/// A single-instance, byte-mode, local-only pipe that only reads.
#[derive(Debug)]
pub struct InboundPipe {
    handle: OwnedHandle,
}

impl InboundPipe {
    /// Creates `\\.\pipe\<name>`; `name` is the full path. Fails if the name is already taken.
    pub fn create(name: &str) -> Result<Self, Error> {
        let wide_name = wide("CreateNamedPipeW", name.as_ref())?;
        // SAFETY: `wide_name` is NUL-terminated and outlives the call; default security; the handle is owned below.
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide_name.as_ptr()),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                4096,
                0,
                None,
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
            return Err(Error::last("CreateNamedPipeW"));
        }
        Ok(InboundPipe { handle: own(handle) })
    }

    /// Waits for the client, then hands back the pipe as a file to read until the client closes it.
    pub fn accept(self) -> Result<File, Error> {
        // SAFETY: the handle is a live pipe we own; no OVERLAPPED, so the call blocks until a client connects.
        match unsafe { ConnectNamedPipe(raw(&self.handle), None) } {
            Ok(()) => {}
            // Connected before we waited; or connected, wrote and closed already (what it wrote is still readable).
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() || e.code() == ERROR_NO_DATA.to_hresult() => {}
            Err(e) => return Err(Error::win("ConnectNamedPipe", &e)),
        }
        Ok(File::from(self.handle))
    }
}

/// Connects to `name` and closes at once, so a pending [`InboundPipe::accept`] returns (and its reader sees the end).
/// Does nothing when the pipe is gone or already has its client.
pub fn release(name: &str) {
    drop(std::fs::OpenOptions::new().write(true).open(name));
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};

    use super::*;

    fn name(tag: &str) -> String {
        format!(r"\\.\pipe\winx-test-{tag}-{}", std::process::id())
    }

    #[test]
    fn a_client_writes_lines_and_the_server_reads_them() {
        let name = name("lines");
        let pipe = InboundPipe::create(&name).unwrap();
        let reader = std::thread::spawn(move || {
            let file = pipe.accept().unwrap();
            BufReader::new(file).lines().map_while(Result::ok).collect::<Vec<_>>()
        });
        let mut client = loop {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&name) {
                break f;
            }
            std::thread::yield_now();
        };
        client.write_all(b"one\ntwo\n").unwrap();
        drop(client);
        assert_eq!(reader.join().unwrap(), vec!["one".to_string(), "two".to_string()]);
    }

    #[test]
    fn release_ends_a_wait_with_no_client() {
        let name = name("release");
        let pipe = InboundPipe::create(&name).unwrap();
        let reader = std::thread::spawn(move || pipe.accept().map(|f| BufReader::new(f).lines().count()));
        release(&name);
        assert_eq!(reader.join().unwrap().unwrap(), 0);
    }

    #[test]
    fn a_taken_name_is_refused() {
        let name = name("taken");
        let _first = InboundPipe::create(&name).unwrap();
        assert!(InboundPipe::create(&name).is_err());
    }
}
