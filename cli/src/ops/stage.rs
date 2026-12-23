//! What the desktop hosts share: a prebuilt program, copied beside an app's data
//! and started as a child (LLP 1271.001 D5).
use super::dev::watch::InputWatch;
use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// The program installed beside `exact`, and what it answers to `--protocol`.
pub(super) fn installed(program: &str) -> (PathBuf, Option<String>) {
    let path = std::env::current_exe()
        .map(|exe| exe.with_file_name(program))
        .unwrap_or_else(|_| program.into());
    let output = Command::new(&path).arg("--protocol").output();
    let answer = output
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
    (path, answer)
}

/// Start `command` and wait for `ready`, which it prints after its first frame.
/// It closes when its standard input ends.
pub(super) fn launch(command: &mut Command, limit: Duration, host: &str) -> Result<Child, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let mut reader = BufReader::new(stdout);
        let _ = reader.read_line(&mut line);
        let _ = sender.send(line);
        // An in-process reload can report another first frame.
        let _ = std::io::copy(&mut reader, &mut std::io::sink());
    });
    if receiver
        .recv_timeout(limit)
        .is_ok_and(|s| s.trim() == "ready")
    {
        return Ok(child);
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(format!("{host} desktop did not present its first frame"))
}

/// One build of an app that `develop` can show.
pub(super) trait Product {
    fn launch(&self, root: &Path) -> Result<Child, String>;
    /// Whether two copies can run at once. Otherwise the old one closes first.
    fn overlaps(&self) -> bool;
    /// Why the open window must stay as it is.
    fn held(&self) -> Option<&'static str> {
        None
    }
}

/// Show the app and replace it after each saved change that builds.
/// Returns the number of builds shown when the person closes the window.
pub(super) fn develop<P: Product>(
    root: &Path,
    host: &str,
    mut inputs: InputWatch,
    mut current: P,
    build: impl Fn() -> Result<P, String>,
) -> Result<u64, String> {
    let mut child = current.launch(root)?;
    let mut count = 1;
    loop {
        thread::sleep(Duration::from_millis(180));
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return if status.success() {
                Ok(count)
            } else {
                Err(format!("{host} host exited {status}"))
            };
        }
        let mut changed = false;
        inputs.rebuild(false, |_| changed = true);
        if !changed {
            continue;
        }
        let next = match build() {
            Ok(next) => next,
            Err(e) => {
                eprintln!("{e}");
                continue;
            }
        };
        if let Some(why) = current.held().or(next.held()) {
            eprintln!("{why}");
            continue;
        }
        let candidate = match next.overlaps().then(|| next.launch(root)).transpose() {
            Ok(opened) => opened,
            Err(e) => {
                eprintln!("{e}");
                continue;
            }
        };
        drop(child.stdin.take());
        let status = child.wait().map_err(|e| e.to_string())?;
        if !status.success() {
            if let Some(mut opened) = candidate {
                drop(opened.stdin.take());
                let _ = opened.wait();
            }
            return Err(format!(
                "{host} host exited {status} while closing the previous session"
            ));
        }
        match candidate.map_or_else(|| next.launch(root), Ok) {
            Ok(replacement) => {
                child = replacement;
                current = next;
                count += 1;
            }
            Err(e) => {
                eprintln!("{e}");
                child = current.launch(root)?;
            }
        }
    }
}
