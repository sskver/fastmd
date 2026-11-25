use std::io::{Read, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let src = if let Some(path) = args.first() {
        std::fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("error reading {path}: {e}");
            std::process::exit(1);
        })
    } else {
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf).unwrap();
        buf
    };
    let html = fastmd::to_html(&src);
    let stdout = std::io::stdout();
    let mut w = stdout.lock();
    w.write_all(html.as_bytes()).unwrap();
}
