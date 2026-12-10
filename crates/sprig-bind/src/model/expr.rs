//! The expressions markup binds: names and their fields (`score`, `item.name`), numbers, strings in quotes,
//! `true` and `false`; `!` and `-`; `*`, `/`, `%`, `+` (which joins strings), `-`; comparisons; `&&` and `||`;
//! `a ? b : c`; parentheses; and the functions `t(key, ...)` (a translation), `fixed(x, digits)` and
//! `round(x)`.

use std::fmt;

use super::Value;

/// A parsed expression.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expr {
    Lit(Value),
    /// A name, and the field read from it (`item.name`), if any.
    Name(String, Option<String>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Mul,
    Div,
    Rem,
    Add,
    Sub,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Func {
    T,
    Fixed,
    Round,
}

/// Why an expression didn't parse: what was wrong, and the byte it was found at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ParseError {
    pub message: String,
    pub at: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at byte {})", self.message, self.at)
    }
}

pub(crate) fn parse(src: &str) -> Result<Expr, ParseError> {
    let mut p = Parser { src, pos: 0 };
    let e = p.ternary()?;
    p.space();
    if p.pos < src.len() {
        return Err(p.error(format!("`{}` after the expression", &src[p.pos..])));
    }
    Ok(e)
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn error(&self, message: String) -> ParseError {
        ParseError { message, at: self.pos }
    }

    fn space(&mut self) {
        let rest = &self.src[self.pos..];
        self.pos += rest.len() - rest.trim_start().len();
    }

    /// Takes `token` if it's next.
    fn eat(&mut self, token: &str) -> bool {
        self.space();
        if self.src[self.pos..].starts_with(token) {
            self.pos += token.len();
            true
        } else {
            false
        }
    }

    fn ternary(&mut self) -> Result<Expr, ParseError> {
        let cond = self.binary(0)?;
        if !self.eat("?") {
            return Ok(cond);
        }
        let yes = self.ternary()?;
        if !self.eat(":") {
            return Err(self.error("`:` for the `?`".into()));
        }
        let no = self.ternary()?;
        Ok(Expr::If(Box::new(cond), Box::new(yes), Box::new(no)))
    }

    /// Operators from loosest to tightest; the tokens of each level, longest first.
    const LEVELS: [&'static [(&'static str, Op)]; 5] = [
        &[("||", Op::Or)],
        &[("&&", Op::And)],
        &[
            ("==", Op::Eq),
            ("!=", Op::Ne),
            ("<=", Op::Le),
            (">=", Op::Ge),
            ("<", Op::Lt),
            (">", Op::Gt),
        ],
        &[("+", Op::Add), ("-", Op::Sub)],
        &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Rem)],
    ];

    fn binary(&mut self, level: usize) -> Result<Expr, ParseError> {
        if level == Self::LEVELS.len() {
            return self.unary();
        }
        let mut left = self.binary(level + 1)?;
        'more: loop {
            for &(token, op) in Self::LEVELS[level] {
                if self.eat(token) {
                    let right = self.binary(level + 1)?;
                    left = Expr::Bin(op, Box::new(left), Box::new(right));
                    continue 'more;
                }
            }
            return Ok(left);
        }
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        // `!=` is a comparison, not a `!`, but it can't start an operand anyway.
        if self.eat("!") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.eat("-") {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        self.space();
        let rest = &self.src[self.pos..];
        let Some(c) = rest.chars().next() else {
            return Err(self.error("an expression ends too soon".into()));
        };
        if self.eat("(") {
            let e = self.ternary()?;
            if !self.eat(")") {
                return Err(self.error("`)` to close the `(`".into()));
            }
            return Ok(e);
        }
        if c == '\'' || c == '"' {
            let Some(end) = rest[1..].find(c) else {
                return Err(self.error("a string that isn't closed".into()));
            };
            self.pos += end + 2;
            return Ok(Expr::Lit(Value::Str(rest[1..end + 1].into())));
        }
        if c.is_ascii_digit() || c == '.' {
            let len = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(rest.len());
            let n = rest[..len]
                .parse::<f64>()
                .map_err(|_| self.error(format!("`{}` isn't a number", &rest[..len])))?;
            self.pos += len;
            return Ok(Expr::Lit(Value::Num(n)));
        }
        let name = self.name()?;
        match name.as_str() {
            "true" => return Ok(Expr::Lit(Value::Bool(true))),
            "false" => return Ok(Expr::Lit(Value::Bool(false))),
            _ => {}
        }
        if self.eat("(") {
            let func = match name.as_str() {
                "t" => Func::T,
                "fixed" => Func::Fixed,
                "round" => Func::Round,
                _ => return Err(self.error(format!("no function `{name}`: there's t, fixed and round"))),
            };
            let mut args = Vec::new();
            if !self.eat(")") {
                loop {
                    args.push(self.ternary()?);
                    if self.eat(")") {
                        break;
                    }
                    if !self.eat(",") {
                        return Err(self.error("`,` or `)` in the arguments".into()));
                    }
                }
            }
            let want = match func {
                Func::T => 1..=usize::MAX,
                Func::Fixed => 2..=2,
                Func::Round => 1..=1,
            };
            if !want.contains(&args.len()) {
                return Err(self.error(format!("`{name}` takes {} arguments, not {}", want.start(), args.len())));
            }
            return Ok(Expr::Call(func, args));
        }
        let field = if self.eat(".") { Some(self.name()?) } else { None };
        Ok(Expr::Name(name, field))
    }

    fn name(&mut self) -> Result<String, ParseError> {
        self.space();
        let rest = &self.src[self.pos..];
        let len = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if len == 0 || rest.starts_with(|c: char| c.is_ascii_digit()) {
            let what = rest.chars().next().map_or("the end".to_owned(), |c| format!("`{c}`"));
            return Err(self.error(format!("a name or a value, not {what}")));
        }
        self.pos += len;
        Ok(rest[..len].to_owned())
    }
}

/// The names an expression reads, each with the field read from it, if any.
pub(crate) fn names<'a>(e: &'a Expr, out: &mut Vec<(&'a str, Option<&'a str>)>) {
    match e {
        Expr::Lit(_) => {}
        Expr::Name(n, f) => out.push((n, f.as_deref())),
        Expr::Not(a) | Expr::Neg(a) => names(a, out),
        Expr::Bin(_, a, b) => {
            names(a, out);
            names(b, out);
        }
        Expr::If(a, b, c) => {
            names(a, out);
            names(b, out);
            names(c, out);
        }
        Expr::Call(_, args) => args.iter().for_each(|a| names(a, out)),
    }
}

/// Evaluates `e`, reading names through `name` and translating through `translate`.
pub(crate) fn eval(
    e: &Expr,
    name: &dyn Fn(&str, Option<&str>) -> Value,
    translate: &dyn Fn(&str, &[Value]) -> String,
) -> Value {
    let ev = |e: &Expr| eval(e, name, translate);
    match e {
        Expr::Lit(v) => v.clone(),
        Expr::Name(n, f) => name(n, f.as_deref()),
        Expr::Not(a) => Value::Bool(!ev(a).truthy()),
        Expr::Neg(a) => Value::Num(-ev(a).num()),
        Expr::Bin(Op::And, a, b) => {
            let a = ev(a);
            if a.truthy() { ev(b) } else { a }
        }
        Expr::Bin(Op::Or, a, b) => {
            let a = ev(a);
            if a.truthy() { a } else { ev(b) }
        }
        Expr::Bin(op, a, b) => {
            let (a, b) = (ev(a), ev(b));
            match op {
                Op::Add => match (&a, &b) {
                    (Value::Num(x), Value::Num(y)) => Value::Num(x + y),
                    _ => Value::Str(format!("{a}{b}").into()),
                },
                Op::Sub => Value::Num(a.num() - b.num()),
                Op::Mul => Value::Num(a.num() * b.num()),
                Op::Div => Value::Num(a.num() / b.num()),
                Op::Rem => Value::Num(a.num() % b.num()),
                Op::Eq => Value::Bool(a == b),
                Op::Ne => Value::Bool(a != b),
                Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                    let order = match (&a, &b) {
                        (Value::Str(x), Value::Str(y)) => x.partial_cmp(y),
                        _ => a.num().partial_cmp(&b.num()),
                    };
                    let Some(o) = order else { return Value::Bool(false) };
                    Value::Bool(match op {
                        Op::Lt => o.is_lt(),
                        Op::Le => o.is_le(),
                        Op::Gt => o.is_gt(),
                        _ => o.is_ge(),
                    })
                }
                Op::And | Op::Or => unreachable!("handled above"),
            }
        }
        Expr::If(c, y, n) => {
            if ev(c).truthy() {
                ev(y)
            } else {
                ev(n)
            }
        }
        Expr::Call(Func::T, args) => {
            let key = ev(&args[0]).to_string();
            let rest: Vec<Value> = args[1..].iter().map(ev).collect();
            Value::Str(translate(&key, &rest).into())
        }
        Expr::Call(Func::Fixed, args) => {
            let digits = ev(&args[1]).num().clamp(0.0, 20.0) as usize;
            Value::Str(format!("{:.*}", digits, ev(&args[0]).num()).into())
        }
        Expr::Call(Func::Round, args) => Value::Num(ev(&args[0]).num().round()),
    }
}

/// Fills `{0}`, `{1}` and on in `text` with `args`.
pub(crate) fn fill(text: &str, args: &[Value], out: &mut String) {
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let close = after.find('}');
        match close.and_then(|c| after[..c].parse::<usize>().ok().map(|i| (c, i))) {
            Some((c, i)) => {
                if let Some(a) = args.get(i) {
                    use std::fmt::Write as _;
                    _ = write!(out, "{a}");
                }
                rest = &after[c + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
}
