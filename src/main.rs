use std::io::{ErrorKind, Read, Write};
use std::process::exit;

const HELP: &str = "\
fastmd: markdown to html

usage: fastmd [options] [file.md]

reads stdin without a file, or if the file is `-`, and writes html to stdout

  --gfm          tables, task lists, footnotes, autolinks and ~one tilde~ strikethrough
  --safe         no raw html, no javascript: urls
  -h, --help     show this
  -V, --version  show the version
";

fn fail(code: i32, msg: &str) -> ! {
    eprintln!("fastmd: {msg}");
    exit(code)
}

/// write all of it. a reader that has seen enough (`fastmd big.md | head`) is no error
fn print(s: &str) {
    let mut w = std::io::stdout().lock();
    if let Err(e) = w.write_all(s.as_bytes()).and_then(|()| w.flush()) {
        if e.kind() != ErrorKind::BrokenPipe {
            fail(1, &format!("cannot write the output: {e}"));
        }
    }
}

fn main() {
    let (mut gfm, mut safe, mut flags) = (false, false, true);
    let mut file = None;
    for a in std::env::args_os().skip(1) {
        match a.to_str() {
            Some("--gfm") if flags => gfm = true,
            Some("--safe") if flags => safe = true,
            Some("-h" | "--help") if flags => return print(HELP),
            Some("-V" | "--version") if flags => return print(concat!("fastmd ", env!("CARGO_PKG_VERSION"), "\n")),
            // what follows is a file name, whatever it looks like
            Some("--") if flags => flags = false,
            Some(s) if flags && s.len() > 1 && s.starts_with('-') => fail(2, &format!("unknown option {s}, see --help")),
            _ if file.is_some() => fail(2, "one file at a time, see --help"),
            _ => file = Some(a),
        }
    }
    let mut src = String::new();
    let (name, read) = match &file {
        Some(f) if !flags || f != "-" => {
            (f.to_string_lossy(), std::fs::File::open(f).and_then(|mut f| f.read_to_string(&mut src)))
        }
        _ => ("stdin".into(), std::io::stdin().lock().read_to_string(&mut src)),
    };
    if let Err(e) = read {
        fail(1, &format!("cannot read {name}: {e}"));
    }
    let opt = fastmd::Options {
        tables: gfm,
        tasklists: gfm,
        footnotes: gfm,
        autolinks: gfm,
        single_tilde: gfm,
        safe,
        ..Default::default()
    };
    print(&fastmd::to_html_opt(&src, &opt));
}
