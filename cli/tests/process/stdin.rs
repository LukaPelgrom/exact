use std::process::Command;

/// `exact check --stdin` refuses stdin that is not UTF-8, or is over its
/// 16 MiB bound, as the caller's input (`cli.argument-malformed`, exit 2),
/// as `--overlays-stdin` does: `cli.internal` is for a defect in exact.
#[test]
fn check_stdin_that_is_not_text_is_refused_as_usage() {
    use std::io::Write;
    use std::process::Stdio;
    for input in [vec![b'a', 0xff, b'b'], vec![b'a'; 16 * 1024 * 1024 + 1]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(["check", "--stdin", "--json"])
            .current_dir(env!("CARGO_TARGET_TMPDIR"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // The reader stops past the bound, so the rest may meet a closed pipe.
        let _ = child.stdin.take().unwrap().write_all(&input);
        let out = child.wait_with_output().unwrap();
        let envelope: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(2), "{envelope}");
        assert_eq!(
            envelope["findings"][0]["id"], "cli.argument-malformed",
            "{envelope}"
        );
    }
}
