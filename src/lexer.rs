use crate::{Diag, Span, MAX_DIAGS};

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
    Struct,
    Enum,
    Match,
    Use,
    Trait,
    Impl,
    For,
    Pub,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    ColonColon,
    Semi,
    Arrow,
    FatArrow,
    Dot,
    Question,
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
            Tok::Struct => "`struct`".into(),
            Tok::Enum => "`enum`".into(),
            Tok::Match => "`match`".into(),
            Tok::Use => "`use`".into(),
            Tok::Trait => "`trait`".into(),
            Tok::Impl => "`impl`".into(),
            Tok::For => "`for`".into(),
            Tok::Pub => "`pub`".into(),
            Tok::LParen => "`(`".into(),
            Tok::RParen => "`)`".into(),
            Tok::LBrace => "`{`".into(),
            Tok::RBrace => "`}`".into(),
            Tok::LBracket => "`[`".into(),
            Tok::RBracket => "`]`".into(),
            Tok::Comma => "`,`".into(),
            Tok::Colon => "`:`".into(),
            Tok::ColonColon => "`::`".into(),
            Tok::Semi => "`;`".into(),
            Tok::Arrow => "`->`".into(),
            Tok::FatArrow => "`=>`".into(),
            Tok::Dot => "`.`".into(),
            Tok::Question => "`?`".into(),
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
    pub span: Span,
}

fn push_diag(diags: &mut Vec<Diag>, d: Diag) {
    if diags.len() < MAX_DIAGS {
        diags.push(d);
    }
}

pub fn lex(src: &str) -> Result<Vec<Token>, Vec<Diag>> {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut offsets = Vec::with_capacity(n + 1);
    let mut byte = 0usize;
    for &ch in &chars {
        offsets.push(byte);
        byte += ch.len_utf8();
    }
    offsets.push(byte);

    let mut i = 0usize;
    let mut out = Vec::new();
    let mut diags: Vec<Diag> = Vec::new();

    while i < n && diags.len() < MAX_DIAGS {
        let c = chars[i];

        if c == ' ' || c == '\t' || c == '\r' {
            i += 1;
            continue;
        }
        if c == '\n' {
            i += 1;
            continue;
        }

        let start = i;

        // comments
        if c == '/' && i + 1 < n && chars[i + 1] == '/' {
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < n && chars[i + 1] == '*' {
            i += 2;
            let mut closed = false;
            while i + 1 < n {
                if chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                push_diag(
                    &mut diags,
                    Diag::new("E0002", "unterminated block comment", Span::new(offsets[start], src.len())),
                );
                break;
            }
            continue;
        }

        // identifiers and keywords
        if c.is_ascii_alphabetic() || c == '_' {
            let mut s = String::new();
            while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                s.push(chars[i]);
                i += 1;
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
                "struct" => Tok::Struct,
                "enum" => Tok::Enum,
                "match" => Tok::Match,
                "use" => Tok::Use,
                "trait" => Tok::Trait,
                "impl" => Tok::Impl,
                "for" => Tok::For,
                "pub" => Tok::Pub,
                _ => Tok::Ident(s),
            };
            out.push(Token { tok, span: Span::new(offsets[start], offsets[i]) });
            continue;
        }

        // number literals
        if c.is_ascii_digit() {
            let mut s = String::new();
            while i < n && chars[i].is_ascii_digit() {
                s.push(chars[i]);
                i += 1;
            }
            let mut is_float = false;
            if i + 1 < n && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                is_float = true;
                s.push('.');
                i += 1;
                while i < n && chars[i].is_ascii_digit() {
                    s.push(chars[i]);
                    i += 1;
                }
            }
            let span = Span::new(offsets[start], offsets[i]);
            let tok = if is_float {
                match s.parse::<f64>() {
                    Ok(v) => Some(Tok::Float(v)),
                    Err(_) => {
                        push_diag(
                            &mut diags,
                            Diag::new("E0003", format!("invalid float literal `{s}`"), span),
                        );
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
                                span,
                            ),
                        );
                        None
                    }
                }
            };
            if let Some(tok) = tok {
                out.push(Token { tok, span });
            }
            continue;
        }

        // string literals
        if c == '"' {
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            let mut errored = false;
            while i < n {
                let ch = chars[i];
                if ch == '"' {
                    i += 1;
                    closed = true;
                    break;
                }
                if ch == '\n' {
                    push_diag(
                        &mut diags,
                        Diag::new(
                            "E0004",
                            "unterminated string literal (newline inside string)",
                            Span::new(offsets[start], offsets[i]),
                        ),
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
                            push_diag(
                                &mut diags,
                                Diag::new(
                                    "E0005",
                                    format!("unknown escape `\\{esc}`"),
                                    Span::new(offsets[i], offsets[i + 2]),
                                ),
                            );
                            i += 2;
                            continue;
                        }
                    };
                    s.push(real);
                    i += 2;
                    continue;
                }
                s.push(ch);
                i += 1;
            }
            if errored {
                continue;
            }
            if !closed {
                push_diag(
                    &mut diags,
                    Diag::new(
                        "E0004",
                        "unterminated string literal",
                        Span::new(offsets[start], offsets[n]),
                    ),
                );
                continue;
            }
            out.push(Token { tok: Tok::Str(s), span: Span::new(offsets[start], offsets[i]) });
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
            Some((':', ':')) => (Tok::ColonColon, 2),
            Some(('=', '>')) => (Tok::FatArrow, 2),
            _ => {
                let t = match c {
                    '(' => Tok::LParen,
                    ')' => Tok::RParen,
                    '{' => Tok::LBrace,
                    '}' => Tok::RBrace,
                    '[' => Tok::LBracket,
                    ']' => Tok::RBracket,
                    ',' => Tok::Comma,
                    ':' => Tok::Colon,
                    ';' => Tok::Semi,
                    '.' => Tok::Dot,
                    '?' => Tok::Question,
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
                        push_diag(
                            &mut diags,
                            Diag::new(
                                "E0001",
                                format!("unexpected character `{c}`"),
                                Span::new(offsets[i], offsets[i + 1]),
                            ),
                        );
                        i += 1;
                        continue;
                    }
                };
                (t, 1)
            }
        };
        i += len;
        out.push(Token { tok, span: Span::new(offsets[start], offsets[i]) });
    }

    out.push(Token { tok: Tok::Eof, span: Span::new(src.len(), src.len()) });
    if diags.is_empty() {
        Ok(out)
    } else {
        diags.truncate(MAX_DIAGS);
        Err(diags)
    }
}
