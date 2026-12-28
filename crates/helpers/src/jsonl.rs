//! A helper that reads one JSON object per line on stdin and writes one per line on stdout
//! (`sc-companion link`, docs/IOS_PLAN.md G.6).

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use sc_core::{Error, Result};
use serde_json::Value;

/// A running JSON-lines helper. Events arrive on [`JsonLines::events`] from a reader thread;
/// the channel disconnects when the helper's stdout closes. Dropping it kills the helper.
pub struct JsonLines {
    child: Child,
    stdin: Option<ChildStdin>,
    events: Receiver<Value>,
}

impl JsonLines {
    pub fn spawn(path: &Path, args: &[&str]) -> Result<Self> {
        let mut cmd = Command::new(path);
        cmd.args(args);
        Self::spawn_command(cmd)
    }

    /// Like [`JsonLines::spawn`] for a prepared command (environment, working folder). Its
    /// stdin, stdout and stderr are replaced by pipes; stderr lines go to `tracing` at debug.
    pub fn spawn_command(mut cmd: Command) -> Result<Self> {
        let program = cmd.get_program().to_string_lossy().into_owned();
        let mut child = crate::hide_console(&mut cmd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Other(format!("cannot start {program}: {e}")))?;
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::Other(format!("{program}: no stdout")))?;
        let (tx, events) = mpsc::channel();
        std::thread::Builder::new()
            .name("jsonl-read".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if line.trim().is_empty() {
                        continue;
                    }
                    match serde_json::from_str::<Value>(&line) {
                        Ok(v) => {
                            if tx.send(v).is_err() {
                                break;
                            }
                        }
                        Err(e) => tracing::warn!("helper printed a line that is not JSON: {e}"),
                    }
                }
            })
            .map_err(Error::Io)?;
        if let Some(stderr) = child.stderr.take() {
            std::thread::Builder::new()
                .name("jsonl-stderr".into())
                .spawn(move || {
                    for line in BufReader::new(stderr).lines().map_while(|l| l.ok()) {
                        tracing::debug!("helper: {line}");
                    }
                })
                .map_err(Error::Io)?;
        }
        Ok(Self {
            child,
            stdin,
            events,
        })
    }

    pub fn send(&mut self, v: &Value) -> Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| Error::Other("the helper's stdin is closed".into()))?;
        let mut line = serde_json::to_vec(v).map_err(|e| Error::Json(e.to_string()))?;
        line.push(b'\n');
        stdin.write_all(&line).map_err(Error::Io)?;
        stdin.flush().map_err(Error::Io)
    }

    pub fn events(&self) -> &Receiver<Value> {
        &self.events
    }

    pub fn recv_timeout(&self, timeout: Duration) -> std::result::Result<Value, RecvTimeoutError> {
        self.events.recv_timeout(timeout)
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Closes the helper's stdin (it exits on its own) and waits up to `grace` for it. Returns
    /// its exit status, or `None` if it was still running and has been killed.
    pub fn close(mut self, grace: Duration) -> Option<ExitStatus> {
        self.stdin = None;
        let deadline = Instant::now() + grace;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                _ => return None,
            }
        }
    }
}

impl Drop for JsonLines {
    fn drop(&mut self) {
        self.stdin = None;
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    fn sh(script: &str) -> JsonLines {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        JsonLines::spawn_command(cmd).expect("spawn sh")
    }

    #[test]
    fn lines_go_out_and_events_come_back() {
        let mut h =
            sh(r#"echo '{"ev":"ready","v":1}'; while read -r l; do printf "%s\n" "$l"; done"#);
        let t = Duration::from_secs(5);
        assert_eq!(
            h.recv_timeout(t).expect("ready"),
            json!({"ev":"ready","v":1})
        );
        h.send(&json!({"cmd":"list","device":"a b\nc"}))
            .expect("send");
        assert_eq!(
            h.recv_timeout(t).expect("echo"),
            json!({"cmd":"list","device":"a b\nc"})
        );
        let status = h
            .close(Duration::from_secs(1))
            .expect("exits once stdin closes");
        assert!(status.success());
    }

    #[test]
    fn lines_that_are_not_json_are_skipped() {
        let h = sh(r#"echo 'hello'; echo; echo '{"ev":"x"}'"#);
        assert_eq!(
            h.recv_timeout(Duration::from_secs(5)).expect("event"),
            json!({"ev":"x"})
        );
        assert_eq!(
            h.recv_timeout(Duration::from_secs(5)),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn dropping_kills_a_helper_that_ignores_stdin() {
        let h = sh("trap '' TERM; exec sleep 30");
        let pid = h.id();
        let started = Instant::now();
        drop(h);
        assert!(started.elapsed() < Duration::from_secs(5));
        // SAFETY: signal 0 only checks whether the process exists.
        let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
        assert!(!alive, "the helper is still running");
    }

    #[test]
    fn close_kills_after_the_grace_period() {
        let h = sh("trap '' TERM; exec sleep 30");
        assert!(h.close(Duration::from_millis(100)).is_none());
    }

    #[test]
    fn a_missing_helper_is_an_error() {
        let err = JsonLines::spawn(Path::new("/nonexistent/sc-companion"), &["link"])
            .err()
            .expect("no such file")
            .to_string();
        assert!(err.contains("/nonexistent/sc-companion"), "{err}");
    }
}
