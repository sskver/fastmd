use std::time::Instant;
fn main() {
    let src = std::fs::read_to_string("corpus/spec-0.31.2.txt").unwrap();
    let b = src.as_bytes();
    let mut trefs = 0u128; let mut tblocks = 0u128;
    for _ in 0..200 {
        let t0 = Instant::now();
        let refs = fastmd::refs_pub_scan(b);
        trefs += t0.elapsed().as_micros();
        let t1 = Instant::now();
        let out = fastmd::to_html_with(b, refs);
        tblocks += t1.elapsed().as_micros();
        std::hint::black_box(&out);
    }
    println!("refs scan: {}us  blocks+inline: {}us", trefs / 200, tblocks / 200);
}
