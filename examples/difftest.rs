use pulldown_cmark::{html, Options, Parser};
fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let fm = std::env::args().nth(2).is_some_and(|a| a == "fm");
    let mut fails = 0;
    let mut total = 0;
    let mut pdl_opts = Options::all();
    pdl_opts.remove(Options::ENABLE_SMART_PUNCTUATION);
    pdl_opts.remove(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    for f in std::fs::read_dir(dir).unwrap() {
        let path = f.unwrap().path();
        if path.extension().is_none_or(|e| e != "md") { continue; }
        total += 1;
        let src = std::fs::read_to_string(&path).unwrap();
        let ours = if fm {
            fastmd::to_html_opt(&src, &fastmd::Options { front_matter: true, ..Default::default() })
        } else {
            fastmd::to_html(&src)
        };
        let mut theirs = String::new();
        html::push_html(&mut theirs, Parser::new_ext(&src, pdl_opts));
        let norm = |s: &str| -> String {
            s.replace("&quot;", "\"").lines().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n").trim().to_string()
        };
        if norm(&ours) != norm(&theirs) {
            fails += 1;
            eprintln!("MISMATCH {}", path.file_name().unwrap().to_string_lossy());
            let (no, nt) = (norm(&ours), norm(&theirs));
            let a: Vec<&str> = no.lines().collect();
            let b: Vec<&str> = nt.lines().collect();
            for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
                if x != y {
                    eprintln!("  line {}: ours: {}\n  line {}: pdl : {}", i + 1, x, i + 1, y);
                    break;
                }
            }
        }
    }
    println!("difftest: {}/{} match", total - fails, total);
}
