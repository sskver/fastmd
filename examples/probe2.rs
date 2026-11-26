fn main() {
    for s in [
        "foo <?php echo $a; ?>\n",
        "foo <!ELEMENT br EMPTY>\n",
        "a <!-- b\n\nc <? d\n\ne <![CDATA[f]]>\n\ng <b>h</b> i\n\n<j k=\"l\">m\n\n<!-->\nn\n",
    ] {
        println!("{:?}", fastmd::to_html(s));
    }
}
