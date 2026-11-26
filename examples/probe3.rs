fn main() {
    for s in ["5*6*78\n", "*foo**bar**baz*\n"] {
        println!("{:?} -> {:?}", s, fastmd::to_html(s));
    }
}
