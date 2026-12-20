#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Number,
    Str,
    Punct,
    LineComment,
    BlockComment,
}

#[derive(Clone, Debug)]
struct Tok {
    text: String,
    kind: Kind,
}

fn scan(src: &str) -> Vec<Tok> {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut out = Vec::new();
    while i < n {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < n && chars[i + 1] == '/' {
            let start = i;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            out.push(Tok { text: chars[start..i].iter().collect(), kind: Kind::LineComment });
            continue;
        }
        if c == '/' && i + 1 < n && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            while i + 1 < n && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            if i + 1 < n {
                i += 2;
            } else {
                i = n;
            }
            out.push(Tok { text: chars[start..i].iter().collect(), kind: Kind::BlockComment });
            continue;
        }
        if c == '"' {
            let start = i;
            i += 1;
            while i < n {
                if chars[i] == '\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(Tok { text: chars[start..i].iter().collect(), kind: Kind::Str });
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Tok { text: chars[start..i].iter().collect(), kind: Kind::Word });
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < n && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < n && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                i += 1;
                while i < n && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            out.push(Tok { text: chars[start..i].iter().collect(), kind: Kind::Number });
            continue;
        }
        let two: Option<(char, char)> = if i + 1 < n { Some((c, chars[i + 1])) } else { None };
        let two_match = matches!(
            two,
            Some((':', ':'))
                | Some(('=', '>'))
                | Some(('-', '>'))
                | Some(('=', '='))
                | Some(('!', '='))
                | Some(('<', '='))
                | Some(('>', '='))
                | Some(('&', '&'))
                | Some(('|', '|'))
        );
        if two_match {
            out.push(Tok { text: chars[i..i + 2].iter().collect(), kind: Kind::Punct });
            i += 2;
            continue;
        }
        out.push(Tok { text: c.to_string(), kind: Kind::Punct });
        i += 1;
    }
    out
}

fn is_wordish(k: &Kind) -> bool {
    matches!(k, Kind::Word | Kind::Number | Kind::Str)
}

fn is_binary_op(s: &str) -> bool {
    matches!(
        s,
        "=" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "+" | "-" | "*" | "/" | "%" | "&&" | "||"
            | "=>" | "->"
    )
}

fn opens_expr(s: &str) -> bool {
    matches!(
        s,
        "(" | "[" | "{" | "," | ":" | ";" | "=" | "=>" | "->" | "+" | "-" | "*" | "/" | "%" | "=="
            | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||" | "return" | "let" | "var" | "if"
            | "while" | "match" | "in"
    )
}

struct Fmt {
    out: String,
    indent: usize,
    at_line_start: bool,
    pending_newline: bool,
    paren: usize,
    bracket: usize,
    braces: Vec<bool>, // true = inline (use import list)
    prev_text: Option<String>,
    prev2_text: Option<String>,
    prev_kind: Option<Kind>,
    prev_block_close: bool,
    angle_depth: usize,
    prev_angle_open: bool,
}

impl Fmt {
    fn new() -> Self {
        Fmt {
            out: String::new(),
            indent: 0,
            at_line_start: true,
            pending_newline: false,
            paren: 0,
            bracket: 0,
            braces: Vec::new(),
            prev_text: None,
            prev2_text: None,
            prev_kind: None,
            prev_block_close: false,
            angle_depth: 0,
            prev_angle_open: false,
        }
    }

    fn newline(&mut self) {
        while self.out.ends_with(' ') || self.out.ends_with('\t') {
            self.out.pop();
        }
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.at_line_start = true;
    }

    fn write_indent(&mut self) {
        if self.at_line_start {
            for _ in 0..self.indent {
                self.out.push_str("    ");
            }
            self.at_line_start = false;
        }
    }

    fn in_inline_brace(&self) -> bool {
        self.braces.contains(&true)
    }

    fn format(mut self, toks: &[Tok]) -> String {
        for (idx, tok) in toks.iter().enumerate() {
            let next = toks.get(idx + 1).map(|t| t.text.as_str());
            if self.pending_newline {
                self.newline();
                self.pending_newline = false;
            }
            let text = tok.text.as_str();
            match tok.kind {
                Kind::LineComment => {
                    if !self.at_line_start {
                        if !self.out.ends_with(' ') {
                            self.out.push(' ');
                        }
                    } else {
                        self.write_indent();
                    }
                    self.out.push_str(text);
                    self.newline();
                    self.prev2_text = self.prev_text.clone();
                    self.prev_text = Some(tok.text.clone());
                    self.prev_kind = Some(tok.kind.clone());
                    self.prev_block_close = false;
                    self.prev_angle_open = false;
                    continue;
                }
                Kind::BlockComment => {
                    let space = match (&self.prev_kind, &self.prev_text) {
                        (None, _) => false,
                        (_, Some(p)) if is_binary_op(p) || p == "(" || p == "[" || p == "{" => true,
                        _ => true,
                    };
                    if !self.at_line_start && space && !self.out.ends_with(' ') && !self.out.ends_with('\n') {
                        self.out.push(' ');
                    }
                    self.write_indent();
                    self.out.push_str(text);
                    self.at_line_start = false;
                    self.prev2_text = self.prev_text.clone();
                    self.prev_text = Some(tok.text.clone());
                    self.prev_kind = Some(tok.kind.clone());
                    self.prev_block_close = false;
                    self.prev_angle_open = false;
                    continue;
                }
                _ => {}
            }

            if text == "}" {
                let inline = self.braces.pop().unwrap_or(false);
                if inline {
                    self.write_indent();
                    self.out.push('}');
                    self.at_line_start = false;
                    self.prev2_text = self.prev_text.clone();
                    self.prev_text = Some("}".into());
                    self.prev_kind = Some(Kind::Punct);
                    self.prev_block_close = false;
                    self.prev_angle_open = false;
                    continue;
                }
                if !self.at_line_start {
                    self.newline();
                }
                self.indent = self.indent.saturating_sub(1);
                self.write_indent();
                self.out.push('}');
                self.at_line_start = false;
                self.prev2_text = self.prev_text.clone();
                self.prev_text = Some("}".into());
                self.prev_kind = Some(Kind::Punct);
                self.prev_block_close = true;
                self.prev_angle_open = false;
                continue;
            }

            // Decide whether a newline is required before this token.
            if let Some(p) = &self.prev_text {
                if p == ";" && self.paren == 0 && self.bracket == 0 && !self.in_inline_brace() && !self.at_line_start {
                    self.newline();
                } else if p == "}" && self.prev_block_close {
                    let no_nl = matches!(text, "else" | ";" | "," | ")" | "]" | "." | "?" | "(" | "{");
                    if !no_nl && !self.at_line_start {
                        self.newline();
                    }
                }
            }

            if text == "{" {
                let inline = matches!(&self.prev_text, Some(p) if p == "::");
                if inline {
                    self.write_indent();
                    self.out.push('{');
                    self.braces.push(true);
                    self.at_line_start = false;
                    self.prev2_text = self.prev_text.clone();
                    self.prev_text = Some("{".into());
                    self.prev_kind = Some(Kind::Punct);
                    self.prev_block_close = false;
                    self.prev_angle_open = false;
                    continue;
                }
                if !self.at_line_start {
                    if !self.out.ends_with(' ') && !self.out.ends_with('\n') {
                        self.out.push(' ');
                    }
                } else {
                    self.write_indent();
                }
                self.out.push('{');
                self.braces.push(false);
                self.indent += 1;
                self.at_line_start = false;
                self.pending_newline = true;
                self.prev2_text = self.prev_text.clone();
                self.prev_text = Some("{".into());
                self.prev_kind = Some(Kind::Punct);
                self.prev_block_close = false;
                self.prev_angle_open = false;
                continue;
            }

            if text == "}" {
                unreachable!();
            }

            if text == ";" {
                self.write_indent();
                self.out.push(';');
                self.at_line_start = false;
                if self.paren == 0 && self.bracket == 0 {
                    self.newline();
                } else {
                    self.out.push(' ');
                }
                self.prev2_text = self.prev_text.clone();
                self.prev_text = Some(";".into());
                self.prev_kind = Some(Kind::Punct);
                self.prev_block_close = false;
                self.prev_angle_open = false;
                continue;
            }

            let unary = matches!(text, "-" | "!") && match (&self.prev_kind, &self.prev_text) {
                (None, _) => true,
                (_, Some(p)) => opens_expr(p) || p == "(" || p == "[" || p == "{" || p == "," || p == ":",
                _ => false,
            };

            let in_type_ctx = self.angle_depth > 0
                || matches!(
                    self.prev2_text.as_deref(),
                    Some(":") | Some("->") | Some("[") | Some("(") | Some(",") | Some("<")
                        | Some("fn") | Some("struct") | Some("enum") | Some("for")
                );
            let angle_open = text == "<" && in_type_ctx;
            let angle_close = text == ">" && self.angle_depth > 0;
            let mut space_before = false;
            if !self.at_line_start {
                if let Some(p) = &self.prev_text {
                    let pk = self.prev_kind.as_ref().unwrap();
                    if angle_open || angle_close {
                        space_before = false;
                    } else if matches!(text, "," | ";" | ")" | "]" | "." | "?" | "::" | ":") {
                        space_before = false;
                    } else if matches!(p.as_str(), "(" | "[" | "." | "::" | "?" | "!" ) || self.prev_angle_open {
                        space_before = false;
                    } else if p == "{" && self.in_inline_brace() {
                        space_before = false;
                    } else if p == "," {
                        space_before = false; // newline or explicit space handled below
                    } else if p == ":" && self.prev_text.as_deref() != Some("::") {
                        space_before = true;
                    } else if text == "(" {
                        space_before = matches!(p.as_str(), "if" | "while" | "match" | "fn");
                    } else if text == "[" {
                        space_before = matches!(p.as_str(), "=" | ":" | "->" | "=>" | "return" | ",") || is_binary_op(p);
                    } else if is_binary_op(text) || text == "=" || text == "=>" || text == "->" {
                        space_before = !unary;
                    } else if is_binary_op(p) || p == "=" || p == "=>" || p == "->" {
                        space_before = true;
                    } else if text == "{" {
                        space_before = true;
                    } else if is_wordish(&tok.kind) && is_wordish(pk) {
                        space_before = true;
                    } else if matches!(p.as_str(), ")" | "]") && is_wordish(&tok.kind) {
                        space_before = true;
                    } else if p == "}" && self.prev_block_close && text == "else" {
                        space_before = true;
                    } else if is_wordish(&tok.kind) && pk == &Kind::Punct && p == "->" {
                        space_before = true;
                    }
                }
            }

            self.write_indent();
            if space_before && !self.out.ends_with(' ') && !self.out.ends_with('\n') {
                self.out.push(' ');
            }
            self.out.push_str(text);
            self.at_line_start = false;
            if text == "(" {
                self.paren += 1;
            } else if text == ")" {
                self.paren = self.paren.saturating_sub(1);
            } else if text == "[" {
                self.bracket += 1;
            } else if text == "]" {
                self.bracket = self.bracket.saturating_sub(1);
            }
            if text == "," {
                let block_depth = self.braces.iter().filter(|&&inline| !inline).count();
                if self.paren > 0 || self.bracket > 0 || self.in_inline_brace() || self.angle_depth > 0 || block_depth == 0 {
                    self.out.push(' ');
                } else {
                    self.newline();
                }
            }
            if angle_open {
                self.angle_depth += 1;
            } else if angle_close {
                self.angle_depth -= 1;
            }
            self.prev2_text = self.prev_text.clone();
            self.prev_text = Some(tok.text.clone());
            self.prev_kind = Some(tok.kind.clone());
            self.prev_block_close = false;
            self.prev_angle_open = angle_open;
            let _ = next;
        }
        if !self.at_line_start {
            self.newline();
        }
        while self.out.ends_with("\n\n") {
            self.out.pop();
        }
        while let Some(last) = self.out.chars().last() {
            if last == ' ' || last == '\t' {
                self.out.pop();
            } else {
                break;
            }
        }
        self.out
    }
}

pub fn format_source(src: &str) -> String {
    let toks = scan(src);
    Fmt::new().format(&toks)
}
