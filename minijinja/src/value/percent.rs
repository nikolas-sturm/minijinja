//! Python's `%` string formatting (`"%.2f" % x`, `"%s and %s" % (a, b)`,
//! `"%(name)s" % map`), as Jinja2 templates get it from Python.
//!
//! `ops::rem` calls [`format`] when the left operand is a string. The rules
//! follow Python's `printf`-style formatting: mapping keys, the flags
//! `-+ 0#`, width and precision (also `*`), and the conversions
//! `d i u o x X e E f F g G c r a s %`.

use crate::error::{Error, ErrorKind};
use crate::value::{Value, ValueKind};

fn err(msg: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidOperation, msg.into())
}

/// Format `fmt % rhs` as Python does. A sequence on the right holds the
/// arguments (Python's tuple); if it does not fit the placeholders but the
/// format takes exactly one value, the sequence itself is that value
/// (Python's `"%s" % [1, 2]`). A map on the right serves `%(key)s`.
pub fn format(fmt: &str, rhs: &Value) -> Result<Value, Error> {
    if rhs.kind() == ValueKind::Seq {
        let args: Vec<Value> = rhs.try_iter()?.collect();
        match format_with(fmt, &Args::Positional(&args)) {
            Ok(s) => return Ok(Value::from(s)),
            Err(e) => {
                // Templates cannot tell a tuple from a list: a sequence that
                // does not fit may be the one value (`"%s" % [1, 2]`). If it
                // does not fit as that either, the first error is Python's.
                if count_single(fmt) != Some(1) {
                    return Err(e);
                }
                return format_with(fmt, &Args::Positional(std::slice::from_ref(rhs)))
                    .map(Value::from)
                    .map_err(|_| e);
            }
        }
    }
    if rhs.kind() == ValueKind::Map && uses_keys(fmt) {
        return format_with(fmt, &Args::Mapping(rhs)).map(Value::from);
    }
    format_with(fmt, &Args::Positional(std::slice::from_ref(rhs))).map(Value::from)
}

enum Args<'a> {
    Positional(&'a [Value]),
    Mapping(&'a Value),
}

/// Whether any placeholder has a `(key)`.
fn uses_keys(fmt: &str) -> bool {
    let b = fmt.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if b.get(i + 1) == Some(&b'%') {
                i += 2;
                continue;
            }
            if b.get(i + 1) == Some(&b'(') {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// How many values the format takes, when that is fixed (no `*`).
fn count_single(fmt: &str) -> Option<usize> {
    let mut n = 0;
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        match chars.peek() {
            Some('%') => {
                chars.next();
            }
            Some(_) => {
                for c in chars.by_ref() {
                    if c == '*' {
                        return None;
                    }
                    if c.is_ascii_alphabetic() && !"hlL".contains(c) {
                        break;
                    }
                }
                n += 1;
            }
            None => return None,
        }
    }
    Some(n)
}

struct Spec {
    left: bool,
    zero: bool,
    plus: bool,
    space: bool,
    alt: bool,
    width: usize,
    prec: Option<usize>,
}

fn format_with(fmt: &str, args: &Args<'_>) -> Result<String, Error> {
    let mut out = String::with_capacity(fmt.len() + 8);
    let mut chars = fmt.chars().peekable();
    let mut next = 0usize;
    let mut take = |what: &str| -> Result<Value, Error> {
        match args {
            Args::Positional(list) => {
                let v = list
                    .get(next)
                    .cloned()
                    .ok_or_else(|| err("not enough arguments for format string"))?;
                next += 1;
                Ok(v)
            }
            Args::Mapping(_) => Err(err(format!("format requires a mapping key for {}", what))),
        }
    };
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        // Mapping key.
        let mut keyed: Option<Value> = None;
        if chars.peek() == Some(&'(') {
            chars.next();
            let mut depth = 1;
            let mut key = String::new();
            for c in chars.by_ref() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                key.push(c);
            }
            if depth != 0 {
                return Err(err("incomplete format key"));
            }
            let map = match args {
                Args::Mapping(m) => *m,
                Args::Positional(_) => return Err(err("format requires a mapping")),
            };
            let v = map.get_item(&Value::from(key.as_str()))?;
            if v.is_undefined() {
                return Err(err(format!("format key {:?} is missing", key)));
            }
            keyed = Some(v);
        }
        let mut spec = Spec {
            left: false,
            zero: false,
            plus: false,
            space: false,
            alt: false,
            width: 0,
            prec: None,
        };
        while let Some(&f) = chars.peek() {
            match f {
                '-' => spec.left = true,
                '0' => spec.zero = true,
                '+' => spec.plus = true,
                ' ' => spec.space = true,
                '#' => spec.alt = true,
                _ => break,
            }
            chars.next();
        }
        if chars.peek() == Some(&'*') {
            chars.next();
            let w = int_of(&take("*")?, "*")?;
            if w < 0 {
                spec.left = true;
            }
            spec.width = usize::try_from(w.unsigned_abs()).unwrap_or(usize::MAX);
        } else {
            spec.width = digits(&mut chars);
        }
        if chars.peek() == Some(&'.') {
            chars.next();
            if chars.peek() == Some(&'*') {
                chars.next();
                let p = int_of(&take("*")?, "*")?;
                spec.prec = Some(usize::try_from(p.max(0)).unwrap_or(usize::MAX));
            } else {
                spec.prec = Some(digits(&mut chars));
            }
        }
        while matches!(chars.peek(), Some('h' | 'l' | 'L')) {
            chars.next();
        }
        let conv = chars.next().ok_or_else(|| err("incomplete format"))?;
        if conv == '%' {
            out.push('%');
            continue;
        }
        let v = match keyed {
            Some(v) => v,
            None => take(&conv.to_string())?,
        };
        let body = convert(conv, &v, &spec)?;
        pad(&mut out, &body, conv, &spec);
    }
    if let Args::Positional(list) = args {
        if next < list.len() {
            return Err(err("not all arguments converted during string formatting"));
        }
    }
    Ok(out)
}

fn digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> usize {
    let mut n = 0usize;
    while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
        n = n.saturating_mul(10).saturating_add(d as usize);
        chars.next();
    }
    n
}

fn int_of(v: &Value, conv: &str) -> Result<i128, Error> {
    if v.kind() == ValueKind::Bool {
        return Ok(i128::from(v.is_true()));
    }
    if v.kind() != ValueKind::Number {
        return Err(err(format!(
            "%{} format: a real number is required, not {}",
            conv,
            v.kind()
        )));
    }
    if let Ok(i) = i128::try_from(v.clone()) {
        return Ok(i);
    }
    let f = f64::try_from(v.clone()).map_err(|_| err("number out of range"))?;
    if !f.is_finite() {
        return Err(err("cannot convert float infinity or NaN to integer"));
    }
    Ok(f.trunc() as i128)
}

fn float_of(v: &Value, conv: char) -> Result<f64, Error> {
    if v.kind() == ValueKind::Bool {
        return Ok(if v.is_true() { 1.0 } else { 0.0 });
    }
    if v.kind() != ValueKind::Number {
        return Err(err(format!(
            "%{} format: a real number is required, not {}",
            conv,
            v.kind()
        )));
    }
    f64::try_from(v.clone()).map_err(|_| err("number out of range"))
}

/// Python's `str()` of a value.
fn py_str(v: &Value) -> String {
    match v.kind() {
        ValueKind::None => "None".into(),
        ValueKind::Undefined => String::new(),
        ValueKind::Bool => (if v.is_true() { "True" } else { "False" }).into(),
        _ => v.to_string(),
    }
}

/// Python's `repr()` of a value (strings quoted).
fn py_repr(v: &Value) -> String {
    match v.as_str() {
        Some(s) if v.kind() == ValueKind::String => {
            let q = if s.contains('\'') && !s.contains('"') {
                '"'
            } else {
                '\''
            };
            let mut out = String::with_capacity(s.len() + 2);
            out.push(q);
            for c in s.chars() {
                match c {
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if c == q => {
                        out.push('\\');
                        out.push(c);
                    }
                    c => out.push(c),
                }
            }
            out.push(q);
            out
        }
        _ => py_str(v),
    }
}

fn sign(neg: bool, spec: &Spec) -> &'static str {
    if neg {
        "-"
    } else if spec.plus {
        "+"
    } else if spec.space {
        " "
    } else {
        ""
    }
}

fn convert(conv: char, v: &Value, spec: &Spec) -> Result<String, Error> {
    Ok(match conv {
        's' => trunc(py_str(v), spec.prec),
        'r' | 'a' => trunc(py_repr(v), spec.prec),
        'c' => match v.as_str() {
            Some(s) if v.kind() == ValueKind::String => {
                let mut it = s.chars();
                match (it.next(), it.next()) {
                    (Some(c), None) => c.to_string(),
                    _ => return Err(err("%c requires an int or a unicode character")),
                }
            }
            _ => {
                let n = int_of(v, "c")?;
                u32::try_from(n)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| err("%c arg not in range"))?
                    .to_string()
            }
        },
        'd' | 'i' | 'u' | 'o' | 'x' | 'X' => {
            let n = int_of(v, &conv.to_string())?;
            let mag = n.unsigned_abs();
            let mut digits = match conv {
                'o' => format!("{:o}", mag),
                'x' => format!("{:x}", mag),
                'X' => format!("{:X}", mag),
                _ => mag.to_string(),
            };
            if let Some(p) = spec.prec {
                while digits.len() < p {
                    digits.insert(0, '0');
                }
            }
            let prefix = match (conv, spec.alt) {
                ('o', true) => "0o",
                ('x', true) => "0x",
                ('X', true) => "0X",
                _ => "",
            };
            format!("{}{}{}", sign(n < 0, spec), prefix, digits)
        }
        'e' | 'E' | 'f' | 'F' | 'g' | 'G' => {
            let f = float_of(v, conv)?;
            let upper = conv.is_ascii_uppercase();
            let body = if f.is_nan() {
                "nan".to_string()
            } else if f.is_infinite() {
                "inf".to_string()
            } else {
                let a = f.abs();
                let p = spec.prec.unwrap_or(6);
                match conv.to_ascii_lowercase() {
                    'f' => format!("{:.*}", p, a),
                    'e' => exp_form(a, p),
                    _ => general(a, p, spec.alt),
                }
            };
            let body = if upper { body.to_uppercase() } else { body };
            format!(
                "{}{}",
                sign(f.is_sign_negative() && !f.is_nan(), spec),
                body
            )
        }
        c => return Err(err(format!("unsupported format character {:?}", c))),
    })
}

fn trunc(s: String, prec: Option<usize>) -> String {
    match prec {
        Some(p) => s.chars().take(p).collect(),
        None => s,
    }
}

/// `%e`: `1.500000e+00` (at least two exponent digits, always a sign).
fn exp_form(a: f64, p: usize) -> String {
    let s = format!("{:.*e}", p, a);
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    format!(
        "{}e{}{:02}",
        mant,
        if exp < 0 { '-' } else { '+' },
        exp.abs()
    )
}

/// `%g`: `%e` or `%f` by the exponent, trailing zeros dropped unless `#`.
fn general(a: f64, p: usize, alt: bool) -> String {
    let p = p.max(1);
    let exp = if a == 0.0 {
        0
    } else {
        let s = format!("{:.*e}", p - 1, a);
        s.split_once('e')
            .and_then(|(_, e)| e.parse::<i32>().ok())
            .unwrap_or(0)
    };
    let p_i = i32::try_from(p).unwrap_or(i32::MAX);
    let mut s = if exp >= -4 && exp < p_i {
        let decimals = usize::try_from(p_i - 1 - exp).unwrap_or(0);
        format!("{:.*}", decimals, a)
    } else {
        exp_form(a, p - 1)
    };
    if !alt {
        let (mant, rest) = match s.find('e') {
            Some(i) => (s[..i].to_string(), s[i..].to_string()),
            None => (s.clone(), String::new()),
        };
        let mant = if mant.contains('.') {
            mant.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            mant
        };
        s = mant + &rest;
    }
    s
}

fn pad(out: &mut String, body: &str, conv: char, spec: &Spec) {
    let len = body.chars().count();
    if len >= spec.width {
        out.push_str(body);
        return;
    }
    let fill = spec.width - len;
    let numeric = "diuoxXeEfFgG".contains(conv);
    if spec.left {
        out.push_str(body);
        out.extend(std::iter::repeat(' ').take(fill));
    } else if spec.zero && numeric && !body.ends_with("inf") && !body.ends_with("nan") {
        // Zeros go after the sign and any 0x/0o prefix.
        let mut split = body.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
        if body[split..].starts_with('0')
            && matches!(body[split + 1..].chars().next(), Some('x' | 'X' | 'o'))
        {
            split += 2;
        }
        out.push_str(&body[..split]);
        out.extend(std::iter::repeat('0').take(fill));
        out.push_str(&body[split..]);
    } else {
        out.extend(std::iter::repeat(' ').take(fill));
        out.push_str(body);
    }
}
