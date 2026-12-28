// SPDX-FileCopyrightText: 2026 Malcom Gilbert
//
// SPDX-License-Identifier: 0BSD
//! PTY session management: spawn the user's shell and pump bytes between it
//! and the UI thread.

use std::io::{self, Read, Write};
use std::sync::mpsc::Sender;

use portable_pty::{native_pty_system, CommandBuilder, PtySize};

fn to_io(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

pub struct Session {
    master: Box<dyn portable_pty::MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

impl Session {
    /// Assemble a session from already-created PTY parts (used by the bounded
    /// session manager, task 8).
    pub(crate) fn from_parts(
        master: Box<dyn portable_pty::MasterPty + Send>,
        writer: Box<dyn Write + Send>,
        child: Box<dyn portable_pty::Child + Send + Sync>,
    ) -> Self {
        Self {
            master,
            writer,
            child,
        }
    }

    /// Best-effort terminate of the child process (used on pane close).
    pub(crate) fn terminate(&mut self) {
        let _ = self.child.kill();
    }

    /// Open a PTY, spawn `$SHELL` (or `/bin/sh`), and forward reader output to `tx`.
    pub fn spawn(rows: u16, cols: u16, tx: Sender<Vec<u8>>) -> io::Result<Self> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(to_io)?;

        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
        let mut command = CommandBuilder::new(shell);
        command.env("TERM", "xterm-256color");
        if let Some(cwd) = crate::session_manager::default_start_dir(
            std::env::var_os("HOME"),
            std::env::current_dir().ok(),
        ) {
            command.cwd(cwd);
        }

        let child = pair.slave.spawn_command(command).map_err(to_io)?;
        drop(pair.slave);

        let master = pair.master;
        let mut reader = master.try_clone_reader().map_err(to_io)?;
        let writer = master.take_writer().map_err(to_io)?;

        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.send(buffer[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            master,
            writer,
            child,
        })
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}
