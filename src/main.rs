use std::io::{Read, Write};

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let gfm = args.iter().any(|a| a == "--gfm");
    let safe = args.iter().any(|a| a == "--safe");
    args.retain(|a| a != "--gfm" && a != "--safe");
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
    let opt = fastmd::Options {
        tables: gfm,
        tasklists: gfm,
        footnotes: gfm,
        autolinks: gfm,
        single_tilde: gfm,
        safe,
        ..Default::default()
    };
    let html = if std::env::var_os("FASTMD_CORE").is_some() { fastmd::to_html_core(&src, &opt) } else { fastmd::to_html_opt(&src, &opt) };
    let stdout = std::io::stdout();
    let mut w = stdout.lock();
    w.write_all(html.as_bytes()).unwrap();
}
