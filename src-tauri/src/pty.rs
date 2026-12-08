//! Pseudo-terminal hosting, so a session can be driven from the panel.
//!
//! One pty per terminal key (the session id). Output is pushed to the UI as a
//! `pty-output` event rather than polled: a tool call can print a screenful at
//! once, and a poll would either lag or spin.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use portable_pty::{CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

/// A chunk of terminal output on its way to xterm.js. Bytes are lossy-decoded
/// here: the pty may split a UTF-8 sequence, and a replacement character in the
/// odd frame is cheaper than buffering partial runes.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PtyChunk {
    pub key: String,
    pub data: String,
}

/// Emitted once, when the hosted process exits.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PtyExit {
    pub key: String,
    pub code: Option<u32>,
}

struct Terminal {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    /// Kept so the pty can be killed; dropping the child alone would leave the
    /// process running.
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

#[derive(Default)]
pub struct PtyHost {
    terminals: Mutex<HashMap<String, Terminal>>,
}

impl PtyHost {
    /// Spawns `program args...` under a pty and starts streaming its output.
    ///
    /// Re-opening a key that is already live is a no-op: the UI may mount the
    /// same terminal twice (a re-render, a reopened panel) and must not get two
    /// readers on one pty.
    // Eight arguments, because a pty is described by eight things: there is no
    // grouping of them that a caller would find clearer than the list.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &self,
        app: &AppHandle,
        key: &str,
        program: &str,
        args: &[String],
        cwd: Option<&str>,
        cols: u16,
        rows: u16,
    ) -> Result<bool, String> {
        let mut terminals = self.terminals.lock().map_err(|_| "pty lock poisoned")?;
        if terminals.contains_key(key) {
            return Ok(false);
        }

        let pair = portable_pty::native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("openpty failed: {e}"))?;

        let mut cmd = CommandBuilder::new(program);
        for arg in args {
            cmd.arg(arg);
        }
        if let Some(dir) = cwd {
            cmd.cwd(dir);
        }
        // Claude Code draws a full-screen TUI; without these it falls back to a
        // dumb-terminal rendering that xterm.js shows as a wall of escapes.
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("spawn failed: {e}"))?;
        // The slave handle must be dropped, or the reader never sees EOF when
        // the child exits.
        drop(pair.slave);

        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("pty writer unavailable: {e}"))?;
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("pty reader unavailable: {e}"))?;

        terminals.insert(
            key.to_string(),
            Terminal {
                master: pair.master,
                writer,
                child,
            },
        );
        drop(terminals);

        let pump_key = key.to_string();
        let pump_app = app.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let _ = pump_app.emit(
                            "pty-output",
                            PtyChunk {
                                key: pump_key.clone(),
                                data: String::from_utf8_lossy(&buf[..n]).into_owned(),
                            },
                        );
                    }
                }
            }
            let host = pump_app.state::<Arc<PtyHost>>();
            let code = host.reap(&pump_key);
            let _ = pump_app.emit(
                "pty-exit",
                PtyExit {
                    key: pump_key,
                    code,
                },
            );
        });

        Ok(true)
    }

    pub fn write(&self, key: &str, data: &str) -> Result<(), String> {
        let mut terminals = self.terminals.lock().map_err(|_| "pty lock poisoned")?;
        let term = terminals
            .get_mut(key)
            .ok_or_else(|| "terminal is not open".to_string())?;
        term.writer
            .write_all(data.as_bytes())
            .map_err(|e| format!("write failed: {e}"))?;
        term.writer
            .flush()
            .map_err(|e| format!("flush failed: {e}"))
    }

    pub fn resize(&self, key: &str, cols: u16, rows: u16) -> Result<(), String> {
        let terminals = self.terminals.lock().map_err(|_| "pty lock poisoned")?;
        let Some(term) = terminals.get(key) else {
            // A resize arriving after the panel closed is not an error.
            return Ok(());
        };
        term.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("resize failed: {e}"))
    }

    /// Kills the hosted process and forgets the key.
    pub fn close(&self, key: &str) -> Result<(), String> {
        let mut terminals = self.terminals.lock().map_err(|_| "pty lock poisoned")?;
        if let Some(mut term) = terminals.remove(key) {
            let _ = term.child.kill();
            let _ = term.child.wait();
        }
        Ok(())
    }

    pub fn keys(&self) -> Vec<String> {
        self.terminals
            .lock()
            .map(|t| t.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Called by the reader thread once the stream ends: collects the exit
    /// status and drops the entry.
    fn reap(&self, key: &str) -> Option<u32> {
        let mut terminals = self.terminals.lock().ok()?;
        let mut term = terminals.remove(key)?;
        term.child.wait().ok().map(|status| status.exit_code())
    }
}
