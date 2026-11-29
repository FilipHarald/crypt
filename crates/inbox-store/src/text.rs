//! Row text as a list shows it: names and previews cleaned once in the engine, so every
//! client gets the same plain words.

/// Characters that take no space or exist only to pad a preheader: zero-width spaces and
/// joiners, direction marks, soft hyphens, the combining grapheme joiner, Hangul fillers,
/// the byte-order mark, braille blanks and the like.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}'
        | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}
/// Variation selectors and joiners are only invisible padding when they modify nothing.
fn drop_char(prev: Option<char>, c: char) -> bool {
    if matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{200D}') {
        return prev.is_none_or(|p| p.is_whitespace() || p.is_ascii() || invisible(p));
    }
    invisible(c) || (c.is_control() && !c.is_whitespace())
}
fn entity(name: &str) -> Option<char> {
    Some(match name {
        "nbsp" | "ensp" | "emsp" | "thinsp" => ' ',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "rsquo" | "lsquo" => '\u{2019}',
        "rdquo" | "ldquo" => '\u{201C}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '\u{2026}',
        "zwnj" | "zwj" | "shy" | "lrm" | "rlm" => '\u{200B}',
        "copy" => '\u{A9}',
        "reg" => '\u{AE}',
        "trade" => '\u{2122}',
        "bull" | "middot" => '\u{B7}',
        _ => {
            let n = name.strip_prefix('#')?;
            let v = match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok()?,
                None => n.parse().ok()?,
            };
            char::from_u32(v)?
        }
    })
}
struct Out {
    text: String,
    space: bool,
    prev: Option<char>,
    n: usize,
}
impl Out {
    fn push(&mut self, c: char) {
        if c.is_whitespace() || c == '\u{00A0}' {
            self.space = true;
            return;
        }
        if drop_char(self.prev, c) {
            return;
        }
        if self.space && !self.text.is_empty() {
            self.text.push(' ');
            self.n += 1;
        }
        self.space = false;
        self.text.push(c);
        self.n += 1;
        self.prev = Some(c);
    }
}
/// A list row's preview: leftover tags and character references removed, invisible padding
/// dropped, whitespace collapsed to single spaces, at most max characters, never cut inside
/// a character. No ellipsis: the client decides how to end a line.
pub fn preview(s: &str, max: usize) -> String {
    let mut o = Out { text: String::with_capacity(s.len().min(max * 4)), space: false, prev: None, n: 0 };
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if o.n >= max {
            break;
        }
        match c {
            '<' => {
                // A tag: "<" then a letter, "/" or "!", closed within 400 bytes.
                let rest = &s[i + 1..];
                let tagish = rest.chars().next().is_some_and(|f| f.is_ascii_alphabetic() || f == '/' || f == '!');
                if tagish && let Some(end) = rest.find('>').filter(|&e| e < 400 && !rest[..e].contains('<')) {
                    let name = rest[..end].trim_start_matches(['/', '!']).split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
                    if !name.is_empty() || rest.starts_with("!--") {
                        for _ in 0..rest[..=end].chars().count() {
                            chars.next();
                        }
                        o.space = true;
                        continue;
                    }
                }
                o.push(c);
            }
            '&' => {
                let rest = &s[i + 1..];
                if let Some(end) = rest.find(';').filter(|&e| (2..12).contains(&e))
                    && let Some(d) = entity(&rest[..end])
                {
                    for _ in 0..=end {
                        chars.next();
                    }
                    o.push(d);
                    continue;
                }
                o.push(c);
            }
            _ => o.push(c),
        }
    }
    o.text
}
/// Quotes around a name dropped, however they were nested or left unbalanced: "'Name'",
/// "\"Name\"", “Name”, a stray opening or closing quote alone.
fn unquote(v: &str) -> String {
    const Q: [char; 6] = ['"', '\'', '“', '”', '‘', '’'];
    let mut v = v.trim().to_string();
    loop {
        let before = v.len();
        let first = v.chars().next();
        let last = v.chars().last();
        if let (Some(a), Some(b)) = (first, last)
            && v.chars().count() >= 2
            && Q.contains(&a)
            && Q.contains(&b)
        {
            v = v[a.len_utf8()..v.len() - b.len_utf8()].trim().to_string();
        } else if let Some(a) = first
            && Q.contains(&a)
            && !v[a.len_utf8()..].contains(a)
        {
            v = v[a.len_utf8()..].trim().to_string();
        } else if let Some(b) = last
            && Q.contains(&b)
            && !v[..v.len() - b.len_utf8()].contains(b)
            && b != '\''
        {
            v = v[..v.len() - b.len_utf8()].trim().to_string();
        }
        if v.len() == before {
            return v;
        }
    }
}
/// A clean display name: quotes around the whole name dropped, invisible characters removed,
/// whitespace collapsed. None when nothing readable is left or the "name" is just the address.
pub fn clean_name(name: &str, address: Option<&str>) -> Option<String> {
    let mut v = unquote(&preview(name, 512));
    // "'Name' via List" (Google Groups and other relays): the quotes are around the name only.
    if let Some((who, group)) = v.split_once(" via ") {
        v = format!("{} via {}", unquote(who), unquote(group));
    }
    // "Name <a@b>" stored as the name itself.
    if let Some(open) = v.rfind(" <")
        && v.ends_with('>')
        && v[open..].contains('@')
    {
        v.truncate(open);
        v = v.trim().trim_matches('"').trim().to_string();
    }
    if v.is_empty() || v.chars().all(|c| !c.is_alphanumeric()) {
        return None;
    }
    if address.is_some_and(|a| v.eq_ignore_ascii_case(a.trim())) {
        return None;
    }
    Some(v)
}
/// A From rewritten by a forwarding group or network: "Someone via Group". The address is
/// the group's, so it says nothing about who wrote the message.
pub fn relayed(name: &str) -> bool {
    name.rsplit_once(" via ").is_some_and(|(who, group)| !who.trim().is_empty() && !group.trim().is_empty() && !group.trim().contains(' '))
}
/// The name a row shows for a person: their own clean name, else their whole address (local
/// part and domain, never shortened here), else "Unknown sender".
pub fn best_name(name: &str, address: Option<&str>) -> String {
    clean_name(name, address)
        .or_else(|| address.map(|a| a.trim().to_string()).filter(|a| !a.is_empty()))
        .or_else(|| {
            let v = preview(name, 512);
            (!v.is_empty()).then_some(v)
        })
        .unwrap_or_else(|| "Unknown sender".into())
}
