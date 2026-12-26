//! A small AutoHotkey v2 subset interpreter covering the language used by
//! NatroMacro's path and pattern scripts (paths/*.ahk, patterns/*.ahk).
//!
//! Supported: assignments, expressions (`**`, `* / // %`, `+ -`, implicit string
//! concatenation, comparisons, `&& || !`, ternary), arrays, if/else, loop,
//! while, for-in, switch/case, break/continue (with levels), return, user
//! functions incl. variadics, command syntax (`send "..."`, `Sleep 100`) and
//! calls into a [`Host`] for Send/Walk/Sleep/native helpers.

use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;

pub const CANCEL_ERR: &str = "__NATRO_CANCELLED__";

pub fn is_cancelled(e: &anyhow::Error) -> bool {
    e.to_string().contains(CANCEL_ERR)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Str(String),
    Array(Vec<Value>),
    Void,
}

impl Value {
    pub fn num(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Str(s) => s.trim().parse::<f64>().unwrap_or(0.0),
            Value::Array(_) | Value::Void => 0.0,
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !(s.is_empty() || s == "0"),
            Value::Array(a) => !a.is_empty(),
            Value::Void => false,
        }
    }
    pub fn to_str(&self) -> String {
        match self {
            Value::Num(n) => format_num(*n),
            Value::Str(s) => s.clone(),
            Value::Array(a) => a.iter().map(|v| v.to_str()).collect::<Vec<_>>().join(","),
            Value::Void => String::new(),
        }
    }
    fn num_opt(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            Value::Str(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        }
    }
}

pub fn format_num(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

pub trait Host {
    fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value>;
    fn cancelled(&self) -> bool {
        false
    }
}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Nl,
    Plus,
    Minus,
    Star,
    Slash,
    SlashSlash,
    Percent,
    StarStar,
    AmpAmp,
    PipePipe,
    Bang,
    Eq,
    EqEq,
    NotEq,
    Gt,
    Ge,
    Lt,
    Le,
    Assign,
    Comma,
    Colon,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Question,
    Dot,
    Amp,
    Eof,
}

fn lex(src: &str) -> Result<Vec<Tok>> {
    let src = src.trim_start_matches('\u{feff}');
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\r' => {
                i += 1;
            }
            '\n' => {
                out.push(Tok::Nl);
                i += 1;
            }
            ' ' | '\t' => {
                i += 1;
            }
            ';' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if i + 1 < chars.len() && chars[i + 1] == '*' => {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
            }
            '"' | '\'' => {
                let quote = c;
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != quote {
                    if chars[i] == '`' && i + 1 < chars.len() {
                        i += 1;
                        match chars[i] {
                            'n' => s.push('\n'),
                            'r' => s.push('\r'),
                            't' => s.push('\t'),
                            other => s.push(other),
                        }
                        i += 1;
                    } else {
                        s.push(chars[i]);
                        i += 1;
                    }
                }
                if i < chars.len() {
                    i += 1;
                }
                out.push(Tok::Str(s));
            }
            '0'..='9' => {
                let start = i;
                if c == '0' && i + 1 < chars.len() && (chars[i + 1] == 'x' || chars[i + 1] == 'X') {
                    i += 2;
                    let hs = i;
                    while i < chars.len() && chars[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                    let s: String = chars[hs..i].iter().collect();
                    out.push(Tok::Num(u64::from_str_radix(&s, 16).unwrap_or(0) as f64));
                } else {
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i < chars.len()
                        && chars[i] == '.'
                        && i + 1 < chars.len()
                        && chars[i + 1].is_ascii_digit()
                    {
                        i += 1;
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    let s: String = chars[start..i].iter().collect();
                    out.push(Tok::Num(s.parse::<f64>().unwrap_or(0.0)));
                }
            }
            c if c.is_alphabetic() || c == '_' => {
                let start = i;
                i += 1;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                out.push(Tok::Ident(chars[start..i].iter().collect()));
            }
            _ => {
                let next = if i + 1 < chars.len() {
                    Some(chars[i + 1])
                } else {
                    None
                };
                let (tok, len) = match (c, next) {
                    ('*', Some('*')) => (Tok::StarStar, 2),
                    (':', Some('=')) => (Tok::Assign, 2),
                    ('=', Some('=')) => (Tok::EqEq, 2),
                    ('!', Some('=')) => (Tok::NotEq, 2),
                    ('<', Some('>')) => (Tok::NotEq, 2),
                    ('>', Some('=')) => (Tok::Ge, 2),
                    ('<', Some('=')) => (Tok::Le, 2),
                    ('&', Some('&')) => (Tok::AmpAmp, 2),
                    ('|', Some('|')) => (Tok::PipePipe, 2),
                    ('/', Some('/')) => (Tok::SlashSlash, 2),
                    ('+', _) => (Tok::Plus, 1),
                    ('-', _) => (Tok::Minus, 1),
                    ('*', _) => (Tok::Star, 1),
                    ('/', _) => (Tok::Slash, 1),
                    ('%', _) => (Tok::Percent, 1),
                    ('!', _) => (Tok::Bang, 1),
                    ('=', _) => (Tok::Eq, 1),
                    ('>', _) => (Tok::Gt, 1),
                    ('<', _) => (Tok::Lt, 1),
                    (',', _) => (Tok::Comma, 1),
                    (':', _) => (Tok::Colon, 1),
                    ('(', _) => (Tok::LParen, 1),
                    (')', _) => (Tok::RParen, 1),
                    ('[', _) => (Tok::LBracket, 1),
                    (']', _) => (Tok::RBracket, 1),
                    ('{', _) => (Tok::LBrace, 1),
                    ('}', _) => (Tok::RBrace, 1),
                    ('?', _) => (Tok::Question, 1),
                    ('.', _) => (Tok::Dot, 1),
                    ('&', _) => (Tok::Amp, 1),
                    _ => (Tok::Nl, 0),
                };
                if len == 0 {
                    // Unknown character, skip.
                    i += 1;
                } else {
                    out.push(tok);
                    i += len;
                }
            }
        }
    }
    out.push(Tok::Eof);
    Ok(out)
}

// ---------------------------------------------------------------------------
// AST
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Expr {
    Num(f64),
    Str(String),
    Var(String),
    Array(Vec<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Assign(String, Box<Expr>),
    Call(String, Vec<Expr>),
    Spread(Box<Expr>),
    Concat(Vec<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum UnOp {
    Neg,
    Pos,
    Not,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
    Pow,
    Eq,
    EqCase,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    And,
    Or,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FuncDef {
    params: Vec<(String, bool, Option<Expr>)>,
    body: Vec<Stmt>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stmt {
    Expr(Expr),
    If(Expr, Vec<Stmt>, Option<Vec<Stmt>>),
    Loop(Option<Expr>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    For(String, Expr, Vec<Stmt>),
    Switch(Expr, Vec<(Vec<Expr>, Vec<Stmt>)>, Option<Vec<Stmt>>),
    Break(u32),
    Continue(u32),
    Return(Option<Expr>),
    FuncDef(String, FuncDef),
    Nop,
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    version: u32,
    steps: Vec<Stmt>,
}
impl Program {
    pub fn from_ahk(text: &str) -> Result<Self> {
        let toks = lex(text.trim_start_matches('\u{feff}'))?;
        let steps = Parser { toks, pos: 0 }.parse_program()?;
        Ok(Self { version: 1, steps })
    }
    pub fn from_json(text: &str) -> Result<Self> {
        let p: Self = serde_json::from_str(text)?;
        anyhow::ensure!(p.version == 1, "unsupported movement format {}", p.version);
        Ok(p)
    }
    pub fn json(&self) -> Result<String> {
        let rows = self
            .steps
            .iter()
            .map(serde_json::to_string)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(format!(
            "{{\n  \"version\": 1,\n  \"steps\": [\n    {}\n  ]\n}}\n",
            rows.join(",\n    ")
        ))
    }
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        self.toks.get(self.pos).unwrap_or(&Tok::Eof)
    }
    fn peek_at(&self, n: usize) -> &Tok {
        self.toks.get(self.pos + n).unwrap_or(&Tok::Eof)
    }
    fn next(&mut self) -> Tok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() {
            self.pos += 1;
        }
        t
    }
    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == t {
            self.next();
            true
        } else {
            false
        }
    }
    fn skip_nl(&mut self) {
        while matches!(self.peek(), Tok::Nl) {
            self.next();
        }
    }
    fn is_ident(&self, name: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s.eq_ignore_ascii_case(name))
    }
    fn expect(&mut self, t: &Tok) -> Result<()> {
        if self.peek() == t {
            self.next();
            Ok(())
        } else {
            Err(anyhow!(
                "AHK parse error: expected {:?}, found {:?}",
                t,
                self.peek()
            ))
        }
    }

    fn parse_program(&mut self) -> Result<Vec<Stmt>> {
        let mut out = Vec::new();
        loop {
            self.skip_nl();
            while self.eat(&Tok::Comma) {
                self.skip_nl();
            }
            if matches!(self.peek(), Tok::Eof) {
                break;
            }
            let s = self.parse_stmt()?;
            out.push(s);
            // Consume separators
            loop {
                match self.peek() {
                    Tok::Nl | Tok::Comma => {
                        self.next();
                    }
                    _ => break,
                }
            }
        }
        Ok(out)
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>> {
        self.expect(&Tok::LBrace)?;
        let mut out = Vec::new();
        loop {
            self.skip_nl();
            while self.eat(&Tok::Comma) {
                self.skip_nl();
            }
            if self.eat(&Tok::RBrace) {
                break;
            }
            if matches!(self.peek(), Tok::Eof) {
                bail!("AHK parse error: unexpected end of file in block");
            }
            out.push(self.parse_stmt()?);
            loop {
                match self.peek() {
                    Tok::Nl | Tok::Comma => {
                        self.next();
                    }
                    _ => break,
                }
            }
        }
        Ok(out)
    }

    fn parse_body(&mut self) -> Result<Vec<Stmt>> {
        self.skip_nl();
        if matches!(self.peek(), Tok::LBrace) {
            self.parse_block()
        } else {
            Ok(vec![self.parse_stmt()?])
        }
    }

    fn parse_stmt(&mut self) -> Result<Stmt> {
        if let Tok::Ident(kw) = self.peek().clone() {
            match kw.to_ascii_lowercase().as_str() {
                "if" => {
                    self.next();
                    self.skip_nl();
                    let cond = self.parse_expr()?;
                    let then = self.parse_body()?;
                    // optional else (may be on the next line)
                    let save = self.pos;
                    self.skip_nl();
                    let else_body = if self.is_ident("else") {
                        self.next();
                        Some(self.parse_body()?)
                    } else {
                        self.pos = save;
                        None
                    };
                    return Ok(Stmt::If(cond, then, else_body));
                }
                "loop" => {
                    self.next();
                    if matches!(self.peek(), Tok::LBrace) {
                        let body = self.parse_block()?;
                        return Ok(Stmt::Loop(None, body));
                    }
                    let count = self.parse_expr()?;
                    let body = self.parse_body()?;
                    return Ok(Stmt::Loop(Some(count), body));
                }
                "while" => {
                    self.next();
                    self.skip_nl();
                    let cond = if self.eat(&Tok::LParen) {
                        let c = self.parse_expr()?;
                        self.expect(&Tok::RParen)?;
                        c
                    } else {
                        self.parse_expr()?
                    };
                    let body = self.parse_body()?;
                    return Ok(Stmt::While(cond, body));
                }
                "for" => {
                    self.next();
                    let var = match self.next() {
                        Tok::Ident(v) => v,
                        other => bail!("AHK parse error: for expects variable, got {other:?}"),
                    };
                    if !self.is_ident("in") {
                        bail!("AHK parse error: for expects 'in'");
                    }
                    self.next();
                    let iter = self.parse_expr()?;
                    let body = self.parse_body()?;
                    return Ok(Stmt::For(var, iter, body));
                }
                "switch" => {
                    self.next();
                    self.skip_nl();
                    let subject = if self.eat(&Tok::LParen) {
                        let e = self.parse_expr()?;
                        self.expect(&Tok::RParen)?;
                        e
                    } else {
                        self.parse_expr()?
                    };
                    self.skip_nl();
                    let (cases, default) = self.parse_switch_body()?;
                    return Ok(Stmt::Switch(subject, cases, default));
                }
                "break" | "continue" => {
                    self.next();
                    let mut level = 1u32;
                    if let Tok::Num(n) = self.peek() {
                        if *n >= 1.0 {
                            level = *n as u32;
                            self.next();
                        }
                    }
                    return Ok(if kw.eq_ignore_ascii_case("break") {
                        Stmt::Break(level)
                    } else {
                        Stmt::Continue(level)
                    });
                }
                "return" => {
                    self.next();
                    if matches!(self.peek(), Tok::Nl | Tok::Eof | Tok::RBrace | Tok::Comma) {
                        return Ok(Stmt::Return(None));
                    }
                    let e = self.parse_expr()?;
                    return Ok(Stmt::Return(Some(e)));
                }
                "global" | "static" | "local" => {
                    self.next();
                    // Skip declaration to end of line; tolerate `global x := 1`.
                    while !matches!(self.peek(), Tok::Nl | Tok::Eof | Tok::RBrace) {
                        self.next();
                    }
                    return Ok(Stmt::Nop);
                }
                _ => {}
            }

            // Function definition: Ident(params) { ... }
            if matches!(self.peek_at(1), Tok::LParen) {
                if let Some(rp) = self.find_matching_paren(self.pos + 1) {
                    if matches!(self.toks.get(rp + 1), Some(Tok::LBrace)) {
                        if let Some(def) = self.try_parse_funcdef()? {
                            return Ok(Stmt::FuncDef(kw, def));
                        }
                    }
                }
            }

            // Command syntax: Ident expr [, expr ...] (no parentheses)
            if !matches!(
                self.peek_at(1),
                Tok::LParen
                    | Tok::Assign
                    | Tok::Eq
                    | Tok::EqEq
                    | Tok::NotEq
                    | Tok::Lt
                    | Tok::Gt
                    | Tok::Le
                    | Tok::Ge
                    | Tok::Comma
                    | Tok::Colon
            ) {
                if matches!(self.peek_at(1), Tok::Nl | Tok::Eof | Tok::RBrace) {
                    // Bare command with no args, e.g. `send`
                    self.next();
                    return Ok(Stmt::Expr(Expr::Call(kw, Vec::new())));
                }
                self.next();
                let mut args = Vec::new();
                loop {
                    args.push(self.parse_expr()?);
                    if self.eat(&Tok::Comma) {
                        self.skip_nl();
                        continue;
                    }
                    break;
                }
                return Ok(Stmt::Expr(Expr::Call(kw, args)));
            }
        }
        let e = self.parse_expr()?;
        Ok(Stmt::Expr(e))
    }

    fn parse_switch_body(&mut self) -> Result<(Vec<(Vec<Expr>, Vec<Stmt>)>, Option<Vec<Stmt>>)> {
        self.expect(&Tok::LBrace)?;
        let mut cases: Vec<(Vec<Expr>, Vec<Stmt>)> = Vec::new();
        let mut default: Option<Vec<Stmt>> = None;
        // Open body: (is_default, values, statements)
        let mut open: Option<(bool, Vec<Expr>, Vec<Stmt>)> = None;
        let flush = |open: &mut Option<(bool, Vec<Expr>, Vec<Stmt>)>,
                     cases: &mut Vec<(Vec<Expr>, Vec<Stmt>)>,
                     default: &mut Option<Vec<Stmt>>| {
            if let Some((is_def, vals, body)) = open.take() {
                if is_def {
                    *default = Some(body);
                } else {
                    cases.push((vals, body));
                }
            }
        };
        loop {
            self.skip_nl();
            while self.eat(&Tok::Comma) {
                self.skip_nl();
            }
            if self.eat(&Tok::RBrace) {
                break;
            }
            if matches!(self.peek(), Tok::Eof) {
                bail!("AHK parse error: unexpected EOF in switch");
            }
            if self.is_ident("case") {
                flush(&mut open, &mut cases, &mut default);
                self.next();
                let mut vals = Vec::new();
                vals.push(self.parse_expr()?);
                while self.eat(&Tok::Comma) {
                    self.skip_nl();
                    vals.push(self.parse_expr()?);
                }
                self.expect(&Tok::Colon)?;
                open = Some((false, vals, Vec::new()));
            } else if self.is_ident("default") {
                flush(&mut open, &mut cases, &mut default);
                self.next();
                self.expect(&Tok::Colon)?;
                open = Some((true, Vec::new(), Vec::new()));
            } else {
                let st = self.parse_stmt()?;
                if let Some((_, _, body)) = open.as_mut() {
                    body.push(st);
                }
                loop {
                    match self.peek() {
                        Tok::Nl | Tok::Comma => {
                            self.next();
                        }
                        _ => break,
                    }
                }
            }
        }
        flush(&mut open, &mut cases, &mut default);
        Ok((cases, default))
    }

    fn find_matching_paren(&self, lp: usize) -> Option<usize> {
        let mut depth = 0i32;
        let mut i = lp;
        while i < self.toks.len() {
            match self.toks[i] {
                Tok::LParen => depth += 1,
                Tok::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                Tok::Eof => return None,
                _ => {}
            }
            i += 1;
        }
        None
    }

    fn try_parse_funcdef(&mut self) -> Result<Option<FuncDef>> {
        // Current token: Ident (function name).
        let name_pos = self.pos;
        let lparen = name_pos + 1;
        let rp = match self.find_matching_paren(lparen) {
            Some(r) => r,
            None => return Ok(None),
        };
        // Validate parameter list.
        let mut depth = 0i32;
        for i in (lparen + 1)..rp {
            match &self.toks[i] {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => depth -= 1,
                Tok::Ident(_) | Tok::Comma | Tok::Star | Tok::Assign => {
                    if depth == 0 {
                        // valid
                    } else {
                        return Ok(None);
                    }
                }
                // default values might contain numbers/strings/operators; allow at depth 0
                _ => {}
            }
        }
        if matches!(self.toks.get(rp + 1), Some(Tok::LBrace)) == false {
            return Ok(None);
        }
        // Parse now.
        self.next(); // name
        self.expect(&Tok::LParen)?;
        let mut params: Vec<(String, bool, Option<Expr>)> = Vec::new();
        self.skip_nl();
        while !matches!(self.peek(), Tok::RParen) {
            let pname = match self.next() {
                Tok::Ident(s) => s,
                other => bail!("AHK parse error: bad parameter {other:?}"),
            };
            let mut variadic = false;
            if self.eat(&Tok::Star) {
                variadic = true;
            }
            let mut default = None;
            if self.eat(&Tok::Assign) {
                default = Some(self.parse_expr()?);
            }
            params.push((pname, variadic, default));
            self.skip_nl();
            if !self.eat(&Tok::Comma) {
                break;
            }
            self.skip_nl();
        }
        self.expect(&Tok::RParen)?;
        self.skip_nl();
        let body = self.parse_block()?;
        Ok(Some(FuncDef { params, body }))
    }

    // ---- expressions ----
    fn parse_expr(&mut self) -> Result<Expr> {
        self.parse_assign()
    }

    fn parse_assign(&mut self) -> Result<Expr> {
        let lhs = self.parse_ternary()?;
        if self.eat(&Tok::Assign) {
            self.skip_nl();
            let rhs = self.parse_assign()?;
            if let Expr::Var(name) = lhs {
                return Ok(Expr::Assign(name, Box::new(rhs)));
            }
            bail!("AHK parse error: invalid assignment target");
        }
        Ok(lhs)
    }

    fn parse_ternary(&mut self) -> Result<Expr> {
        let c = self.parse_or()?;
        if self.eat(&Tok::Question) {
            let a = self.parse_expr()?;
            self.expect(&Tok::Colon)?;
            let b = self.parse_expr()?;
            return Ok(Expr::Ternary(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    fn parse_or(&mut self) -> Result<Expr> {
        let mut lhs = self.parse_and()?;
        while self.eat(&Tok::PipePipe) || self.is_word_op("or") {
            if self.is_word_op("or") {
                self.next();
            }
            self.skip_nl();
            let rhs = self.parse_and()?;
            lhs = Expr::Binary(BinOp::Or, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr> {
        let mut lhs = self.parse_compare()?;
        while self.eat(&Tok::AmpAmp) || self.is_word_op("and") {
            if self.is_word_op("and") {
                self.next();
            }
            self.skip_nl();
            let rhs = self.parse_compare()?;
            lhs = Expr::Binary(BinOp::And, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn is_word_op(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s.eq_ignore_ascii_case(w))
    }

    fn parse_compare(&mut self) -> Result<Expr> {
        let mut lhs = self.parse_concat()?;
        loop {
            let op = match self.peek() {
                Tok::Eq => BinOp::Eq,
                Tok::EqEq => BinOp::EqCase,
                Tok::NotEq => BinOp::Ne,
                Tok::Gt => BinOp::Gt,
                Tok::Ge => BinOp::Ge,
                Tok::Lt => BinOp::Lt,
                Tok::Le => BinOp::Le,
                _ => break,
            };
            self.next();
            self.skip_nl();
            let rhs = self.parse_concat()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_concat(&mut self) -> Result<Expr> {
        let first = self.parse_add()?;
        let mut parts = vec![first];
        loop {
            let can = match self.peek() {
                Tok::Str(_) => true,
                Tok::Ident(_) | Tok::Num(_) | Tok::LParen => {
                    matches!(parts.last(), Some(Expr::Str(_)) | Some(Expr::Concat(_)))
                }
                _ => false,
            };
            if !can {
                break;
            }
            parts.push(self.parse_add()?);
        }
        if parts.len() == 1 {
            Ok(parts.pop().unwrap())
        } else {
            Ok(Expr::Concat(parts))
        }
    }

    fn parse_add(&mut self) -> Result<Expr> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            self.next();
            self.skip_nl();
            let rhs = self.parse_mul()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            // Spread marker (`params*` followed by `,`/`)`) is not multiplication.
            if matches!(self.peek(), Tok::Star)
                && matches!(self.peek_at(1), Tok::Comma | Tok::RParen | Tok::RBracket)
            {
                break;
            }
            let op = match self.peek() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::SlashSlash => BinOp::IDiv,
                Tok::Percent => BinOp::Mod,
                _ => break,
            };
            self.next();
            self.skip_nl();
            let rhs = self.parse_unary()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr> {
        match self.peek() {
            Tok::Minus => {
                self.next();
                Ok(Expr::Unary(UnOp::Neg, Box::new(self.parse_unary()?)))
            }
            Tok::Plus => {
                self.next();
                Ok(Expr::Unary(UnOp::Pos, Box::new(self.parse_unary()?)))
            }
            Tok::Bang => {
                self.next();
                Ok(Expr::Unary(UnOp::Not, Box::new(self.parse_unary()?)))
            }
            Tok::Amp => {
                self.next();
                // `&var` reference: act as the variable itself.
                self.parse_unary()
            }
            _ => self.parse_power(),
        }
    }

    fn parse_power(&mut self) -> Result<Expr> {
        let base = self.parse_primary()?;
        if self.eat(&Tok::StarStar) {
            self.skip_nl();
            let exp = self.parse_unary()?;
            return Ok(Expr::Binary(BinOp::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }

    fn parse_primary(&mut self) -> Result<Expr> {
        match self.next() {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Ident(name) => {
                if name.eq_ignore_ascii_case("true") {
                    return Ok(Expr::Num(1.0));
                }
                if name.eq_ignore_ascii_case("false") {
                    return Ok(Expr::Num(0.0));
                }
                if self.eat(&Tok::LParen) {
                    let mut args = Vec::new();
                    self.skip_nl();
                    while !matches!(self.peek(), Tok::RParen) {
                        let arg = self.parse_expr()?;
                        args.push(if self.eat(&Tok::Star) {
                            Expr::Spread(Box::new(arg))
                        } else {
                            arg
                        });
                        self.skip_nl();
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                        self.skip_nl();
                    }
                    self.expect(&Tok::RParen)?;
                    return Ok(Expr::Call(name, args));
                }
                Ok(Expr::Var(name))
            }
            Tok::LParen => {
                self.skip_nl();
                let e = self.parse_expr()?;
                self.skip_nl();
                self.expect(&Tok::RParen)?;
                Ok(e)
            }
            Tok::LBracket => {
                let mut items = Vec::new();
                self.skip_nl();
                while !matches!(self.peek(), Tok::RBracket) {
                    items.push(self.parse_expr()?);
                    self.skip_nl();
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                    self.skip_nl();
                }
                self.expect(&Tok::RBracket)?;
                Ok(Expr::Array(items))
            }
            other => Err(anyhow!("AHK parse error: unexpected token {other:?}")),
        }
    }
}

// ---------------------------------------------------------------------------
// Interpreter
// ---------------------------------------------------------------------------

enum Flow {
    Normal,
    Break(u32),
    Continue(u32),
    Return(Value),
}

pub struct Interpreter {
    vars: HashMap<String, Value>,
    funcs: HashMap<String, FuncDef>,
    frames: Vec<HashMap<String, Value>>,
    a_index: Vec<i64>,
    pub steps: u64,
}

impl Interpreter {
    pub fn new() -> Self {
        Self {
            vars: HashMap::new(),
            funcs: HashMap::new(),
            frames: Vec::new(),
            a_index: Vec::new(),
            steps: 0,
        }
    }

    pub fn set_var(&mut self, name: &str, value: Value) {
        let key = name.to_ascii_lowercase();
        self.vars.insert(key.clone(), value.clone());
        if let Some(frame) = self.frames.last_mut() {
            frame.insert(key, value);
        }
    }

    pub fn set_num(&mut self, name: &str, v: f64) {
        self.set_var(name, Value::Num(v));
    }

    pub fn set_str(&mut self, name: &str, v: impl Into<String>) {
        self.set_var(name, Value::Str(v.into()));
    }

    pub fn get_var(&self, name: &str) -> Option<&Value> {
        let key = name.to_ascii_lowercase();
        for f in self.frames.iter().rev() {
            if let Some(v) = f.get(&key) {
                return Some(v);
            }
        }
        self.vars.get(&key)
    }

    pub fn run(&mut self, program: &str, host: &mut dyn Host) -> Result<Value> {
        self.execute(&Program::from_ahk(program)?, host)
    }
    pub fn execute(&mut self, program: &Program, host: &mut dyn Host) -> Result<Value> {
        let stmts = &program.steps;
        // Register top-level function definitions first.
        for s in stmts {
            if let Stmt::FuncDef(name, def) = s {
                self.funcs.insert(name.to_ascii_lowercase(), def.clone());
            }
        }
        match self.exec_stmts(stmts, host)? {
            Flow::Return(v) => Ok(v),
            _ => Ok(Value::Void),
        }
    }

    fn check_cancel(&self, host: &dyn Host) -> Result<()> {
        if host.cancelled() {
            bail!(CANCEL_ERR);
        }
        Ok(())
    }

    fn exec_stmts(&mut self, stmts: &[Stmt], host: &mut dyn Host) -> Result<Flow> {
        for s in stmts {
            match self.exec_stmt(s, host)? {
                Flow::Normal => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal)
    }

    fn exec_stmt(&mut self, stmt: &Stmt, host: &mut dyn Host) -> Result<Flow> {
        self.check_cancel(host)?;
        self.steps += 1;
        match stmt {
            Stmt::Nop => Ok(Flow::Normal),
            Stmt::FuncDef(name, def) => {
                self.funcs.insert(name.to_ascii_lowercase(), def.clone());
                Ok(Flow::Normal)
            }
            Stmt::Expr(e) => {
                self.eval(e, host)?;
                Ok(Flow::Normal)
            }
            Stmt::If(cond, then, else_body) => {
                if self.eval(cond, host)?.truthy() {
                    self.exec_stmts(then, host)
                } else if let Some(eb) = else_body {
                    self.exec_stmts(eb, host)
                } else {
                    Ok(Flow::Normal)
                }
            }
            Stmt::Loop(count, body) => {
                let n: Option<i64> = match count {
                    Some(c) => Some(self.eval(c, host)?.num().trunc() as i64),
                    None => None,
                };
                let mut i = 1i64;
                loop {
                    self.check_cancel(host)?;
                    if let Some(n) = n {
                        if i > n.max(0) {
                            break;
                        }
                    }
                    self.a_index.push(i);
                    let flow = self.exec_stmts(body, host);
                    self.a_index.pop();
                    match flow? {
                        Flow::Normal => {}
                        Flow::Continue(1) => {}
                        Flow::Break(1) => break,
                        Flow::Continue(k) if k > 1 => return Ok(Flow::Continue(k - 1)),
                        Flow::Break(k) if k > 1 => return Ok(Flow::Break(k - 1)),
                        Flow::Continue(_) => {}
                        Flow::Break(_) => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                    i += 1;
                }
                Ok(Flow::Normal)
            }
            Stmt::While(cond, body) => {
                loop {
                    self.check_cancel(host)?;
                    if !self.eval(cond, host)?.truthy() {
                        break;
                    }
                    match self.exec_stmts(body, host)? {
                        Flow::Normal | Flow::Continue(0..=1) => {}
                        Flow::Continue(k) => return Ok(Flow::Continue(k - 1)),
                        Flow::Break(1) => break,
                        Flow::Break(k) if k > 1 => return Ok(Flow::Break(k - 1)),
                        Flow::Break(_) => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::For(var, iter, body) => {
                let value = self.eval(iter, host)?;
                let items: Vec<Value> = match value {
                    Value::Array(a) => a,
                    Value::Void => Vec::new(),
                    v => vec![v],
                };
                let mut i = 1i64;
                for item in items {
                    self.check_cancel(host)?;
                    self.assign(var, item);
                    self.a_index.push(i);
                    let flow = self.exec_stmts(body, host);
                    self.a_index.pop();
                    match flow? {
                        Flow::Normal => {}
                        Flow::Continue(1) => {}
                        Flow::Break(1) => break,
                        Flow::Continue(k) if k > 1 => return Ok(Flow::Continue(k - 1)),
                        Flow::Break(k) if k > 1 => return Ok(Flow::Break(k - 1)),
                        Flow::Continue(_) => {}
                        Flow::Break(_) => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                    i += 1;
                }
                Ok(Flow::Normal)
            }
            Stmt::Switch(subject, cases, default) => {
                let val = self.eval(subject, host)?;
                for (vals, body) in cases {
                    for ce in vals {
                        let cv = self.eval(ce, host)?;
                        if values_equal(&val, &cv, false) {
                            return self.exec_stmts(body, host);
                        }
                    }
                }
                if let Some(d) = default {
                    return self.exec_stmts(d, host);
                }
                Ok(Flow::Normal)
            }
            Stmt::Break(n) => Ok(Flow::Break(*n)),
            Stmt::Continue(n) => Ok(Flow::Continue(*n)),
            Stmt::Return(e) => {
                let v = match e {
                    Some(expr) => self.eval(expr, host)?,
                    None => Value::Void,
                };
                Ok(Flow::Return(v))
            }
        }
    }

    fn assign(&mut self, name: &str, value: Value) {
        let key = name.to_ascii_lowercase();
        if let Some(frame) = self.frames.last_mut() {
            if frame.contains_key(&key) || !self.vars.contains_key(&key) {
                frame.insert(key, value);
            } else {
                self.vars.insert(key, value);
            }
        } else {
            self.vars.insert(key, value);
        }
    }

    fn eval(&mut self, e: &Expr, host: &mut dyn Host) -> Result<Value> {
        match e {
            Expr::Num(n) => Ok(Value::Num(*n)),
            Expr::Str(s) => Ok(Value::Str(s.clone())),
            Expr::Var(name) => {
                if name.eq_ignore_ascii_case("A_Index") {
                    return Ok(Value::Num(self.a_index.last().copied().unwrap_or(0) as f64));
                }
                Ok(self
                    .get_var(name)
                    .cloned()
                    .unwrap_or_else(|| Value::Num(0.0)))
            }
            Expr::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    out.push(self.eval(it, host)?);
                }
                Ok(Value::Array(out))
            }
            Expr::Unary(op, inner) => {
                let v = self.eval(inner, host)?;
                Ok(match op {
                    UnOp::Neg => Value::Num(-v.num()),
                    UnOp::Pos => Value::Num(v.num()),
                    UnOp::Not => Value::Num(if v.truthy() { 0.0 } else { 1.0 }),
                })
            }
            Expr::Binary(op, a, b) => {
                // Short-circuit logical operators.
                match op {
                    BinOp::And => {
                        let av = self.eval(a, host)?;
                        if !av.truthy() {
                            return Ok(Value::Num(0.0));
                        }
                        let bv = self.eval(b, host)?;
                        return Ok(Value::Num(if bv.truthy() { 1.0 } else { 0.0 }));
                    }
                    BinOp::Or => {
                        let av = self.eval(a, host)?;
                        if av.truthy() {
                            return Ok(Value::Num(1.0));
                        }
                        let bv = self.eval(b, host)?;
                        return Ok(Value::Num(if bv.truthy() { 1.0 } else { 0.0 }));
                    }
                    _ => {}
                }
                let av = self.eval(a, host)?;
                let bv = self.eval(b, host)?;
                Ok(match op {
                    BinOp::Add => Value::Num(av.num() + bv.num()),
                    BinOp::Sub => Value::Num(av.num() - bv.num()),
                    BinOp::Mul => Value::Num(av.num() * bv.num()),
                    BinOp::Div => {
                        let d = bv.num();
                        Value::Num(if d == 0.0 { 0.0 } else { av.num() / d })
                    }
                    BinOp::IDiv => {
                        let d = bv.num();
                        Value::Num(if d == 0.0 {
                            0.0
                        } else {
                            (av.num() / d).floor()
                        })
                    }
                    BinOp::Mod => {
                        let d = bv.num();
                        Value::Num(if d == 0.0 { 0.0 } else { av.num() % d })
                    }
                    BinOp::Pow => Value::Num(av.num().powf(bv.num())),
                    BinOp::Eq => Value::Num(if values_equal(&av, &bv, false) {
                        1.0
                    } else {
                        0.0
                    }),
                    BinOp::EqCase => Value::Num(if values_equal(&av, &bv, true) {
                        1.0
                    } else {
                        0.0
                    }),
                    BinOp::Ne => Value::Num(if !values_equal(&av, &bv, false) {
                        1.0
                    } else {
                        0.0
                    }),
                    BinOp::Gt | BinOp::Ge | BinOp::Lt | BinOp::Le => {
                        let ord = if let (Some(x), Some(y)) = (av.num_opt(), bv.num_opt()) {
                            x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal)
                        } else {
                            av.to_str()
                                .to_ascii_lowercase()
                                .cmp(&bv.to_str().to_ascii_lowercase())
                        };
                        let res = match op {
                            BinOp::Gt => ord.is_gt(),
                            BinOp::Ge => ord.is_ge(),
                            BinOp::Lt => ord.is_lt(),
                            BinOp::Le => ord.is_le(),
                            _ => false,
                        };
                        Value::Num(if res { 1.0 } else { 0.0 })
                    }
                    BinOp::And | BinOp::Or => Value::Num(0.0),
                })
            }
            Expr::Assign(name, rhs) => {
                let v = self.eval(rhs, host)?;
                self.assign(name, v.clone());
                Ok(v)
            }
            Expr::Concat(parts) => {
                let mut s = String::new();
                for p in parts {
                    s.push_str(&self.eval(p, host)?.to_str());
                }
                Ok(Value::Str(s))
            }
            Expr::Ternary(c, a, b) => {
                if self.eval(c, host)?.truthy() {
                    self.eval(a, host)
                } else {
                    self.eval(b, host)
                }
            }
            Expr::Spread(inner) => self.eval(inner, host),
            Expr::Call(name, args) => {
                let mut vals = Vec::new();
                for a in args {
                    match a {
                        Expr::Spread(inner) => match self.eval(inner, host)? {
                            Value::Array(items) => vals.extend(items),
                            v => vals.push(v),
                        },
                        _ => vals.push(self.eval(a, host)?),
                    }
                }
                let value = self.call(name, vals, host)?;
                if name.eq_ignore_ascii_case("DllCall") {
                    if let Some(Expr::Assign(var, _)) = args.get(2) {
                        self.assign(var, value.clone());
                    }
                }
                Ok(value)
            }
        }
    }

    fn call(&mut self, name: &str, args: Vec<Value>, host: &mut dyn Host) -> Result<Value> {
        let lower = name.to_ascii_lowercase();
        // Built-in math/string functions.
        let a = |i: usize| args.get(i).map(|v| v.num()).unwrap_or(0.0);
        match lower.as_str() {
            "sqrt" => return Ok(Value::Num(a(0).sqrt())),
            "mod" => {
                let (x, y) = (a(0), a(1));
                return Ok(Value::Num(if y == 0.0 { 0.0 } else { x % y }));
            }
            "floor" => return Ok(Value::Num(a(0).floor())),
            "ceil" => return Ok(Value::Num(a(0).ceil())),
            "abs" => return Ok(Value::Num(a(0).abs())),
            "round" => {
                let x = a(0);
                let places = args.get(1).map(|v| v.num() as i32).unwrap_or(0);
                let m = 10f64.powi(places);
                return Ok(Value::Num((x * m).round() / m));
            }
            "max" => {
                let m = args
                    .iter()
                    .map(|v| v.num())
                    .fold(f64::NEG_INFINITY, f64::max);
                return Ok(Value::Num(m));
            }
            "min" => {
                let m = args.iter().map(|v| v.num()).fold(f64::INFINITY, f64::min);
                return Ok(Value::Num(m));
            }
            "strlen" => {
                return Ok(Value::Num(
                    args.first()
                        .map(|v| v.to_str().chars().count())
                        .unwrap_or(0) as f64,
                ))
            }
            "substr" => {
                let s: Vec<char> = args
                    .first()
                    .map(|v| v.to_str())
                    .unwrap_or_default()
                    .chars()
                    .collect();
                let start = (a(1).trunc() as i64 - 1).max(0) as usize;
                let len = args.get(2).map(|v| v.num().trunc() as usize);
                let sub: String = match len {
                    Some(l) => s.iter().skip(start).take(l).collect(),
                    None => s.iter().skip(start).collect(),
                };
                return Ok(Value::Str(sub));
            }
            "instr" => {
                let hay = args
                    .first()
                    .map(|v| v.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let needle = args
                    .get(1)
                    .map(|v| v.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                return Ok(Value::Num(if needle.is_empty() {
                    1.0
                } else {
                    hay.find(&needle).map(|i| i as f64 + 1.0).unwrap_or(0.0)
                }));
            }
            _ => {}
        }
        if let Some(def) = self.funcs.get(&lower).cloned() {
            if self.frames.len() > 128 {
                bail!("AHK recursion limit exceeded in {name}");
            }
            let mut frame: HashMap<String, Value> = HashMap::new();
            let total_params = def.params.len();
            let mut variadic_name: Option<String> = None;
            for (idx, (pname, variadic, default)) in def.params.iter().enumerate() {
                let key = pname.to_ascii_lowercase();
                if *variadic {
                    variadic_name = Some(key.clone());
                    let rest: Vec<Value> = args.iter().skip(idx).cloned().collect();
                    frame.insert(key, Value::Array(rest));
                    break;
                }
                if let Some(v) = args.get(idx) {
                    frame.insert(key, v.clone());
                } else if let Some(d) = default {
                    let v = self.eval(d, host)?;
                    frame.insert(key, v);
                } else {
                    frame.insert(key, Value::Num(0.0));
                }
            }
            let _ = (total_params, variadic_name);
            self.frames.push(frame);
            let flow = self.exec_stmts(&def.body, host);
            self.frames.pop();
            return match flow? {
                Flow::Return(v) => Ok(v),
                _ => Ok(Value::Void),
            };
        }
        host.call(&lower, args)
    }
}

fn values_equal(a: &Value, b: &Value, case_sensitive: bool) -> bool {
    if let (Some(x), Some(y)) = (a.num_opt(), b.num_opt()) {
        if matches!(a, Value::Num(_)) || matches!(b, Value::Num(_)) {
            return (x - y).abs() < 1e-12;
        }
    }
    let (sa, sb) = (a.to_str(), b.to_str());
    // AHK treats numeric strings numerically for `=`.
    if let (Some(x), Some(y)) = (sa.trim().parse::<f64>().ok(), sb.trim().parse::<f64>().ok()) {
        if !sa.trim().is_empty() && !sb.trim().is_empty() {
            return (x - y).abs() < 1e-12;
        }
    }
    if case_sensitive {
        sa == sb
    } else {
        sa.eq_ignore_ascii_case(&sb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestHost {
        calls: Vec<(String, Vec<Value>)>,
    }
    impl Host for TestHost {
        fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value> {
            self.calls.push((name.to_string(), args.clone()));
            Ok(Value::Num(0.0))
        }
    }

    #[test]
    fn patterns_and_paths() {
        let squares = Program::from_json(include_str!("../patterns/Squares.json")).unwrap();
        let mut it = Interpreter::new();
        it.set_num("size", 1.0);
        it.set_num("reps", 2.0);
        it.set_str("TCFBKey", "sc011");
        it.set_str("TCLRKey", "sc01e");
        it.set_str("AFCFBKey", "sc01f");
        it.set_str("AFCLRKey", "sc020");
        let mut h = TestHost { calls: vec![] };
        it.execute(&squares, &mut h).unwrap();
        let sends: Vec<_> = h.calls.iter().filter(|(n, _)| n == "send").collect();
        assert!(sends.len() >= 8);
        assert_eq!(sends[0].1[0], Value::Str("{sc011 down}".into()));
        let walks: Vec<_> = h.calls.iter().filter(|(n, _)| n == "walk").collect();
        assert_eq!(walks.len(), 8);
        assert_eq!(walks[0].1[0], Value::Num(6.0));
    }

    #[test]
    fn conditionals_functions_switch() {
        let prog = r#"
            MoveMethod := "walk"
            total := 0
            if (MoveMethod = "walk") {
                total := total + 5
            } else {
                total := 100
            }
            for x in [1, 2, 3] {
                total := total + x
            }
            switch total {
                case 5:
                    total := 1
                case 11:
                    total := 2
                    total := total + 10
                default:
                    total := 99
            }
            Jump(2, 3)
            Jump(a, b) {
                global total
                total := total + a * b
                return total
            }
        "#;
        let mut it = Interpreter::new();
        let mut h = TestHost { calls: vec![] };
        let r = it.run(prog, &mut h).unwrap();
        assert_eq!(it.get_var("total").unwrap().num(), 18.0);
        assert!(matches!(r, Value::Void));
    }

    #[test]
    fn concat_functions_and_math() {
        let prog = r#"
            k := "sc011"
            out := "{" k " down}"
            a := 2 ** 3
            b := (7 // 2)
            c := Max(1400 - 1500 // 10000, -1)
            send out
            HyperSleep(50)
        "#;
        let mut it = Interpreter::new();
        let mut h = TestHost { calls: vec![] };
        it.run(prog, &mut h).unwrap();
        assert_eq!(it.get_var("out").unwrap().to_str(), "{sc011 down}");
        assert_eq!(it.get_var("a").unwrap().num(), 8.0);
        assert_eq!(it.get_var("b").unwrap().num(), 3.0);
        assert_eq!(it.get_var("c").unwrap().num(), 1400.0);
        assert_eq!(h.calls[0].1[0], Value::Str("{sc011 down}".into()));
    }
}
