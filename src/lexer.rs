use crate::{Diag, MAX_DIAGS};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(i64),
    Float(f64),
    Str(String),
    Ident(String),
    Fn,
    Let,
    Var,
    If,
    Else,
    While,
    Return,
    True,
    False,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Semi,
    Arrow,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Assign,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Int(_) => "integer".into(),
            Tok::Float(_) => "float".into(),
            Tok::Str(_) => "string".into(),
            Tok::Ident(name) => format!("identifier `{name}`"),
            Tok::Fn => "`fn`".into(),
            Tok::Let => "`let`".into(),
            Tok::Var => "`var`".into(),
            Tok::If => "`if`".into(),
            Tok::Else => "`else`".into(),
            Tok::While => "`while`".into(),
            Tok::Return => "`return`".into(),
            Tok::True => "`true`".into(),
            Tok::False => "`false`".into(),
            Tok::LParen => "`(`".into(),
            Tok::RParen => "`)`".into(),
            Tok::LBrace => "`{`".into(),
            Tok::RBrace => "`}`".into(),
            Tok::Comma => "`,`".into(),
            Tok::Colon => "`:`".into(),
            Tok::Semi => "`;`".into(),
            Tok::Arrow => "`->`".into(),
            Tok::Plus => "`+`".into(),
            Tok::Minus => "`-`".into(),
            Tok::Star => "`*`".into(),
            Tok::Slash => "`/`".into(),
            Tok::Percent => "`%`".into(),
            Tok::Assign => "`=`".into(),
            Tok::Eq => "`==`".into(),
            Tok::Ne => "`!=`".into(),
            Tok::Lt => "`<`".into(),
            Tok::Le => "`<=`".into(),
            Tok::Gt => "`>`".into(),
            Tok::Ge => "`>=`".into(),
            Tok::AndAnd => "`&&`".into(),
            Tok::OrOr => "`||`".into(),
            Tok::Bang => "`!`".into(),
            Tok::Eof => "end of file".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
    pub col: u32,
}

fn push_diag(diags: &mut Vec<Diag>, d: Diag) {
    if diags.len() < MAX_DIAGS {
        diags.push(d);
    }
}

pub fn lex(src: &str) -> Result<Vec<Token>, Vec<Diag>> {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let mut line = 1u32;
    let mut col = 1u32;
    let mut out = Vec::new();
    let mut diags: Vec<Diag> = Vec::new();

    while i < n && diags.len() < MAX_DIAGS {
        let c = chars[i];

        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            col += 1;
            continue;
        }
        if c == '\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }

        // comments
        if c == '/' && i + 1 < n && chars[i + 1] == '/' {
            while i < n && chars[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < n && chars[i + 1] == '*' {
            let (sl, sc) = (line, col);
            i += 2;
            col += 2;
            let mut closed = false;
            while i + 1 < n {
                if chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    col += 2;
                    closed = true;
                    break;
                }
                if chars[i] == '\n' {
                    line += 1;
                    col = 1;
                } else {
                    col += 1;
                }
                i += 1;
            }
            if !closed {
                push_diag(&mut diags, Diag::new("E0002", "unterminated block comment", sl, sc));
                break;
            }
            continue;
        }

        let (l, c0) = (line, col);

        // identifiers and keywords
        if c.is_ascii_alphabetic() || c == '_' {
            let mut s = String::new();
            while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                s.push(chars[i]);
                i += 1;
                col += 1;
            }
            let tok = match s.as_str() {
                "fn" => Tok::Fn,
                "let" => Tok::Let,
                "var" => Tok::Var,
                "if" => Tok::If,
                "else" => Tok::Else,
                "while" => Tok::While,
                "return" => Tok::Return,
                "true" => Tok::True,
                "false" => Tok::False,
                _ => Tok::Ident(s),
            };
            out.push(Token { tok, line: l, col: c0 });
            continue;
        }

        // number literals
        if c.is_ascii_digit() {
            let mut s = String::new();
            while i < n && chars[i].is_ascii_digit() {
                s.push(chars[i]);
                i += 1;
                col += 1;
            }
            let mut is_float = false;
            if i + 1 < n && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                is_float = true;
                s.push('.');
                i += 1;
                col += 1;
                while i < n && chars[i].is_ascii_digit() {
                    s.push(chars[i]);
                    i += 1;
                    col += 1;
                }
            }
            let tok = if is_float {
                match s.parse::<f64>() {
                    Ok(v) => Some(Tok::Float(v)),
                    Err(_) => {
                        push_diag(&mut diags, Diag::new("E0003", format!("invalid float literal `{s}`"), l, c0));
                        None
                    }
                }
            } else {
                match s.parse::<i64>() {
                    Ok(v) => Some(Tok::Int(v)),
                    Err(_) => {
                        push_diag(
                            &mut diags,
                            Diag::new(
                                "E0003",
                                format!("integer literal `{s}` is out of range for i64"),
                                l,
                                c0,
                            ),
                        );
                        None
                    }
                }
            };
            if let Some(tok) = tok {
                out.push(Token { tok, line: l, col: c0 });
            }
            continue;
        }

        // string literals
        if c == '"' {
            i += 1;
            col += 1;
            let mut s = String::new();
            let mut closed = false;
            let mut errored = false;
            while i < n {
                let ch = chars[i];
                if ch == '"' {
                    i += 1;
                    col += 1;
                    closed = true;
                    break;
                }
                if ch == '\n' {
                    push_diag(
                        &mut diags,
                        Diag::new("E0004", "unterminated string literal (newline inside string)", l, c0),
                    );
                    errored = true;
                    break;
                }
                if ch == '\\' {
                    if i + 1 >= n {
                        break;
                    }
                    let esc = chars[i + 1];
                    let real = match esc {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '\\' => '\\',
                        '"' => '"',
                        '0' => '\0',
                        _ => {
                            push_diag(&mut diags, Diag::new("E0005", format!("unknown escape `\\{esc}`"), line, col));
                            i += 2;
                            col += 2;
                            continue;
                        }
                    };
                    s.push(real);
                    i += 2;
                    col += 2;
                    continue;
                }
                s.push(ch);
                i += 1;
                col += 1;
            }
            if errored {
                continue;
            }
            if !closed {
                push_diag(&mut diags, Diag::new("E0004", "unterminated string literal", l, c0));
                continue;
            }
            out.push(Token { tok: Tok::Str(s), line: l, col: c0 });
            continue;
        }

        // operators and punctuation
        let two = if i + 1 < n { Some((c, chars[i + 1])) } else { None };
        let (tok, len) = match two {
            Some(('-', '>')) => (Tok::Arrow, 2),
            Some(('=', '=')) => (Tok::Eq, 2),
            Some(('!', '=')) => (Tok::Ne, 2),
            Some(('<', '=')) => (Tok::Le, 2),
            Some(('>', '=')) => (Tok::Ge, 2),
            Some(('&', '&')) => (Tok::AndAnd, 2),
            Some(('|', '|')) => (Tok::OrOr, 2),
            _ => {
                let t = match c {
                    '(' => Tok::LParen,
                    ')' => Tok::RParen,
                    '{' => Tok::LBrace,
                    '}' => Tok::RBrace,
                    ',' => Tok::Comma,
                    ':' => Tok::Colon,
                    ';' => Tok::Semi,
                    '+' => Tok::Plus,
                    '-' => Tok::Minus,
                    '*' => Tok::Star,
                    '/' => Tok::Slash,
                    '%' => Tok::Percent,
                    '=' => Tok::Assign,
                    '<' => Tok::Lt,
                    '>' => Tok::Gt,
                    '!' => Tok::Bang,
                    _ => {
                        push_diag(&mut diags, Diag::new("E0001", format!("unexpected character `{c}`"), l, c0));
                        i += 1;
                        col += 1;
                        continue;
                    }
                };
                (t, 1)
            }
        };
        i += len;
        col += len as u32;
        out.push(Token { tok, line: l, col: c0 });
    }

    out.push(Token { tok: Tok::Eof, line, col });
    if diags.is_empty() {
        Ok(out)
    } else {
        diags.truncate(MAX_DIAGS);
        Err(diags)
    }
}
