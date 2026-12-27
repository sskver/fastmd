//! the command line tool: what it prints, and that a mistake is a message and not a panic

use std::io::{Read, Write};
use std::process::{Command, Output, Stdio};

fn run(args: &[&str], stdin: &[u8]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_fastmd"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // a run that stops at a bad option may not read its input
    let _ = c.stdin.take().unwrap().write_all(stdin);
    c.wait_with_output().unwrap()
}

fn ok(args: &[&str], stdin: &str) -> String {
    let o = run(args, stdin.as_bytes());
    assert!(o.status.success() && o.stderr.is_empty(), "{args:?}: {o:?}");
    String::from_utf8(o.stdout).unwrap()
}

fn fails(args: &[&str], stdin: &[u8], code: i32, says: &str) {
    let o = run(args, stdin);
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(code), "{args:?}: {err}");
    assert!(o.stdout.is_empty() && err.starts_with("fastmd: ") && err.contains(says) && !err.contains("panicked"), "{err}");
}

#[test]
fn converts_stdin_and_files() {
    assert_eq!(ok(&[], "# hi ~x~"), "<h1>hi ~x~</h1>\n");
    assert_eq!(ok(&["-"], "# hi"), "<h1>hi</h1>\n");
    assert_eq!(ok(&["--gfm"], "~x~"), "<p><del>x</del></p>\n");
    assert_eq!(ok(&["--safe"], "x <b>"), "<p>x <!-- raw HTML omitted --></p>\n");
    assert_eq!(ok(&[], ""), "");
    let readme = concat!(env!("CARGO_MANIFEST_DIR"), "/README.md");
    let want = fastmd::to_html(&std::fs::read_to_string(readme).unwrap());
    assert_eq!(ok(&[readme], ""), want);
    assert_eq!(ok(&["--", readme], ""), want);
}

#[test]
fn help_and_version() {
    for a in ["-h", "--help"] {
        assert!(ok(&[a], "").contains("usage: fastmd"));
    }
    for a in ["-V", "--version"] {
        assert_eq!(ok(&[a], ""), format!("fastmd {}\n", env!("CARGO_PKG_VERSION")));
    }
}

#[test]
fn mistakes_are_messages() {
    fails(&["--gmf"], b"", 2, "--gmf");
    fails(&["a.md", "b.md"], b"", 2, "one file");
    fails(&["no/such/file.md"], b"", 1, "no/such/file.md");
    fails(&["--", "--gfm"], b"", 1, "--gfm");
    fails(&[], b"ok \xff\xfe", 1, "stdin");
}

#[test]
fn a_closed_pipe_is_no_error() {
    let mut c = Command::new(env!("CARGO_BIN_EXE_fastmd"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // more than a pipe holds, and nobody reads it
    drop(c.stdout.take());
    c.stdin.take().unwrap().write_all("# hello\n".repeat(100_000).as_bytes()).unwrap();
    let mut err = String::new();
    c.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(c.wait().unwrap().success() && err.is_empty(), "{err}");
}
