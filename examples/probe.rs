fn main() {
    let p = std::env::args().nth(1).unwrap();
    let s = std::fs::read_to_string(p).unwrap();
    let out = fastmd::to_html(&s);
    eprintln!("in {} out {}", s.len(), out.len());
}
