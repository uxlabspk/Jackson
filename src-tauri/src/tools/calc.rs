//! Safe recursive-descent math evaluator (no eval). Grammar:
//! expr := term (('+'|'-') term)* ; term := unary (('*'|'/'|'%') unary)* ;
//! unary := ('-'|'+') unary | power ; power := atom ('^' unary)? ;
//! atom := number | ident | ident '(' args ')' | '(' expr ')'

use anyhow::{anyhow, bail, Result};

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

pub fn eval(src: &str) -> Result<f64> {
    if src.len() > 500 {
        bail!("expression too long");
    }
    let cleaned = src.replace(['×', '·'], "*").replace('÷', "/").replace("**", "^").replace(',', "");
    let mut p = P { s: cleaned.as_bytes(), i: 0 };
    let v = p.expr(0)?;
    p.ws();
    if p.i != p.s.len() {
        bail!("unexpected '{}' at position {}", p.s[p.i] as char, p.i);
    }
    if !v.is_finite() {
        bail!("result is not a finite number");
    }
    Ok(v)
}

pub fn fmt(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{:.10}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

impl<'a> P<'a> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }
    fn expr(&mut self, depth: usize) -> Result<f64> {
        if depth > 64 {
            bail!("expression nested too deeply");
        }
        let mut v = self.term(depth)?;
        while let Some(c) = self.peek() {
            match c {
                b'+' => {
                    self.i += 1;
                    v += self.term(depth)?
                }
                b'-' => {
                    self.i += 1;
                    v -= self.term(depth)?
                }
                _ => break,
            }
        }
        Ok(v)
    }
    fn term(&mut self, depth: usize) -> Result<f64> {
        let mut v = self.unary(depth)?;
        while let Some(c) = self.peek() {
            match c {
                b'*' => {
                    self.i += 1;
                    v *= self.unary(depth)?
                }
                b'/' => {
                    self.i += 1;
                    let d = self.unary(depth)?;
                    if d == 0.0 {
                        bail!("division by zero");
                    }
                    v /= d
                }
                b'%' => {
                    self.i += 1;
                    let d = self.unary(depth)?;
                    if d == 0.0 {
                        bail!("modulo by zero");
                    }
                    v %= d
                }
                _ => break,
            }
        }
        Ok(v)
    }
    fn unary(&mut self, depth: usize) -> Result<f64> {
        match self.peek() {
            Some(b'-') => {
                self.i += 1;
                Ok(-self.unary(depth + 1)?)
            }
            Some(b'+') => {
                self.i += 1;
                self.unary(depth + 1)
            }
            _ => self.power(depth),
        }
    }
    fn power(&mut self, depth: usize) -> Result<f64> {
        let base = self.atom(depth)?;
        if self.peek() == Some(b'^') {
            self.i += 1;
            let e = self.unary(depth + 1)?;
            return Ok(base.powf(e));
        }
        Ok(base)
    }
    fn atom(&mut self, depth: usize) -> Result<f64> {
        match self.peek() {
            Some(b'(') => {
                self.i += 1;
                let v = self.expr(depth + 1)?;
                if self.peek() != Some(b')') {
                    bail!("missing ')'");
                }
                self.i += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let st = self.i;
                while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.') {
                    self.i += 1;
                }
                // scientific notation
                if self.i < self.s.len() && (self.s[self.i] == b'e' || self.s[self.i] == b'E') {
                    let save = self.i;
                    self.i += 1;
                    if self.i < self.s.len() && (self.s[self.i] == b'-' || self.s[self.i] == b'+') {
                        self.i += 1;
                    }
                    if self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                        while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                            self.i += 1;
                        }
                    } else {
                        self.i = save;
                    }
                }
                let t = std::str::from_utf8(&self.s[st..self.i])?;
                t.parse::<f64>().map_err(|_| anyhow!("bad number '{t}'"))
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let st = self.i;
                while self.i < self.s.len() && self.s[self.i].is_ascii_alphanumeric() {
                    self.i += 1;
                }
                let name = std::str::from_utf8(&self.s[st..self.i])?.to_ascii_lowercase();
                if self.peek() == Some(b'(') {
                    self.i += 1;
                    let mut args = vec![self.expr(depth + 1)?];
                    while self.peek() == Some(b';') {
                        self.i += 1;
                        args.push(self.expr(depth + 1)?);
                    }
                    if self.peek() != Some(b')') {
                        bail!("missing ')' after {name}(");
                    }
                    self.i += 1;
                    let x = args[0];
                    return Ok(match name.as_str() {
                        "sqrt" => {
                            if x < 0.0 {
                                bail!("sqrt of negative number");
                            }
                            x.sqrt()
                        }
                        "sin" => x.sin(),
                        "cos" => x.cos(),
                        "tan" => x.tan(),
                        "asin" => x.asin(),
                        "acos" => x.acos(),
                        "atan" => x.atan(),
                        "log" | "log10" => x.log10(),
                        "ln" => x.ln(),
                        "log2" => x.log2(),
                        "abs" => x.abs(),
                        "exp" => x.exp(),
                        "round" => x.round(),
                        "floor" => x.floor(),
                        "ceil" => x.ceil(),
                        _ => bail!("unknown function '{name}'"),
                    });
                }
                match name.as_str() {
                    "pi" => Ok(std::f64::consts::PI),
                    "e" => Ok(std::f64::consts::E),
                    _ => bail!("unknown name '{name}'"),
                }
            }
            Some(c) => bail!("unexpected '{}'", c as char),
            None => bail!("unexpected end of expression"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn basics() {
        assert_eq!(eval("1+2*3").unwrap(), 7.0);
        assert_eq!(eval("(1+2)*3").unwrap(), 9.0);
        assert_eq!(eval("2^3^2").unwrap(), 512.0);
        assert_eq!(eval("-2^2").unwrap(), -4.0);
        assert_eq!(eval("10 % 4").unwrap(), 2.0);
        assert_eq!(eval("1,000 * 2").unwrap(), 2000.0);
        assert!((eval("sqrt(16) + sin(0) + ln(e)").unwrap() - 5.0).abs() < 1e-12);
        assert_eq!(eval("1.5e3").unwrap(), 1500.0);
        assert_eq!(fmt(eval("1/4").unwrap()), "0.25");
    }
    #[test]
    fn errors() {
        assert!(eval("1/0").is_err());
        assert!(eval("2+").is_err());
        assert!(eval("foo(1)").is_err());
        assert!(eval("((((1").is_err());
        assert!(eval(&"(".repeat(200)).is_err());
    }
}
