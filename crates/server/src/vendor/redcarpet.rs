pub const MAX_NESTING: usize = 16;

pub const REF_TABLE_SIZE: usize = 8;

pub const MKD_LIST_ORDERED: u32 = 1;
pub const MKD_LI_BLOCK: u32 = 2;
pub const MKD_LI_END: u32 = 8;

pub const ESCAPE_CHARS: &[u8] = b"\\`*_{}[]()#+-.!:|&<>^~=";

pub const BLOCK_TAGS: [&str; 44] = [
    "abbr",
    "address",
    "article",
    "aside",
    "audio",
    "blockquote",
    "canvas",
    "center",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "iframe",
    "ins",
    "math",
    "nav",
    "noscript",
    "ol",
    "output",
    "p",
    "pre",
    "script",
    "section",
    "style",
    "summary",
    "table",
    "tfoot",
    "ul",
    "video",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub escape_html: bool,
    pub no_images: bool,
    pub no_links: bool,
    pub no_html: bool,
    pub hard_wrap: bool,
    pub xhtml: bool,
    pub safe_links_only: bool,
}

impl Flags {
    pub fn renders_images(self) -> bool {
        !self.no_images
    }

    pub fn renders_links(self) -> bool {
        !self.no_links
    }

    pub fn renders_blockhtml(self) -> bool {
        !self.no_html && !self.escape_html
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Autolink {
    None,
    Normal,
    Email,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Active {
    None,
    Emphasis,
    Codespan,
    Linebreak,
    Link,
    Langle,
    Escape,
    Entity,
}

#[derive(Debug, Clone)]
struct LinkRef {
    id: u32,
    link: Vec<u8>,
    title: Vec<u8>,
}

struct Parser {
    flags: Flags,
    refs: [Vec<LinkRef>; REF_TABLE_SIZE],
    span_depth: usize,
    block_depth: usize,
    in_link_body: bool,
    active: [Active; 256],
}

pub fn render(document: &[u8], flags: Flags) -> Vec<u8> {
    let mut parser = Parser::new(flags);
    parser.render(document)
}

fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\n'
}

fn is_alnum(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

fn ascii_downcase(c: u8) -> u8 {
    c.to_ascii_lowercase()
}

fn hash_link_ref(name: &[u8]) -> u32 {
    let mut hash: u32 = 0;
    for byte in name {
        hash = (ascii_downcase(*byte) as u32)
            .wrapping_add(hash << 6)
            .wrapping_add(hash << 16)
            .wrapping_sub(hash);
    }
    hash
}

fn find_block_tag(name: &[u8]) -> Option<&'static str> {
    if name.is_empty() || name.len() > 10 {
        return None;
    }
    BLOCK_TAGS.iter().copied().find(|tag| {
        tag.len() == name.len()
            && tag
                .as_bytes()
                .iter()
                .zip(name)
                .all(|(a, b)| *a == ascii_downcase(*b))
    })
}

pub fn escape_html(out: &mut Vec<u8>, source: &[u8]) {
    for byte in source {
        match byte {
            b'"' => out.extend_from_slice(b"&quot;"),
            b'&' => out.extend_from_slice(b"&amp;"),
            b'\'' => out.extend_from_slice(b"&#39;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            other => out.push(*other),
        }
    }
}

const HREF_SAFE: [bool; 256] = href_safe_table();

const fn href_safe_table() -> [bool; 256] {
    let mut table = [false; 256];
    let mut index = 0;
    while index < 256 {
        let byte = index as u8;
        table[index] = matches!(byte,
            b'0'..=b'9'
                | b'A'..=b'Z'
                | b'a'..=b'z'
                | b'!'
                | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b'-'
                | b'.'
                | b'/'
                | b':'
                | b';'
                | b'='
                | b'?'
                | b'@'
                | b'_'
                | b'~');
        index += 1;
    }
    table
}

pub fn escape_href(out: &mut Vec<u8>, source: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in source {
        if HREF_SAFE[*byte as usize] {
            out.push(*byte);
        } else if *byte == b'\'' {
            out.extend_from_slice(b"&#x27;");
        } else {
            out.push(b'%');
            out.push(HEX[(*byte >> 4) as usize]);
            out.push(HEX[(*byte & 0xF) as usize]);
        }
    }
}

fn is_safe_link(link: &[u8]) -> bool {
    const VALID: [&[u8]; 6] = [b"http://", b"https://", b"ftp://", b"mailto:", b"/", b"#"];
    for prefix in VALID {
        if link.len() > prefix.len() && link[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return is_alnum(link[prefix.len()]);
        }
    }
    false
}

fn unscape_text(out: &mut Vec<u8>, src: &[u8]) {
    let mut i = 0;
    while i < src.len() {
        let org = i;
        while i < src.len() && src[i] != b'\\' {
            i += 1;
        }
        if i > org {
            out.extend_from_slice(&src[org..i]);
        }
        if i + 1 >= src.len() {
            break;
        }
        out.push(src[i + 1]);
        i += 2;
    }
}

fn is_empty(data: &[u8]) -> usize {
    let mut i = 0;
    while i < data.len() && data[i] != b'\n' {
        if data[i] != b' ' {
            return 0;
        }
        i += 1;
    }
    i + 1
}

fn is_hrule(data: &[u8]) -> bool {
    let size = data.len();
    if size < 3 {
        return false;
    }
    let mut i = 0;
    if data[0] == b' ' {
        i += 1;
        if data[1] == b' ' {
            i += 1;
            if data[2] == b' ' {
                i += 1;
            }
        }
    }

    if i + 2 >= size || (data[i] != b'*' && data[i] != b'-' && data[i] != b'_') {
        return false;
    }
    let c = data[i];

    let mut n = 0;
    while i < size && data[i] != b'\n' {
        if data[i] == c {
            n += 1;
        } else if data[i] != b' ' {
            return false;
        }
        i += 1;
    }

    n >= 3
}

fn is_atxheader(data: &[u8]) -> bool {
    !data.is_empty() && data[0] == b'#'
}

fn is_headerline(data: &[u8]) -> u32 {
    let size = data.len();
    if size == 0 {
        return 0;
    }
    if data[0] == b'=' {
        let mut i = 1;
        while i < size && data[i] == b'=' {
            i += 1;
        }
        while i < size && data[i] == b' ' {
            i += 1;
        }
        return if i >= size || data[i] == b'\n' { 1 } else { 0 };
    }
    if data[0] == b'-' {
        let mut i = 1;
        while i < size && data[i] == b'-' {
            i += 1;
        }
        while i < size && data[i] == b' ' {
            i += 1;
        }
        return if i >= size || data[i] == b'\n' { 2 } else { 0 };
    }
    0
}

fn is_next_headerline(data: &[u8]) -> u32 {
    let mut i = 0;
    while i < data.len() && data[i] != b'\n' {
        i += 1;
    }
    i += 1;
    if i >= data.len() {
        return 0;
    }
    is_headerline(&data[i..])
}

fn prefix_quote(data: &[u8]) -> usize {
    let size = data.len();
    let mut i = 0;
    if i < size && data[i] == b' ' {
        i += 1;
    }
    if i < size && data[i] == b' ' {
        i += 1;
    }
    if i < size && data[i] == b' ' {
        i += 1;
    }

    if i < size && data[i] == b'>' {
        if i + 1 < size && data[i + 1] == b' ' {
            return i + 2;
        }
        return i + 1;
    }
    0
}

fn prefix_code(data: &[u8]) -> usize {
    if data.len() > 3 && data[0] == b' ' && data[1] == b' ' && data[2] == b' ' && data[3] == b' ' {
        return 4;
    }
    0
}

fn prefix_oli(data: &[u8]) -> usize {
    let size = data.len();
    let mut i = 0;
    if i < size && data[i] == b' ' {
        i += 1;
    }
    if i < size && data[i] == b' ' {
        i += 1;
    }
    if i < size && data[i] == b' ' {
        i += 1;
    }

    if i >= size || !data[i].is_ascii_digit() {
        return 0;
    }
    while i < size && data[i].is_ascii_digit() {
        i += 1;
    }
    if i + 1 >= size || data[i] != b'.' || data[i + 1] != b' ' {
        return 0;
    }
    if is_next_headerline(&data[i..]) != 0 {
        return 0;
    }
    i + 2
}

fn prefix_uli(data: &[u8]) -> usize {
    let size = data.len();
    let mut i = 0;
    if i < size && data[i] == b' ' {
        i += 1;
    }
    if i < size && data[i] == b' ' {
        i += 1;
    }
    if i < size && data[i] == b' ' {
        i += 1;
    }

    if i + 1 >= size
        || (data[i] != b'*' && data[i] != b'+' && data[i] != b'-')
        || data[i + 1] != b' '
    {
        return 0;
    }
    if is_next_headerline(&data[i..]) != 0 {
        return 0;
    }
    i + 2
}

fn is_mail_autolink(data: &[u8]) -> usize {
    let mut nb = 0;
    for (i, byte) in data.iter().enumerate() {
        if is_alnum(*byte) {
            continue;
        }
        match byte {
            b'@' => nb += 1,
            b'-' | b'.' | b'_' => {}
            b'>' => return if nb == 1 { i + 1 } else { 0 },
            _ => return 0,
        }
    }
    0
}

fn tag_length(data: &[u8]) -> (usize, Autolink) {
    let size = data.len();
    let mut autolink = Autolink::None;

    if size < 3 {
        return (0, autolink);
    }
    if data[0] != b'<' {
        return (0, autolink);
    }
    let mut i = if data[1] == b'/' { 2 } else { 1 };

    if !is_alnum(data[i]) {
        return (0, autolink);
    }

    while i < size && (is_alnum(data[i]) || data[i] == b'.' || data[i] == b'+' || data[i] == b'-') {
        i += 1;
    }

    if i > 1 && i < size && data[i] == b'@' {
        let j = is_mail_autolink(&data[i..]);
        if j != 0 {
            return (i + j, Autolink::Email);
        }
    }

    if i > 2 && i < size && data[i] == b':' {
        autolink = Autolink::Normal;
        i += 1;
    }

    if i >= size {
        autolink = Autolink::None;
    } else if autolink != Autolink::None {
        let j = i;
        while i < size {
            if data[i] == b'\\' {
                i += 2;
            } else if data[i] == b'>'
                || data[i] == b'\''
                || data[i] == b'"'
                || data[i] == b' '
                || data[i] == b'\n'
            {
                break;
            } else {
                i += 1;
            }
        }

        if i >= size {
            return (0, Autolink::None);
        }
        if i > j && data[i] == b'>' {
            return (i + 1, autolink);
        }
        autolink = Autolink::None;
    }

    while i < size && data[i] != b'>' {
        i += 1;
    }
    if i >= size {
        return (0, Autolink::None);
    }
    (i + 1, autolink)
}

fn find_emph_char(data: &[u8], c: u8) -> usize {
    let size = data.len();
    let mut i = 1;

    while i < size {
        while i < size && data[i] != c && data[i] != b'[' {
            i += 1;
        }
        if i == size {
            return 0;
        }
        if i > 0 && data[i - 1] == b'\\' {
            i += 1;
            continue;
        }
        if data[i] == c {
            return i;
        }

        if data[i] == b'`' {
            let mut span_nb = 0;
            let mut tmp_i = 0;

            while i < size && data[i] == b'`' {
                i += 1;
                span_nb += 1;
            }
            if i >= size {
                return 0;
            }

            let mut bt = 0;
            while i < size && bt < span_nb {
                if tmp_i == 0 && data[i] == c {
                    tmp_i = i;
                }
                if data[i] == b'`' {
                    bt += 1;
                } else {
                    bt = 0;
                }
                i += 1;
            }
            if i >= size {
                return tmp_i;
            }
        } else if data[i] == b'[' {
            let mut tmp_i = 0;

            i += 1;
            while i < size && data[i] != b']' {
                if tmp_i == 0 && data[i] == c {
                    tmp_i = i;
                }
                i += 1;
            }

            i += 1;
            while i < size && (data[i] == b' ' || data[i] == b'\n') {
                i += 1;
            }

            if i >= size {
                return tmp_i;
            }

            let cc = match data[i] {
                b'[' => b']',
                b'(' => b')',
                _ => {
                    if tmp_i != 0 {
                        return tmp_i;
                    }
                    continue;
                }
            };

            i += 1;
            while i < size && data[i] != cc {
                if tmp_i == 0 && data[i] == c {
                    tmp_i = i;
                }
                i += 1;
            }

            if i >= size {
                return tmp_i;
            }
            i += 1;
        }
    }
    0
}

impl Parser {
    fn new(flags: Flags) -> Self {
        let mut active = [Active::None; 256];
        active[b'*' as usize] = Active::Emphasis;
        active[b'_' as usize] = Active::Emphasis;
        active[b'`' as usize] = Active::Codespan;
        active[b'\n' as usize] = Active::Linebreak;
        if flags.renders_images() || flags.renders_links() {
            active[b'[' as usize] = Active::Link;
        }
        active[b'<' as usize] = Active::Langle;
        active[b'\\' as usize] = Active::Escape;
        active[b'&' as usize] = Active::Entity;

        Self {
            flags,
            refs: Default::default(),
            span_depth: 0,
            block_depth: 0,
            in_link_body: false,
            active,
        }
    }

    fn nested(&self) -> bool {
        self.span_depth + self.block_depth > MAX_NESTING
    }

    fn add_link_ref(&mut self, name: &[u8], link: Vec<u8>, title: Vec<u8>) {
        let id = hash_link_ref(name);
        self.refs[(id as usize) % REF_TABLE_SIZE].insert(0, LinkRef { id, link, title });
    }

    fn find_link_ref(&self, name: &[u8]) -> Option<&LinkRef> {
        let hash = hash_link_ref(name);
        self.refs[(hash as usize) % REF_TABLE_SIZE]
            .iter()
            .find(|entry| entry.id == hash)
    }

    fn render(&mut self, document: &[u8]) -> Vec<u8> {
        let mut text: Vec<u8> = Vec::with_capacity(document.len());
        let mut beg = 0;

        if document.len() >= 3 && document[..3] == [0xEF, 0xBB, 0xBF] {
            beg = 3;
        }

        while beg < document.len() {
            if let Some(end) = self.scan_ref(document, beg) {
                beg = end;
                continue;
            }

            let mut end = beg;
            while end < document.len() && document[end] != b'\n' && document[end] != b'\r' {
                end += 1;
            }

            if end > beg {
                expand_tabs(&mut text, &document[beg..end]);
            }

            while end < document.len() && (document[end] == b'\n' || document[end] == b'\r') {
                if document[end] == b'\n'
                    || (end + 1 < document.len() && document[end + 1] != b'\n')
                {
                    text.push(b'\n');
                }
                end += 1;
            }

            beg = end;
        }

        let mut out = Vec::with_capacity(text.len() + (text.len() >> 1));
        if !text.is_empty() {
            if *text.last().expect("non-empty") != b'\n'
                && *text.last().expect("non-empty") != b'\r'
            {
                text.push(b'\n');
            }
            self.parse_block(&mut out, &text, 0, text.len());
        }
        out
    }

    fn scan_ref(&mut self, data: &[u8], beg: usize) -> Option<usize> {
        let end = data.len();
        if beg + 3 >= end {
            return None;
        }

        let mut i = 0;
        if data[beg] == b' ' {
            i = 1;
            if data[beg + 1] == b' ' {
                i = 2;
                if data[beg + 2] == b' ' {
                    i = 3;
                    if data[beg + 3] == b' ' {
                        return None;
                    }
                }
            }
        }
        i += beg;

        if data[i] != b'[' {
            return None;
        }
        i += 1;
        let id_offset = i;
        while i < end && data[i] != b'\n' && data[i] != b'\r' && data[i] != b']' {
            i += 1;
        }
        if i >= end || data[i] != b']' {
            return None;
        }
        let id_end = i;

        i += 1;
        if i >= end || data[i] != b':' {
            return None;
        }
        i += 1;
        while i < end && (data[i] == b'\t' || data[i] == b' ') {
            i += 1;
        }
        if i < end && (data[i] == b'\n' || data[i] == b'\r') {
            i += 1;
            if i < end && data[i] == b'\r' && data[i - 1] == b'\n' {
                i += 1;
            }
        }
        while i < end && (data[i] == b'\t' || data[i] == b' ') {
            i += 1;
        }
        if i >= end {
            return None;
        }

        if data[i] == b'<' {
            i += 1;
        }
        let link_offset = i;
        while i < end && data[i] != b' ' && data[i] != b'\n' && data[i] != b'\r' {
            i += 1;
        }
        let link_end = if i > 0 && data[i - 1] == b'>' {
            i - 1
        } else {
            i
        };

        while i < end && (data[i] == b'\t' || data[i] == b' ') {
            i += 1;
        }
        if i < end
            && data[i] != b'\n'
            && data[i] != b'\r'
            && data[i] != b'\''
            && data[i] != b'"'
            && data[i] != b'('
        {
            return None;
        }
        let mut line_end = 0;
        if i >= end || data[i] == b'\r' || data[i] == b'\n' {
            line_end = i;
        }
        if i + 1 < end && data[i] == b'\n' && data[i + 1] == b'\r' {
            line_end = i + 1;
        }

        if line_end != 0 {
            i = line_end + 1;
            while i < end && (data[i] == b'\t' || data[i] == b' ') {
                i += 1;
            }
        }

        let mut title_offset = 0;
        let mut title_end = 0;
        if i + 1 < end && (data[i] == b'\'' || data[i] == b'"' || data[i] == b'(') {
            i += 1;
            title_offset = i;
            while i < end && data[i] != b'\n' && data[i] != b'\r' {
                i += 1;
            }
            title_end = if i + 1 < end && data[i] == b'\n' && data[i + 1] == b'\r' {
                i + 1
            } else {
                i
            };
            i -= 1;
            while i > title_offset && data[i] == b' ' {
                i -= 1;
            }
            if i > title_offset && (data[i] == b'\'' || data[i] == b'"' || data[i] == b')') {
                line_end = title_end;
                title_end = i;
            }
        }

        if line_end == 0 || link_end == link_offset {
            return None;
        }

        let title = if title_end > title_offset {
            data[title_offset..title_end].to_vec()
        } else {
            Vec::new()
        };
        self.add_link_ref(
            &data[id_offset..id_end],
            data[link_offset..link_end].to_vec(),
            title,
        );

        Some(line_end)
    }
}

fn expand_tabs(out: &mut Vec<u8>, line: &[u8]) {
    let mut i = 0;
    let mut tab = 0;
    while i < line.len() {
        let org = i;
        while i < line.len() && line[i] != b'\t' {
            i += 1;
            tab += 1;
        }
        if i > org {
            out.extend_from_slice(&line[org..i]);
        }
        if i >= line.len() {
            break;
        }
        loop {
            out.push(b' ');
            tab += 1;
            if tab % 4 == 0 {
                break;
            }
        }
        i += 1;
    }
}

fn c_isspace(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

impl Parser {
    fn normal_text(&self, ob: &mut Vec<u8>, text: &[u8]) {
        escape_html(ob, text);
    }

    fn rndr_codespan(&self, ob: &mut Vec<u8>, text: &[u8]) -> bool {
        ob.extend_from_slice(b"<code>");
        escape_html(ob, text);
        ob.extend_from_slice(b"</code>");
        true
    }

    fn rndr_emphasis(&self, ob: &mut Vec<u8>, text: &[u8]) -> bool {
        if text.is_empty() {
            return false;
        }
        ob.extend_from_slice(b"<em>");
        ob.extend_from_slice(text);
        ob.extend_from_slice(b"</em>");
        true
    }

    fn rndr_double_emphasis(&self, ob: &mut Vec<u8>, text: &[u8]) -> bool {
        if text.is_empty() {
            return false;
        }
        ob.extend_from_slice(b"<strong>");
        ob.extend_from_slice(text);
        ob.extend_from_slice(b"</strong>");
        true
    }

    fn rndr_triple_emphasis(&self, ob: &mut Vec<u8>, text: &[u8]) -> bool {
        if text.is_empty() {
            return false;
        }
        ob.extend_from_slice(b"<strong><em>");
        ob.extend_from_slice(text);
        ob.extend_from_slice(b"</em></strong>");
        true
    }

    fn rndr_linebreak(&self, ob: &mut Vec<u8>) -> bool {
        ob.extend_from_slice(if self.flags.xhtml {
            b"<br/>\n"
        } else {
            b"<br>\n"
        });
        true
    }

    fn rndr_autolink(&self, ob: &mut Vec<u8>, link: &[u8], kind: Autolink) -> bool {
        if link.is_empty() {
            return false;
        }
        if self.flags.safe_links_only && !is_safe_link(link) && kind != Autolink::Email {
            return false;
        }

        ob.extend_from_slice(b"<a href=\"");
        if kind == Autolink::Email {
            ob.extend_from_slice(b"mailto:");
        }
        escape_href(ob, link);
        ob.extend_from_slice(b"\">");

        if link.len() >= 7 && &link[..7] == b"mailto:" {
            escape_html(ob, &link[7..]);
        } else {
            escape_html(ob, link);
        }

        ob.extend_from_slice(b"</a>");
        true
    }

    fn rndr_raw_html(&self, ob: &mut Vec<u8>, text: &[u8]) -> bool {
        if self.flags.escape_html {
            escape_html(ob, text);
            return true;
        }
        if self.flags.no_html {
            return true;
        }
        if self.flags.no_links && is_tag(text, "a") {
            return true;
        }
        if self.flags.no_images && is_tag(text, "img") {
            return true;
        }
        ob.extend_from_slice(text);
        true
    }

    fn rndr_link(&self, ob: &mut Vec<u8>, link: &[u8], title: &[u8], content: &[u8]) -> bool {
        if self.flags.safe_links_only && !is_safe_link(link) {
            return false;
        }

        ob.extend_from_slice(b"<a href=\"");
        if !link.is_empty() {
            escape_href(ob, link);
        }
        if !title.is_empty() {
            ob.extend_from_slice(b"\" title=\"");
            escape_html(ob, title);
        }
        ob.extend_from_slice(b"\">");
        if !content.is_empty() {
            ob.extend_from_slice(content);
        }
        ob.extend_from_slice(b"</a>");
        true
    }

    fn rndr_image(&self, ob: &mut Vec<u8>, link: &[u8], title: &[u8], alt: &[u8]) -> bool {
        if self.flags.safe_links_only && !is_safe_link(link) {
            return false;
        }

        ob.extend_from_slice(b"<img src=\"");
        if !link.is_empty() {
            escape_href(ob, link);
        }
        ob.extend_from_slice(b"\" alt=\"");
        if !alt.is_empty() {
            escape_html(ob, alt);
        }
        if !title.is_empty() {
            ob.extend_from_slice(b"\" title=\"");
            escape_html(ob, title);
        }
        ob.extend_from_slice(if self.flags.xhtml { b"\"/>" } else { b"\">" });
        true
    }

    fn rndr_blockcode(&self, ob: &mut Vec<u8>, text: &[u8]) {
        if !ob.is_empty() {
            ob.push(b'\n');
        }
        ob.extend_from_slice(b"<pre><code>");
        escape_html(ob, text);
        ob.extend_from_slice(b"</code></pre>\n");
    }

    fn rndr_blockquote(&self, ob: &mut Vec<u8>, text: &[u8]) {
        if !ob.is_empty() {
            ob.push(b'\n');
        }
        ob.extend_from_slice(b"<blockquote>\n");
        ob.extend_from_slice(text);
        ob.extend_from_slice(b"</blockquote>\n");
    }

    fn rndr_header(&self, ob: &mut Vec<u8>, text: &[u8], level: u32) {
        if !ob.is_empty() {
            ob.push(b'\n');
        }
        ob.extend_from_slice(format!("<h{level}>").as_bytes());
        ob.extend_from_slice(text);
        ob.extend_from_slice(format!("</h{level}>\n").as_bytes());
    }

    fn rndr_hrule(&self, ob: &mut Vec<u8>) {
        if !ob.is_empty() {
            ob.push(b'\n');
        }
        ob.extend_from_slice(if self.flags.xhtml {
            b"<hr/>\n"
        } else {
            b"<hr>\n"
        });
    }

    fn rndr_list(&self, ob: &mut Vec<u8>, text: &[u8], flags: u32) {
        if !ob.is_empty() {
            ob.push(b'\n');
        }
        ob.extend_from_slice(if flags & MKD_LIST_ORDERED != 0 {
            b"<ol>\n"
        } else {
            b"<ul>\n"
        });
        ob.extend_from_slice(text);
        ob.extend_from_slice(if flags & MKD_LIST_ORDERED != 0 {
            b"</ol>\n"
        } else {
            b"</ul>\n"
        });
    }

    fn rndr_listitem(&self, ob: &mut Vec<u8>, text: &[u8]) {
        ob.extend_from_slice(b"<li>");
        let mut size = text.len();
        while size > 0 && text[size - 1] == b'\n' {
            size -= 1;
        }
        ob.extend_from_slice(&text[..size]);
        ob.extend_from_slice(b"</li>\n");
    }

    fn rndr_paragraph(&self, ob: &mut Vec<u8>, text: &[u8]) {
        if !ob.is_empty() {
            ob.push(b'\n');
        }
        if text.is_empty() {
            return;
        }
        let mut i = 0;
        while i < text.len() && c_isspace(text[i]) {
            i += 1;
        }
        if i == text.len() {
            return;
        }

        ob.extend_from_slice(b"<p>");
        if self.flags.hard_wrap {
            while i < text.len() {
                let org = i;
                while i < text.len() && text[i] != b'\n' {
                    i += 1;
                }
                if i > org {
                    ob.extend_from_slice(&text[org..i]);
                }
                if i + 1 >= text.len() {
                    break;
                }
                self.rndr_linebreak(ob);
                i += 1;
            }
        } else {
            ob.extend_from_slice(&text[i..]);
        }
        ob.extend_from_slice(b"</p>\n");
    }

    fn rndr_raw_block(&self, ob: &mut Vec<u8>, text: &[u8]) {
        let mut size = text.len();
        while size > 0 && text[size - 1] == b'\n' {
            size -= 1;
        }
        let mut org = 0;
        while org < size && text[org] == b'\n' {
            org += 1;
        }
        if org >= size {
            return;
        }
        if !ob.is_empty() {
            ob.push(b'\n');
        }
        ob.extend_from_slice(&text[org..size]);
        ob.push(b'\n');
    }
}

pub fn is_tag(tag_data: &[u8], tagname: &str) -> bool {
    if tag_data.len() < 3 || tag_data[0] != b'<' {
        return false;
    }
    let mut i = 1;
    if tag_data[i] == b'/' {
        i += 1;
    }
    let name = tagname.as_bytes();
    let mut j = 0;
    while i < tag_data.len() {
        if j == name.len() {
            break;
        }
        if tag_data[i] != name[j] {
            return false;
        }
        i += 1;
        j += 1;
    }
    if i == tag_data.len() {
        return false;
    }
    c_isspace(tag_data[i]) || tag_data[i] == b'>'
}

impl Parser {
    fn parse_inline(&mut self, ob: &mut Vec<u8>, region: &[u8]) {
        if self.nested() {
            return;
        }

        let size = region.len();
        let mut i = 0;
        let mut end = 0;
        let mut consumed = 0;

        while i < size {
            let mut action = Active::None;
            while end < size {
                action = self.active[region[end] as usize];
                if action != Active::None {
                    break;
                }
                end += 1;
            }

            self.normal_text(ob, &region[i..end]);

            if end >= size {
                break;
            }
            i = end;

            let taken = match action {
                Active::Emphasis => self.char_emphasis(ob, region, i),
                Active::Codespan => self.char_codespan(ob, region, i),
                Active::Linebreak => self.char_linebreak(ob, region, i, i - consumed),
                Active::Link => self.char_link(ob, region, i, i - consumed),
                Active::Langle => self.char_langle_tag(ob, region, i),
                Active::Escape => self.char_escape(ob, region, i),
                Active::Entity => self.char_entity(ob, region, i),
                Active::None => 0,
            };

            if taken == 0 {
                end = i + 1;
            } else {
                i += taken;
                end = i;
                consumed = i;
            }
        }
    }

    fn char_emphasis(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize) -> usize {
        let d = &region[pos..];
        let c = d[0];
        let size = d.len();

        if size > 2 && d[1] != c {
            if is_space(d[1]) {
                return 0;
            }
            let ret = self.parse_emph1(ob, region, pos + 1, c);
            if ret == 0 {
                return 0;
            }
            return ret + 1;
        }

        if size > 3 && d[1] == c && d[2] != c {
            if is_space(d[2]) {
                return 0;
            }
            let ret = self.parse_emph2(ob, region, pos + 2, c);
            if ret == 0 {
                return 0;
            }
            return ret + 2;
        }

        if size > 4 && d[1] == c && d[2] == c && d[3] != c {
            if is_space(d[3]) {
                return 0;
            }
            let ret = self.parse_emph3(ob, region, pos + 3, c);
            if ret == 0 {
                return 0;
            }
            return ret + 3;
        }

        0
    }

    fn parse_emph1(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize, c: u8) -> usize {
        let d = &region[pos..];
        let size = d.len();
        let mut i = 0;

        if size > 1 && d[0] == c && d[1] == c {
            i = 1;
        }

        while i < size {
            let len = find_emph_char(&d[i..], c);
            if len == 0 {
                return 0;
            }
            i += len;
            if i >= size {
                return 0;
            }

            if d[i] == c && !is_space(d[i - 1]) {
                let mut work = Vec::new();
                self.span_depth += 1;
                self.parse_inline(&mut work, &region[pos..pos + i]);
                let rendered = self.rndr_emphasis(ob, &work);
                self.span_depth -= 1;
                return if rendered { i + 1 } else { 0 };
            }
        }
        0
    }

    fn parse_emph2(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize, c: u8) -> usize {
        let d = &region[pos..];
        let size = d.len();
        let mut i = 0;

        while i < size {
            let len = find_emph_char(&d[i..], c);
            if len == 0 {
                return 0;
            }
            i += len;

            if i + 1 < size && d[i] == c && d[i + 1] == c && i > 0 && !is_space(d[i - 1]) {
                let mut work = Vec::new();
                self.span_depth += 1;
                self.parse_inline(&mut work, &region[pos..pos + i]);
                let rendered = self.rndr_double_emphasis(ob, &work);
                self.span_depth -= 1;
                return if rendered { i + 2 } else { 0 };
            }
            i += 1;
        }
        0
    }

    fn parse_emph3(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize, c: u8) -> usize {
        let d = &region[pos..];
        let size = d.len();
        let mut i = 0;

        while i < size {
            let len = find_emph_char(&d[i..], c);
            if len == 0 {
                return 0;
            }
            i += len;

            if d[i] != c || is_space(d[i - 1]) {
                continue;
            }

            if i + 2 < size && d[i + 1] == c && d[i + 2] == c {
                let mut work = Vec::new();
                self.span_depth += 1;
                self.parse_inline(&mut work, &region[pos..pos + i]);
                let rendered = self.rndr_triple_emphasis(ob, &work);
                self.span_depth -= 1;
                return if rendered { i + 3 } else { 0 };
            } else if i + 1 < size && d[i + 1] == c {
                let len = self.parse_emph1(ob, region, pos - 2, c);
                return if len == 0 { 0 } else { len - 2 };
            } else {
                let len = self.parse_emph2(ob, region, pos - 1, c);
                return if len == 0 { 0 } else { len - 1 };
            }
        }
        0
    }

    fn char_codespan(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize) -> usize {
        let d = &region[pos..];
        let size = d.len();

        let mut nb = 0;
        while nb < size && d[nb] == b'`' {
            nb += 1;
        }

        let mut i = 0;
        let mut end = nb;
        while end < size && i < nb {
            if d[end] == b'`' {
                i += 1;
            } else {
                i = 0;
            }
            end += 1;
        }

        if i < nb && end >= size {
            return 0;
        }

        let mut f_begin = nb;
        while f_begin < end && d[f_begin] == b' ' {
            f_begin += 1;
        }

        let mut f_end = end - nb;
        while f_end > nb && d[f_end - 1] == b' ' {
            f_end -= 1;
        }

        let rendered = if f_begin < f_end {
            self.rndr_codespan(ob, &d[f_begin..f_end])
        } else {
            self.rndr_codespan(ob, &[])
        };

        if rendered {
            end
        } else {
            0
        }
    }

    fn char_linebreak(
        &mut self,
        ob: &mut Vec<u8>,
        region: &[u8],
        pos: usize,
        offset: usize,
    ) -> usize {
        if offset < 2 || region[pos - 1] != b' ' || region[pos - 2] != b' ' {
            return 0;
        }
        while !ob.is_empty() && *ob.last().expect("non-empty") == b' ' {
            ob.pop();
        }
        if self.rndr_linebreak(ob) {
            1
        } else {
            0
        }
    }

    fn char_escape(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize) -> usize {
        let d = &region[pos..];
        if d.len() > 1 {
            if !ESCAPE_CHARS.contains(&d[1]) {
                return 0;
            }
            self.normal_text(ob, &d[1..2]);
        } else if d.len() == 1 {
            ob.push(d[0]);
        }
        2
    }

    fn char_entity(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize) -> usize {
        let d = &region[pos..];
        let size = d.len();
        let mut end = 1;

        if end < size && d[end] == b'#' {
            end += 1;
        }
        while end < size && is_alnum(d[end]) {
            end += 1;
        }
        if end < size && d[end] == b';' {
            end += 1;
        } else {
            return 0;
        }

        ob.extend_from_slice(&d[..end]);
        end
    }

    fn char_langle_tag(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize) -> usize {
        let d = &region[pos..];
        let (end, altype) = tag_length(d);
        let mut ret = false;

        if end > 2 {
            if altype != Autolink::None && self.flags.renders_links() {
                let mut u_link = Vec::new();
                unscape_text(&mut u_link, &d[1..end - 1]);
                self.span_depth += 1;
                ret = self.rndr_autolink(ob, &u_link, altype);
                self.span_depth -= 1;
            } else {
                ret = self.rndr_raw_html(ob, &d[..end]);
            }
        }

        if ret {
            end
        } else {
            0
        }
    }

    fn char_link(&mut self, ob: &mut Vec<u8>, region: &[u8], pos: usize, offset: usize) -> usize {
        let d = &region[pos..];
        let size = d.len();
        let is_img = offset != 0 && region[pos - 1] == b'!';

        if (is_img && !self.flags.renders_images()) || (!is_img && !self.flags.renders_links()) {
            return 0;
        }

        let org_span_depth = self.span_depth;
        let mut i = 1;
        let mut level = 1;
        let mut text_has_nl = false;

        while i < size {
            if d[i] == b'\n' {
                text_has_nl = true;
            } else if d[i - 1] == b'\\' {
                i += 1;
                continue;
            } else if d[i] == b'[' {
                level += 1;
            } else if d[i] == b']' {
                level -= 1;
                if level <= 0 {
                    break;
                }
            }
            i += 1;
        }

        if i >= size {
            self.span_depth = org_span_depth;
            return 0;
        }

        let txt_e = i;
        i += 1;

        while i < size && is_space(d[i]) {
            i += 1;
        }

        let mut link: Option<Vec<u8>> = None;
        let mut title: Option<Vec<u8>> = None;

        if i < size && d[i] == b'(' {
            i += 1;
            while i < size && is_space(d[i]) {
                i += 1;
            }
            let link_b = i;
            let mut nb_p = 0;

            while i < size {
                if d[i] == b'\\' {
                    i += 2;
                } else if d[i] == b'(' && i != 0 {
                    nb_p += 1;
                    i += 1;
                } else if d[i] == b')' {
                    if nb_p == 0 {
                        break;
                    }
                    nb_p -= 1;
                    i += 1;
                } else if i >= 1 && is_space(d[i - 1]) && (d[i] == b'\'' || d[i] == b'"') {
                    break;
                } else {
                    i += 1;
                }
            }

            if i >= size {
                self.span_depth = org_span_depth;
                return 0;
            }
            let mut link_e = i;
            let mut title_b = 0;
            let mut title_e = 0;

            if d[i] == b'\'' || d[i] == b'"' {
                let qtype = d[i];
                let mut in_title = true;
                i += 1;
                title_b = i;

                while i < size {
                    if d[i] == b'\\' {
                        i += 2;
                    } else if d[i] == qtype {
                        in_title = false;
                        i += 1;
                    } else if d[i] == b')' && !in_title {
                        break;
                    } else {
                        i += 1;
                    }
                }

                if i >= size {
                    self.span_depth = org_span_depth;
                    return 0;
                }

                title_e = i - 1;
                while title_e > title_b && is_space(d[title_e]) {
                    title_e -= 1;
                }

                if d[title_e] != b'\'' && d[title_e] != b'"' {
                    title_b = 0;
                    title_e = 0;
                    link_e = i;
                }
            }

            while link_e > link_b && is_space(d[link_e - 1]) {
                link_e -= 1;
            }

            let mut link_b = link_b;
            if link_b < size && d[link_b] == b'<' {
                link_b += 1;
            }
            if link_e > 0 && d[link_e - 1] == b'>' {
                link_e -= 1;
            }

            if link_e > link_b {
                link = Some(d[link_b..link_e].to_vec());
            }
            if title_e > title_b {
                title = Some(d[title_b..title_e].to_vec());
            }

            i += 1;
        } else if i < size && d[i] == b'[' {
            i += 1;
            let link_b = i;
            while i < size && d[i] != b']' {
                i += 1;
            }
            if i >= size {
                self.span_depth = org_span_depth;
                return 0;
            }
            let link_e = i;

            let id = if link_b == link_e {
                self.reference_id(d, txt_e, text_has_nl)
            } else {
                d[link_b..link_e].to_vec()
            };

            match self.find_link_ref(&id) {
                Some(entry) => {
                    link = Some(entry.link.clone());
                    title = Some(entry.title.clone());
                }
                None => {
                    self.span_depth = org_span_depth;
                    return 0;
                }
            }
            i += 1;
        } else {
            let id = self.reference_id(d, txt_e, text_has_nl);
            match self.find_link_ref(&id) {
                Some(entry) => {
                    link = Some(entry.link.clone());
                    title = Some(entry.title.clone());
                }
                None => {
                    self.span_depth = org_span_depth;
                    return 0;
                }
            }
            i = txt_e + 1;
        }

        let mut content = Vec::new();
        if txt_e > 1 {
            if is_img {
                content.extend_from_slice(&d[1..txt_e]);
            } else {
                self.in_link_body = true;
                self.span_depth += 1;
                let owned = d[1..txt_e].to_vec();
                self.parse_inline(&mut content, &owned);
                self.span_depth -= 1;
                self.in_link_body = false;
            }
        }

        let mut u_link = Vec::new();
        if let Some(link) = link.as_deref() {
            unscape_text(&mut u_link, link);
        }

        let title = title.unwrap_or_default();
        let ret = if is_img {
            if !ob.is_empty() && *ob.last().expect("non-empty") == b'!' {
                ob.pop();
            }
            self.rndr_image(ob, &u_link, &title, &content)
        } else {
            self.rndr_link(ob, &u_link, &title, &content)
        };

        self.span_depth = org_span_depth;
        if ret {
            i
        } else {
            0
        }
    }

    fn reference_id(&self, d: &[u8], txt_e: usize, text_has_nl: bool) -> Vec<u8> {
        if text_has_nl {
            let mut out = Vec::new();
            for j in 1..txt_e {
                if d[j] != b'\n' {
                    out.push(d[j]);
                } else if d[j - 1] != b' ' {
                    out.push(b' ');
                }
            }
            out
        } else {
            d[1..txt_e].to_vec()
        }
    }
}

impl Parser {
    fn parse_block(&mut self, ob: &mut Vec<u8>, data: &[u8], from: usize, to: usize) {
        if self.nested() {
            return;
        }

        let mut beg = from;
        while beg < to {
            let txt = &data[beg..to];

            if is_atxheader(txt) {
                beg += self.parse_atxheader(ob, txt);
            } else if txt[0] == b'<' && self.flags.renders_blockhtml() && {
                let taken = self.parse_htmlblock(ob, txt, true);
                if taken != 0 {
                    beg += taken;
                    true
                } else {
                    false
                }
            } {
            } else if is_empty(txt) != 0 {
                beg += is_empty(txt);
            } else if is_hrule(txt) {
                self.rndr_hrule(ob);
                while beg < to && data[beg] != b'\n' {
                    beg += 1;
                }
                beg += 1;
            } else if prefix_quote(txt) != 0 {
                beg += self.parse_blockquote(ob, txt);
            } else if prefix_code(txt) != 0 {
                beg += self.parse_blockcode(ob, txt);
            } else if prefix_uli(txt) != 0 {
                beg += self.parse_list(ob, txt, 0);
            } else if prefix_oli(txt) != 0 {
                beg += self.parse_list(ob, txt, MKD_LIST_ORDERED);
            } else {
                beg += self.parse_paragraph(ob, txt);
            }
        }
    }

    fn parse_atxheader(&mut self, ob: &mut Vec<u8>, data: &[u8]) -> usize {
        let size = data.len();
        let mut level = 0;
        while level < size && level < 6 && data[level] == b'#' {
            level += 1;
        }

        let mut i = level;
        while i < size && data[i] == b' ' {
            i += 1;
        }

        let mut end = i;
        while end < size && data[end] != b'\n' {
            end += 1;
        }
        let skip = end;

        while end > 0 && data[end - 1] == b'#' {
            end -= 1;
        }
        while end > 0 && data[end - 1] == b' ' {
            end -= 1;
        }

        if end > i {
            let mut work = Vec::new();
            self.span_depth += 1;
            self.parse_inline(&mut work, &data[i..end]);
            self.span_depth -= 1;
            self.rndr_header(ob, &work, level as u32);
        }

        skip
    }

    fn parse_blockquote(&mut self, ob: &mut Vec<u8>, data: &[u8]) -> usize {
        let size = data.len();
        let mut work: Vec<u8> = Vec::new();
        let mut beg = 0;
        let mut end = 0;

        while beg < size {
            end = beg + 1;
            while end < size && data[end - 1] != b'\n' {
                end += 1;
            }

            let pre = prefix_quote(&data[beg..end]);
            if pre != 0 {
                beg += pre;
            } else if is_empty(&data[beg..end]) != 0
                && (end >= size || (prefix_quote(&data[end..]) == 0 && is_empty(&data[end..]) == 0))
            {
                break;
            }

            if beg < end {
                work.extend_from_slice(&data[beg..end]);
            }
            beg = end;
        }

        let mut out = Vec::new();
        self.block_depth += 1;
        self.parse_block(&mut out, &work, 0, work.len());
        self.rndr_blockquote(ob, &out);
        self.block_depth -= 1;
        end
    }

    fn parse_blockcode(&mut self, ob: &mut Vec<u8>, data: &[u8]) -> usize {
        let size = data.len();
        let mut work: Vec<u8> = Vec::new();
        let mut beg = 0;

        while beg < size {
            let mut end = beg + 1;
            while end < size && data[end - 1] != b'\n' {
                end += 1;
            }
            let pre = prefix_code(&data[beg..end]);

            if pre != 0 {
                beg += pre;
            } else if is_empty(&data[beg..end]) == 0 {
                break;
            }

            if beg < end {
                if is_empty(&data[beg..end]) != 0 {
                    work.push(b'\n');
                } else {
                    work.extend_from_slice(&data[beg..end]);
                }
            }
            beg = end;
        }

        while !work.is_empty() && *work.last().expect("non-empty") == b'\n' {
            work.pop();
        }
        work.push(b'\n');

        self.block_depth += 1;
        self.rndr_blockcode(ob, &work);
        self.block_depth -= 1;
        beg
    }

    fn parse_paragraph(&mut self, ob: &mut Vec<u8>, data: &[u8]) -> usize {
        let size = data.len();
        let mut i = 0;
        let mut end = 0;
        let mut level = 0;
        let mut last_is_empty = true;

        while i < size {
            end = i + 1;
            while end < size && data[end - 1] != b'\n' {
                end += 1;
            }

            if is_empty(&data[i..]) != 0 {
                break;
            }

            if !last_is_empty {
                level = is_headerline(&data[i..]);
                if level != 0 {
                    break;
                }
            }

            last_is_empty = false;

            if is_atxheader(&data[i..]) || is_hrule(&data[i..]) || prefix_quote(&data[i..]) != 0 {
                end = i;
                break;
            }

            i = end;
        }

        let mut work_size = i;
        while work_size > 0 && data[work_size - 1] == b'\n' {
            work_size -= 1;
        }

        if level == 0 {
            let mut tmp = Vec::new();
            self.block_depth += 1;
            self.parse_inline(&mut tmp, &data[..work_size]);
            self.rndr_paragraph(ob, &tmp);
            self.block_depth -= 1;
        } else {
            let mut work_start = 0;
            if work_size > 0 {
                let i = work_size;
                work_size -= 1;

                while work_size > 0 && data[work_size] != b'\n' {
                    work_size -= 1;
                }

                let beg = work_size + 1;
                while work_size > 0 && data[work_size - 1] == b'\n' {
                    work_size -= 1;
                }

                if work_size > 0 {
                    let mut tmp = Vec::new();
                    self.block_depth += 1;
                    self.parse_inline(&mut tmp, &data[work_start..work_start + work_size]);
                    self.rndr_paragraph(ob, &tmp);
                    self.block_depth -= 1;
                    work_start += beg;
                    work_size = i - beg;
                } else {
                    work_size = i;
                }
            }

            let mut header_work = Vec::new();
            self.span_depth += 1;
            self.parse_inline(&mut header_work, &data[work_start..work_start + work_size]);
            self.span_depth -= 1;
            self.rndr_header(ob, &header_work, level);
        }

        end
    }

    fn parse_list(&mut self, ob: &mut Vec<u8>, data: &[u8], flags: u32) -> usize {
        let size = data.len();
        let mut work = Vec::new();
        let mut flags = flags;
        let mut i = 0;

        self.block_depth += 1;
        while i < size {
            let j = self.parse_listitem(&mut work, &data[i..], &mut flags);
            i += j;
            if j == 0 || flags & MKD_LI_END != 0 {
                break;
            }
        }
        self.rndr_list(ob, &work, flags);
        self.block_depth -= 1;
        i
    }

    fn parse_listitem(&mut self, ob: &mut Vec<u8>, data: &[u8], flags: &mut u32) -> usize {
        let size = data.len();
        let mut orgpre = 0;
        while orgpre < 3 && orgpre < size && data[orgpre] == b' ' {
            orgpre += 1;
        }

        let mut beg = prefix_uli(data);
        if beg == 0 {
            beg = prefix_oli(data);
        }
        if beg == 0 {
            return 0;
        }

        let mut end = beg;
        while end < size && data[end - 1] != b'\n' {
            end += 1;
        }

        let mut work: Vec<u8> = Vec::new();
        work.extend_from_slice(&data[beg..end]);
        beg = end;

        let mut in_empty = false;
        let mut has_inside_empty = false;
        let mut sublist = 0;

        while beg < size {
            end += 1;
            while end < size && data[end - 1] != b'\n' {
                end += 1;
            }

            if is_empty(&data[beg..end]) != 0 {
                in_empty = true;
                beg = end;
                continue;
            }

            let mut i = 0;
            while i < 4 && beg + i < end && data[beg + i] == b' ' {
                i += 1;
            }
            let pre = i;

            let has_next_uli = prefix_uli(&data[beg + i..end]);
            let has_next_oli = prefix_oli(&data[beg + i..end]);

            if in_empty
                && (((*flags & MKD_LIST_ORDERED != 0) && has_next_uli != 0)
                    || ((*flags & MKD_LIST_ORDERED == 0) && has_next_oli != 0))
            {
                *flags |= MKD_LI_END;
                break;
            }

            if (has_next_uli != 0 && !is_hrule(&data[beg + i..end])) || has_next_oli != 0 {
                if in_empty {
                    has_inside_empty = true;
                }
                if pre == orgpre {
                    break;
                }
                if sublist == 0 {
                    sublist = work.len();
                }
            } else if in_empty && i < 4 && data[beg] != b'\t' {
                *flags |= MKD_LI_END;
                break;
            } else if in_empty {
                work.push(b'\n');
                has_inside_empty = true;
            }

            in_empty = false;

            work.extend_from_slice(&data[beg + i..end]);
            beg = end;
        }

        if has_inside_empty {
            *flags |= MKD_LI_BLOCK;
        }

        let mut inter = Vec::new();
        self.span_depth += 2;
        if *flags & MKD_LI_BLOCK != 0 {
            if sublist > 0 && sublist < work.len() {
                self.parse_block(&mut inter, &work, 0, sublist);
                self.parse_block(&mut inter, &work, sublist, work.len());
            } else {
                self.parse_block(&mut inter, &work, 0, work.len());
            }
        } else if sublist > 0 && sublist < work.len() {
            self.parse_inline(&mut inter, &work[..sublist]);
            self.parse_block(&mut inter, &work, sublist, work.len());
        } else {
            self.parse_inline(&mut inter, &work);
        }
        self.span_depth -= 2;

        self.rndr_listitem(ob, &inter);
        beg
    }

    fn parse_htmlblock(&mut self, ob: &mut Vec<u8>, data: &[u8], do_render: bool) -> usize {
        let size = data.len();
        if size < 2 || data[0] != b'<' {
            return 0;
        }

        let mut i = 1;
        while i < size && data[i] != b'>' && data[i] != b' ' {
            i += 1;
        }

        let curtag = if i < size {
            find_block_tag(&data[1..i])
        } else {
            None
        };

        let Some(curtag) = curtag else {
            if size > 5 && data[1] == b'!' && data[2] == b'-' && data[3] == b'-' {
                let mut i = 5;
                while i < size && !(data[i - 2] == b'-' && data[i - 1] == b'-' && data[i] == b'>') {
                    i += 1;
                }
                i += 1;

                let j = if i < size { is_empty(&data[i..]) } else { 0 };
                if j != 0 {
                    let width = i + j;
                    if do_render {
                        self.rndr_raw_block(ob, &data[..width.min(size)]);
                    }
                    return width;
                }
            }

            if size > 4
                && (data[1] == b'h' || data[1] == b'H')
                && (data[2] == b'r' || data[2] == b'R')
            {
                let mut i = 3;
                while i < size && data[i] != b'>' {
                    i += 1;
                }

                if i + 1 < size {
                    i += 1;
                    let j = is_empty(&data[i..]);
                    if j != 0 {
                        let width = i + j;
                        if do_render {
                            self.rndr_raw_block(ob, &data[..width.min(size)]);
                        }
                        return width;
                    }
                }
            }

            return 0;
        };

        let mut tag_end = htmlblock_end(curtag, data, true);
        if tag_end == 0 && curtag != "ins" && curtag != "del" {
            tag_end = htmlblock_end(curtag, data, false);
        }
        if tag_end == 0 {
            return 0;
        }

        if do_render {
            self.rndr_raw_block(ob, &data[..tag_end.min(size)]);
        }
        tag_end
    }
}

fn htmlblock_end_tag(tag: &str, data: &[u8]) -> usize {
    let tag_len = tag.len();
    let size = data.len();

    if tag_len + 3 >= size
        || !data[2..2 + tag_len].eq_ignore_ascii_case(tag.as_bytes())
        || data[tag_len + 2] != b'>'
    {
        return 0;
    }

    let mut i = tag_len + 3;
    let mut w = 0;
    if i < size {
        w = is_empty(&data[i..]);
        if w == 0 {
            return 0;
        }
    }
    i += w;
    w = 0;

    if i < size {
        w = is_empty(&data[i..]);
    }

    i + w
}

fn htmlblock_end(curtag: &str, data: &[u8], start_of_line: bool) -> usize {
    let tag_size = curtag.len();
    let size = data.len();
    let mut i = 1;
    let mut block_lines = 0;

    while i < size {
        i += 1;
        while i < size && !(data[i - 1] == b'<' && data[i] == b'/') {
            if data[i] == b'\n' {
                block_lines += 1;
            }
            i += 1;
        }

        if start_of_line && block_lines > 0 && (i < 2 || data[i - 2] != b'\n') {
            continue;
        }

        if i + 2 + tag_size >= size {
            break;
        }

        let end_tag = htmlblock_end_tag(curtag, &data[i - 1..]);
        if end_tag != 0 {
            return i + end_tag - 1;
        }
    }

    0
}
