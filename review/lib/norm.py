# Reimplementation of commonmark-spec test/normalize.py (0.31.2) logic.
from html.parser import HTMLParser
from html.entities import name2codepoint
import re, html
whitespace_re = re.compile(r'\s+')
BLOCK = set(['article','header','aside','hgroup','blockquote','hr','iframe','body','li','map','button','object','canvas','ol','caption','output','col','p','colgroup','pre','dd','progress','div','section','dl','table','td','dt','tbody','embed','textarea','fieldset','tfoot','figcaption','th','figure','thead','footer','tr','form','ul','h1','h2','h3','h4','h5','h6','video','script','style'])
class P(HTMLParser):
    def __init__(self):
        HTMLParser.__init__(self); self.convert_charrefs=False
        self.last="starttag"; self.in_pre=False; self.output=""; self.last_tag=""
    def handle_data(self, data):
        after_tag = self.last in ("endtag","starttag")
        after_block = after_tag and self.last_tag in BLOCK
        if after_tag and self.last_tag == "br": data = data.lstrip('\n')
        if not self.in_pre: data = whitespace_re.sub(' ', data)
        if after_block and not self.in_pre:
            if self.last == "starttag": data = data.lstrip()
            elif self.last == "endtag": data = data.strip()
        self.output += data; self.last="data"
    def handle_endtag(self, tag):
        if tag == "pre": self.in_pre=False
        elif tag in BLOCK: self.output=self.output.rstrip()
        self.output += "</"+tag+">"; self.last_tag=tag; self.last="endtag"
    def handle_starttag(self, tag, attrs):
        if tag == "pre": self.in_pre=True
        if tag in BLOCK: self.output=self.output.rstrip()
        self.output += "<"+tag
        if attrs:
            attrs.sort()
            for (k,v) in attrs:
                self.output += " "+k
                if v is not None: self.output += '="'+html.escape(v,quote=True)+'"'
        self.output += ">"; self.last_tag=tag; self.last="starttag"
    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs); self.last_tag=tag; self.last="endtag"
    def handle_comment(self, data): self.output += '<!--'+data+'-->'; self.last="comment"
    def handle_decl(self, data): self.output += '<!'+data+'>'; self.last="decl"
    def unknown_decl(self, data): self.output += '<!'+data+'>'; self.last="decl"
    def handle_pi(self, data): self.output += '<?'+data+'>'; self.last="pi"
    def handle_entityref(self, name):
        c = chr(name2codepoint[name]) if name in name2codepoint else None
        self.out_char(c, '&'+name+';'); self.last="ref"
    def handle_charref(self, name):
        try: c = chr(int(name[1:],16)) if name.startswith(('x','X')) else chr(int(name))
        except (ValueError, OverflowError): c=None
        self.out_char(c, '&'+name+';'); self.last="ref"
    def out_char(self, c, fb):
        self.output += {'<':'&lt;','>':'&gt;','&':'&amp;','"':'&quot;'}.get(c, fb if c is None else c)
chunk_re = re.compile(r"(\<!\[CDATA\[.*?\]\]\>|\<[^>]*\>|[^<]+)")
def normalize_html(h):
    p = P()
    for m in chunk_re.finditer(h):
        if m.group(0)[:8] == "<![CDATA": p.output += m.group(0)
        else: p.feed(m.group(0))
    p.close(); return p.output
