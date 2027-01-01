//! Le moteur des plugins sans code : `view.json` décrit des pages et des
//! panneaux (données à lire, état, actions, composants) et de petites
//! expressions `{{ … }}`. Le même que `plugin-engine.ts` du client Angular ; les
//! deux passent les mêmes cas (`tests/plugin-engine.json`).
//!
//! Rien ici ne boucle sans fin ni n'atteint quoi que ce soit : une expression
//! lit les valeurs qu'on lui donne et en rend une, `for` parcourt une liste
//! finie, et tout est borné.

use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Map, Value};

const EXPRESSION: usize = 500;
const NESTING: usize = 40;
/// Valeurs produites par un affichage, au plus.
const PRODUCED: usize = 50_000;
/// Requêtes d'une source répétée (`for`), au plus.
const REPEATED: usize = 20;

// ── Expressions ─────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Num(f64),
    Str(String),
    Name(String),
    Op(&'static str),
}

const OPS: [&str; 24] = [
    "??", "||", "&&", "==", "!=", "<=", ">=", "<", ">", "+", "-", "*", "/", "%", "!", "?", ":", "(", ")", "[", "]", ".", ",", "=",
];

fn tokens(s: &str) -> Result<Vec<Token>, String> {
    if s.len() > EXPRESSION {
        return Err("expression too long".into());
    }
    let c: Vec<char> = s.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    while i < c.len() {
        let x = c[i];
        if x.is_whitespace() {
            i += 1;
        } else if x.is_ascii_digit() {
            let start = i;
            while i < c.len() && (c[i].is_ascii_digit() || (c[i] == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit))) {
                i += 1;
            }
            let t: String = c[start..i].iter().collect();
            out.push(Token::Num(t.parse().map_err(|_| format!("number {t}"))?));
        } else if x == '\'' || x == '"' {
            let start = i + 1;
            i = start;
            while i < c.len() && c[i] != x {
                i += 1;
            }
            if i == c.len() {
                return Err("text not closed".into());
            }
            out.push(Token::Str(c[start..i].iter().collect()));
            i += 1;
        } else if x.is_ascii_alphabetic() || x == '_' {
            let start = i;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Token::Name(c[start..i].iter().collect()));
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            let one = x.to_string();
            let op = OPS.iter().find(|o| **o == two).or_else(|| OPS.iter().find(|o| **o == one)).filter(|o| **o != "=");
            let Some(op) = op else { return Err(format!("unexpected {x}")) };
            out.push(Token::Op(op));
            i += op.len();
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
enum Expr {
    Lit(Value),
    Name(String),
    At(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Two(&'static str, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

/// Fonctions : nom, arguments au moins et au plus.
const FUNCTIONS: [(&str, usize, usize); 36] = [
    ("len", 1, 1),
    ("round", 1, 2),
    ("floor", 1, 1),
    ("ceil", 1, 1),
    ("abs", 1, 1),
    ("number", 1, 1),
    ("text", 1, 1),
    ("min", 1, 2),
    ("max", 1, 2),
    ("sum", 1, 2),
    ("avg", 1, 2),
    ("first", 1, 1),
    ("last", 1, 1),
    ("slice", 2, 3),
    ("sort", 2, 3),
    ("reverse", 1, 1),
    ("where", 3, 3),
    ("find", 3, 3),
    ("pluck", 2, 2),
    ("join", 2, 2),
    ("contains", 2, 2),
    ("lower", 1, 1),
    ("upper", 1, 1),
    ("trim", 1, 1),
    ("add", 2, 2),
    ("remove", 2, 2),
    ("date", 1, 1),
    ("time", 1, 1),
    ("datetime", 1, 1),
    ("temp", 1, 1),
    ("minutes", 1, 1),
    ("ago", 1, 1),
    ("now", 0, 0),
    ("fixed", 2, 2),
    ("list", 0, 20),
    ("with", 3, 3),
];

struct Parser {
    t: Vec<Token>,
    i: usize,
    depth: usize,
}

/// Du moins au plus prioritaire.
const LEVELS: [&[&str]; 7] = [&["??"], &["||"], &["&&"], &["==", "!="], &["<", "<=", ">", ">="], &["+", "-"], &["*", "/", "%"]];

impl Parser {
    fn op(&mut self, list: &[&'static str]) -> Option<&'static str> {
        match self.t.get(self.i) {
            Some(Token::Op(o)) if list.contains(o) => {
                self.i += 1;
                Some(o)
            }
            _ => None,
        }
    }

    fn need(&mut self, o: &'static str) -> Result<(), String> {
        self.op(&[o]).map(|_| ()).ok_or_else(|| format!("{o} expected"))
    }

    fn whole(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > NESTING {
            return Err("too deep".into());
        }
        let c = self.level(0)?;
        let r = if self.op(&["?"]).is_some() {
            let a = self.whole()?;
            self.need(":")?;
            Expr::If(Box::new(c), Box::new(a), Box::new(self.whole()?))
        } else {
            c
        };
        self.depth -= 1;
        Ok(r)
    }

    fn level(&mut self, n: usize) -> Result<Expr, String> {
        let Some(ops) = LEVELS.get(n) else { return self.unary() };
        let mut a = self.level(n + 1)?;
        while let Some(o) = self.op(ops) {
            a = Expr::Two(o, Box::new(a), Box::new(self.level(n + 1)?));
        }
        Ok(a)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > NESTING {
            return Err("too deep".into());
        }
        let r = match self.op(&["!", "-"]) {
            Some("!") => Expr::Not(Box::new(self.unary()?)),
            Some(_) => Expr::Neg(Box::new(self.unary()?)),
            None => self.postfix()?,
        };
        self.depth -= 1;
        Ok(r)
    }

    fn postfix(&mut self) -> Result<Expr, String> {
        let mut e = match self.t.get(self.i).cloned() {
            Some(Token::Num(n)) => {
                self.i += 1;
                Expr::Lit(num(n))
            }
            Some(Token::Str(s)) => {
                self.i += 1;
                Expr::Lit(json!(s))
            }
            Some(Token::Name(n)) => {
                self.i += 1;
                if self.op(&["("]).is_some() {
                    let mut args = Vec::new();
                    if self.op(&[")"]).is_none() {
                        loop {
                            args.push(self.whole()?);
                            if self.op(&[","]).is_none() {
                                break;
                            }
                        }
                        self.need(")")?;
                    }
                    let Some((_, least, most)) = FUNCTIONS.iter().find(|f| f.0 == n) else { return Err(format!("unknown function {n}")) };
                    if args.len() < *least || args.len() > *most {
                        return Err(format!("{n}: wrong number of arguments"));
                    }
                    Expr::Call(n, args)
                } else {
                    match n.as_str() {
                        "true" => Expr::Lit(json!(true)),
                        "false" => Expr::Lit(json!(false)),
                        "null" => Expr::Lit(Value::Null),
                        _ => Expr::Name(n),
                    }
                }
            }
            Some(Token::Op("(")) => {
                self.i += 1;
                let e = self.whole()?;
                self.need(")")?;
                e
            }
            Some(Token::Op(o)) => return Err(format!("unexpected {o}")),
            None => return Err("unexpected end".into()),
        };
        loop {
            if self.op(&["."]).is_some() {
                let Some(Token::Name(n)) = self.t.get(self.i).cloned() else { return Err("name expected after .".into()) };
                self.i += 1;
                e = Expr::At(Box::new(e), Box::new(Expr::Lit(json!(n))));
            } else if self.op(&["["]).is_some() {
                let k = self.whole()?;
                self.need("]")?;
                e = Expr::At(Box::new(e), Box::new(k));
            } else {
                return Ok(e);
            }
        }
    }
}

fn parse(s: &str) -> Result<Expr, String> {
    let mut p = Parser { t: tokens(s)?, i: 0, depth: 0 };
    let e = p.whole()?;
    if p.i < p.t.len() {
        return Err("unexpected text after the expression".into());
    }
    Ok(e)
}

/// Un nombre entier reste entier (`7`, pas `7.0`) ; ni infini ni NaN.
fn num(f: f64) -> Value {
    if !f.is_finite() {
        Value::Null
    } else if f.fract() == 0.0 && f.abs() < 9e15 {
        json!(f as i64)
    } else {
        json!(f)
    }
}

pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) => true,
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(_) | Value::Object(_), _) => false,
        _ => a == b,
    }
}

/// Ce qui dépend de l'appareil : langue, unité, heure.
pub trait Local {
    /// Un nombre écrit pour être lu (« 3,5 »), deux décimales au plus.
    fn number(&self, f: f64) -> String;
    fn fixed(&self, f: f64, digits: usize) -> String;
    fn temp(&self, celsius: f64) -> String;
    fn date(&self, iso: &str) -> Option<String>;
    fn time(&self, iso: &str) -> Option<String>;
    /// Millisecondes depuis 1970, d'une date ISO ou de maintenant.
    fn millis(&self, iso: Option<&str>) -> Option<i64>;
    fn iso(&self, millis: i64) -> String;
}

pub struct Scope<'a> {
    pub vars: Map<String, Value>,
    pub local: &'a dyn Local,
    /// Les nombres s'écrivent comme l'utilisateur les lit ; faux dans une requête.
    pub display: bool,
    /// Traductions des textes du plugin.
    pub strings: Option<&'a HashMap<String, String>>,
}

impl Scope<'_> {
    fn text(&self, v: &Value) -> String {
        match v {
            Value::Null | Value::Array(_) | Value::Object(_) => String::new(),
            Value::String(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => match n.as_f64() {
                Some(f) if self.display => self.local.number(f),
                Some(f) => num(f).to_string(),
                None => String::new(),
            },
        }
    }

    fn eval(&self, e: &Expr) -> Value {
        match e {
            Expr::Lit(v) => v.clone(),
            Expr::Name(n) => self.vars.get(n).cloned().unwrap_or(Value::Null),
            Expr::At(a, k) => {
                // Le chemin entier sans recopier les listes traversées
                if let Some(v) = self.path(a) {
                    return self.at(v, k);
                }
                let v = self.eval(a);
                self.at(&v, k)
            }
            Expr::Not(a) => json!(!truthy(&self.eval(a))),
            Expr::Neg(a) => self.eval(a).as_f64().map_or(Value::Null, |f| num(-f)),
            Expr::If(c, a, b) => {
                if truthy(&self.eval(c)) {
                    self.eval(a)
                } else {
                    self.eval(b)
                }
            }
            Expr::Two(o, a, b) => self.two(o, a, b),
            Expr::Call(f, args) => {
                let a: Vec<Value> = args.iter().map(|x| self.eval(x)).collect();
                self.call(f, &a)
            }
        }
    }

    fn path(&self, e: &Expr) -> Option<&Value> {
        match e {
            Expr::Name(n) => self.vars.get(n),
            Expr::At(a, k) => match &**k {
                Expr::Lit(Value::String(s)) => self.path(a)?.get(s.as_str()),
                _ => None,
            },
            _ => None,
        }
    }

    fn at(&self, v: &Value, k: &Expr) -> Value {
        let got = match (v, self.eval(k)) {
            (Value::Object(o), Value::String(s)) => o.get(&s).cloned(),
            (Value::Object(o), n @ Value::Number(_)) => o.get(&n.to_string()).cloned(),
            (Value::Array(l), Value::Number(n)) => n.as_f64().filter(|f| *f >= 0.0 && f.fract() == 0.0).and_then(|f| l.get(f as usize).cloned()),
            _ => None,
        };
        got.unwrap_or(Value::Null)
    }

    fn two(&self, o: &str, a: &Expr, b: &Expr) -> Value {
        let x = self.eval(a);
        match o {
            "??" => return if x.is_null() { self.eval(b) } else { x },
            "||" => return json!(truthy(&x) || truthy(&self.eval(b))),
            "&&" => return json!(truthy(&x) && truthy(&self.eval(b))),
            _ => {}
        }
        let y = self.eval(b);
        match o {
            "==" => json!(same(&x, &y)),
            "!=" => json!(!same(&x, &y)),
            "<" | "<=" | ">" | ">=" => {
                let c = match (&x, &y) {
                    (Value::Number(_), Value::Number(_)) => x.as_f64().partial_cmp(&y.as_f64()),
                    (Value::String(p), Value::String(q)) => Some(p.cmp(q)),
                    _ => None,
                };
                json!(c.is_some_and(|c| match o {
                    "<" => c.is_lt(),
                    "<=" => c.is_le(),
                    ">" => c.is_gt(),
                    _ => c.is_ge(),
                }))
            }
            "+" if x.is_string() || y.is_string() => json!(format!("{}{}", self.text(&x), self.text(&y))),
            _ => match (x.as_f64(), y.as_f64()) {
                (Some(p), Some(q)) => num(match o {
                    "+" => p + q,
                    "-" => p - q,
                    "*" => p * q,
                    "/" => p / q,
                    _ => p % q,
                }),
                _ => Value::Null,
            },
        }
    }

    fn call(&self, f: &str, a: &[Value]) -> Value {
        let empty = Vec::new();
        let list = || a[0].as_array().unwrap_or(&empty);
        let key = |i: usize| a.get(i).and_then(Value::as_str);
        let of = |v: &Value, k: Option<&str>| match k {
            Some(k) => v.get(k).cloned().unwrap_or(Value::Null),
            None => v.clone(),
        };
        let numbers = || list().iter().filter_map(|v| of(v, key(1)).as_f64()).collect::<Vec<f64>>();
        let map = |g: &dyn Fn(f64) -> f64| a[0].as_f64().map_or(Value::Null, |x| num(g(x)));
        let string = |g: &dyn Fn(&str) -> String| a[0].as_str().map_or(Value::Null, |x| json!(g(x)));
        let when = |r: Option<String>| r.map_or(Value::Null, |x| json!(x));
        match f {
            "len" => match &a[0] {
                Value::Array(l) => json!(l.len()),
                Value::Object(o) => json!(o.len()),
                Value::String(s) => json!(s.chars().count()),
                _ => json!(0),
            },
            "round" => {
                let p = 10f64.powi(a.get(1).and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 6.0) as i32);
                map(&|x| (x * p + 0.5).floor() / p)
            }
            "floor" => map(&f64::floor),
            "ceil" => map(&f64::ceil),
            "abs" => map(&f64::abs),
            "number" => match &a[0] {
                Value::Number(_) => a[0].clone(),
                Value::Bool(b) => json!(*b as i64),
                Value::String(s) => {
                    let s = s.trim().replace(',', ".");
                    let plain = !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit() || b".-".contains(&c));
                    s.parse::<f64>().ok().filter(|_| plain).map_or(Value::Null, num)
                }
                _ => Value::Null,
            },
            "text" => json!(self.text(&a[0])),
            "fixed" => match (a[0].as_f64(), a[1].as_f64()) {
                (Some(x), Some(d)) => json!(self.local.fixed(x, d.clamp(0.0, 6.0) as usize)),
                _ => Value::Null,
            },
            "min" => numbers().into_iter().reduce(f64::min).map_or(Value::Null, num),
            "max" => numbers().into_iter().reduce(f64::max).map_or(Value::Null, num),
            "sum" => num(numbers().iter().sum()),
            "avg" => {
                let n = numbers();
                if n.is_empty() {
                    Value::Null
                } else {
                    num(n.iter().sum::<f64>() / n.len() as f64)
                }
            }
            "first" => list().first().cloned().unwrap_or(Value::Null),
            "last" => list().last().cloned().unwrap_or(Value::Null),
            "slice" => {
                let l = list();
                let at = |i: usize, or: usize| a.get(i).and_then(Value::as_f64).map_or(or, |x| if x < 0.0 { l.len().saturating_sub(-x as usize) } else { (x as usize).min(l.len()) });
                let (from, to) = (at(1, 0), at(2, l.len()));
                json!(if from < to { l[from..to].to_vec() } else { Vec::new() })
            }
            "sort" => {
                let mut l = list().clone();
                let down = key(2) == Some("desc");
                // Ce qui manque reste à la fin dans les deux sens
                l.sort_by(|p, q| {
                    let (p, q) = (of(p, key(1)), of(q, key(1)));
                    let c = match (&p, &q) {
                        (Value::Null, Value::Null) => std::cmp::Ordering::Equal,
                        (Value::Null, _) => return std::cmp::Ordering::Greater,
                        (_, Value::Null) => return std::cmp::Ordering::Less,
                        (Value::Number(_), Value::Number(_)) => p.as_f64().partial_cmp(&q.as_f64()).unwrap_or(std::cmp::Ordering::Equal),
                        _ => self.text(&p).to_lowercase().cmp(&self.text(&q).to_lowercase()),
                    };
                    if down {
                        c.reverse()
                    } else {
                        c
                    }
                });
                json!(l)
            }
            "reverse" => json!(list().iter().rev().cloned().collect::<Vec<_>>()),
            "where" => json!(list().iter().filter(|v| same(&of(v, key(1)), &a[2])).cloned().collect::<Vec<_>>()),
            "find" => list().iter().find(|v| same(&of(v, key(1)), &a[2])).cloned().unwrap_or(Value::Null),
            "pluck" => json!(list().iter().map(|v| of(v, key(1))).collect::<Vec<_>>()),
            "join" => json!(list().iter().map(|v| self.text(v)).collect::<Vec<_>>().join(key(1).unwrap_or_default())),
            "contains" => match &a[0] {
                Value::String(s) => json!(s.contains(&self.text(&a[1]))),
                _ => json!(list().iter().any(|v| same(v, &a[1]))),
            },
            "add" => {
                let mut l = list().clone();
                if !l.iter().any(|v| same(v, &a[1])) {
                    l.push(a[1].clone());
                }
                json!(l)
            }
            "remove" => json!(list().iter().filter(|v| !same(v, &a[1])).cloned().collect::<Vec<_>>()),
            "list" => json!(a),
            // Un objet avec une clé changée : une note par salle, par son identifiant
            "with" => {
                let mut o = a[0].as_object().cloned().unwrap_or_default();
                match &a[1] {
                    Value::String(k) => drop(o.insert(k.clone(), a[2].clone())),
                    k @ (Value::Number(_) | Value::Bool(_)) => drop(o.insert(k.to_string(), a[2].clone())),
                    _ => {}
                }
                Value::Object(o)
            }
            "lower" => string(&|s| s.to_lowercase()),
            "upper" => string(&|s| s.to_uppercase()),
            "trim" => string(&|s| s.trim().to_string()),
            "temp" => a[0].as_f64().map_or(json!("—"), |x| json!(self.local.temp(x))),
            "date" => when(key(0).and_then(|s| self.local.date(s))),
            "time" => when(key(0).and_then(|s| self.local.time(s))),
            "datetime" => when(key(0).and_then(|s| Some(format!("{} {}", self.local.date(s)?, self.local.time(s)?)))),
            // Minutes écoulées depuis une date ; date d'il y a tant d'heures. À la
            // minute : une source ne change pas de demande à chaque lecture.
            "minutes" => match (key(0).and_then(|s| self.local.millis(Some(s))), self.local.millis(None)) {
                (Some(t), Some(now)) => num(((now - t) as f64 / 60_000.0).floor()),
                _ => Value::Null,
            },
            "ago" => match (a[0].as_f64(), self.local.millis(None)) {
                (Some(h), Some(now)) => json!(self.local.iso((now - (h * 3_600_000.0) as i64).div_euclid(60_000) * 60_000)),
                _ => Value::Null,
            },
            "now" => self.local.millis(None).map_or(Value::Null, |t| json!(self.local.iso(t.div_euclid(60_000) * 60_000))),
            _ => Value::Null,
        }
    }
}

// ── Gabarits ────────────────────────────────────────────────────────────

/// Une valeur JSON avec ses `{{ … }}`, `if` et `for`, déjà lus.
#[derive(Clone, Debug)]
pub struct Template(Node);

#[derive(Clone, Debug)]
enum Node {
    Plain(Value),
    /// Traduit, puis lu : chaque langue a ses propres expressions.
    Text(String),
    List(Vec<Node>),
    Object { when: Option<Expr>, each: Option<(Expr, String)>, item: Option<Box<Node>>, keys: Vec<(String, Node)> },
}

enum Part {
    Text(String),
    Expr(Expr),
}

fn parts(s: &str) -> Result<Vec<Part>, String> {
    let (mut out, mut rest) = (Vec::new(), s);
    while let Some(i) = rest.find("{{") {
        if i > 0 {
            out.push(Part::Text(rest[..i].into()));
        }
        let end = rest[i..].find("}}").ok_or("{{ not closed")? + i;
        out.push(Part::Expr(parse(&rest[i + 2..end]).map_err(|e| format!("{{{{{}}}}}: {e}", &rest[i + 2..end]))?));
        rest = &rest[end + 2..];
    }
    if !rest.is_empty() {
        out.push(Part::Text(rest.into()));
    }
    Ok(out)
}

fn expression(o: &Map<String, Value>, k: &str) -> Result<Option<Expr>, String> {
    match o.get(k) {
        None => Ok(None),
        Some(Value::String(s)) => parse(s).map(Some).map_err(|e| format!("{k} « {s} » : {e}")),
        Some(Value::Bool(b)) => Ok(Some(Expr::Lit(json!(b)))),
        _ => Err(format!("{k}: an expression")),
    }
}

fn node(v: &Value, depth: usize) -> Result<Node, String> {
    if depth > NESTING {
        return Err("too deep".into());
    }
    Ok(match v {
        Value::String(s) if s.is_empty() => Node::Plain(v.clone()),
        Value::String(s) => {
            parts(s)?;
            Node::Text(s.clone())
        }
        Value::Array(a) => Node::List(a.iter().map(|x| node(x, depth + 1)).collect::<Result<_, _>>()?),
        Value::Object(o) => {
            let each = match expression(o, "for")? {
                Some(e) => {
                    let name = o.get("as").and_then(Value::as_str).unwrap_or("item").to_string();
                    if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') || name.as_bytes()[0].is_ascii_digit() {
                        return Err(format!("as « {name} » : a name"));
                    }
                    Some((e, name))
                }
                None => None,
            };
            let item = match (&each, o.get("item")) {
                (Some(_), Some(x)) => Some(Box::new(node(x, depth + 1)?)),
                _ => None,
            };
            let skip = |k: &str| k == "if" || (each.is_some() && (k == "for" || k == "as" || k == "item"));
            Node::Object {
                when: expression(o, "if")?,
                keys: o.iter().filter(|(k, _)| !skip(k)).map(|(k, x)| Ok((k.clone(), node(x, depth + 1)?))).collect::<Result<_, String>>()?,
                each,
                item,
            }
        }
        _ => Node::Plain(v.clone()),
    })
}

impl Template {
    pub fn new(v: &Value) -> Result<Self, String> {
        node(v, 0).map(Self)
    }

    pub fn fill(&self, scope: &mut Scope) -> Result<Value, String> {
        let mut left = PRODUCED;
        Ok(fill(&self.0, scope, &mut left)?.into_iter().next().unwrap_or(Value::Null))
    }
}

/// Aucune, une ou plusieurs valeurs (`if`, `for`).
fn fill(n: &Node, s: &mut Scope, left: &mut usize) -> Result<Vec<Value>, String> {
    *left = left.checked_sub(1).ok_or("too much to show")?;
    Ok(match n {
        Node::Plain(v) => vec![v.clone()],
        Node::Text(t) => vec![text(t, s, false)?],
        Node::List(l) => {
            let mut out = Vec::new();
            for x in l {
                out.extend(fill(x, s, left)?);
            }
            vec![Value::Array(out)]
        }
        Node::Object { when, each: Some((list, name)), item, keys } => {
            let Value::Array(list) = s.eval(list) else { return Ok(Vec::new()) };
            let (before, index) = (s.vars.remove(name), s.vars.remove("index"));
            let mut out = Vec::new();
            for (i, x) in list.into_iter().enumerate() {
                s.vars.insert(name.clone(), x);
                s.vars.insert("index".into(), json!(i));
                if when.as_ref().is_some_and(|w| !truthy(&s.eval(w))) {
                    *left = left.checked_sub(1).ok_or("too much to show")?;
                    continue;
                }
                match item {
                    Some(t) => out.extend(fill(t, s, left)?),
                    None => out.push(object(keys, s, left)?),
                }
            }
            for (k, v) in [(name.as_str(), before), ("index", index)] {
                match v {
                    Some(v) => s.vars.insert(k.into(), v),
                    None => s.vars.remove(k),
                };
            }
            out
        }
        Node::Object { when, keys, .. } => {
            if when.as_ref().is_some_and(|w| !truthy(&s.eval(w))) {
                return Ok(Vec::new());
            }
            vec![object(keys, s, left)?]
        }
    })
}

fn object(keys: &[(String, Node)], s: &mut Scope, left: &mut usize) -> Result<Value, String> {
    let mut o = Map::new();
    for (k, n) in keys {
        // Un `for` écrit seul (« rows ») est une liste entière
        let list = matches!(n, Node::Object { each: Some(_), .. });
        let mut v = fill(n, s, left)?;
        if list {
            o.insert(k.clone(), Value::Array(v));
        } else if let Some(v) = v.pop() {
            o.insert(k.clone(), v);
        }
    }
    Ok(Value::Object(o))
}

fn text(t: &str, s: &Scope, encode: bool) -> Result<Value, String> {
    let t = s.strings.and_then(|m| m.get(t)).map_or(t, String::as_str);
    let p = parts(t)?;
    if let ([Part::Expr(e)], false) = (&p[..], encode) {
        return Ok(s.eval(e));
    }
    let mut out = String::new();
    for x in &p {
        match x {
            Part::Text(t) => out.push_str(t),
            Part::Expr(e) if encode => {
                for c in s.text(&s.eval(e)).bytes() {
                    if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) {
                        out.push(c as char);
                    } else {
                        out.push_str(&format!("%{c:02X}"));
                    }
                }
            }
            Part::Expr(e) => out.push_str(&s.text(&s.eval(e))),
        }
    }
    Ok(json!(out))
}

// ── view.json ───────────────────────────────────────────────────────────

/// À qui parle une requête : l'API du serveur (avec les permissions du plugin),
/// ou les adresses de son propre plugin serveur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum From {
    Server,
    Plugin,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub from: From,
    pub method: &'static str,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Value,
}

#[derive(Clone, Debug)]
struct Ask {
    from: From,
    method: &'static str,
    path: String,
    query: Option<Template>,
    body: Option<Template>,
}

/// Une source de données de la page.
#[derive(Clone, Debug)]
pub struct Source {
    pub name: String,
    ask: Ask,
    pub optional: bool,
    when: Option<Expr>,
    each: Option<(Expr, String)>,
    /// Lue après les autres : elle se sert de leurs données.
    pub second: bool,
}

/// Ce qu'une source demande maintenant.
#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    Nothing,
    One(Request),
    /// Une réponse par élément (`for`).
    Each(Vec<Request>),
}

#[derive(Clone, Debug)]
pub enum Step {
    Set(Template),
    Send(SendStep),
    Toast { text: Template, tone: String },
    Notify { title: Template, text: Template },
    Navigate(Template),
    Confirm(Template),
    Reload,
    /// Vide les champs de la page.
    Clear,
}

#[derive(Clone, Debug)]
pub struct SendStep {
    ask: Ask,
    pub into: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Page {
    pub id: String,
    pub title: String,
    pub icon: String,
    /// « dashboard », « room » pour un panneau ; aucun pour une page.
    pub slot: Option<String>,
    /// Relue toutes les tant de secondes.
    pub refresh: Option<u64>,
    pub sources: Vec<Source>,
    pub state: Map<String, Value>,
    /// Ce que l'appareil garde de l'état.
    pub remember: Vec<String>,
    actions: BTreeMap<String, Vec<(Option<Expr>, Step)>>,
    show: Template,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub pages: Vec<Page>,
    pub strings: HashMap<String, HashMap<String, String>>,
}

fn field<'a>(o: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    o.get(k).and_then(Value::as_str)
}

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
}

fn known(o: &Map<String, Value>, keys: &[&str]) -> Result<(), String> {
    match o.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("unknown « {k} » (expected: {})", keys.join(", "))),
        None => Ok(()),
    }
}

fn ask(o: &Map<String, Value>, method: &'static str, key: &str) -> Result<Ask, String> {
    let path = field(o, key).ok_or_else(|| format!("{key}: a path"))?;
    parts(path)?;
    if !path.starts_with('/') {
        return Err(format!("{key}: a path starting with /"));
    }
    let template = |k: &str| o.get(k).map(Template::new).transpose().map_err(|e| format!("{k}: {e}"));
    Ok(Ask {
        from: match field(o, "from") {
            None | Some("server") => From::Server,
            Some("plugin") => From::Plugin,
            Some(x) => return Err(format!("from « {x} »: server or plugin")),
        },
        method,
        path: path.into(),
        query: template("query")?,
        body: template("body")?,
    })
}

impl Ask {
    fn request(&self, s: &mut Scope) -> Result<Request, String> {
        let query = match &self.query {
            Some(q) => match q.fill(s)? {
                Value::Object(o) => o.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), s.text(v))).collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let body = self.body.as_ref().map_or(Ok(Value::Null), |b| b.fill(s))?;
        let Value::String(path) = text(&self.path, s, true)? else { return Err("path".into()) };
        Ok(Request { from: self.from, method: self.method, path, query, body })
    }
}

impl Source {
    fn read(name: &str, v: &Value) -> Result<Self, String> {
        let o = v.as_object().ok_or("an object")?;
        known(o, &["get", "from", "query", "optional", "if", "for", "as"])?;
        let each = expression(o, "for")?.map(|e| (e, field(o, "as").unwrap_or("item").to_string()));
        // « data. » dans une expression : les autres sources d'abord
        let second = v.to_string().contains("data.");
        Ok(Source { name: name.into(), ask: ask(o, "GET", "get")?, optional: o.get("optional") == Some(&json!(true)), when: expression(o, "if")?, each, second })
    }

    pub fn wanted(&self, s: &mut Scope) -> Result<Wanted, String> {
        if self.when.as_ref().is_some_and(|w| !truthy(&s.eval(w))) {
            return Ok(Wanted::Nothing);
        }
        let Some((list, name)) = &self.each else { return self.ask.request(s).map(Wanted::One) };
        let Value::Array(list) = s.eval(list) else { return Ok(Wanted::Each(Vec::new())) };
        let before = s.vars.remove(name);
        let mut out = Vec::new();
        for x in list.into_iter().take(REPEATED) {
            s.vars.insert(name.clone(), x);
            out.push(self.ask.request(s)?);
        }
        match before {
            Some(v) => s.vars.insert(name.clone(), v),
            None => s.vars.remove(name),
        };
        Ok(Wanted::Each(out))
    }
}

impl SendStep {
    pub fn request(&self, s: &mut Scope) -> Result<Request, String> {
        self.ask.request(s)
    }
}

fn step(v: &Value) -> Result<(Option<Expr>, Step), String> {
    let o = v.as_object().ok_or("a step is an object")?;
    let template = |k: &str| Template::new(o.get(k).unwrap_or(&Value::Null)).map_err(|e| format!("{k}: {e}"));
    const VERBS: [&str; 11] = ["set", "post", "put", "patch", "delete", "toast", "notify", "navigate", "confirm", "reload", "clear"];
    let mut verbs = VERBS.iter().filter(|x| o.contains_key(**x));
    let (Some(verb), None) = (verbs.next(), verbs.next()) else { return Err(format!("one of {} per step", VERBS.join(", "))) };
    let send = |method| {
        known(o, &[verb, "from", "query", "body", "into", "if"])?;
        Ok::<Step, String>(Step::Send(SendStep { ask: ask(o, method, verb)?, into: field(o, "into").map(str::to_string) }))
    };
    let s = match *verb {
        "set" => {
            known(o, &["set", "if"])?;
            if !o["set"].is_object() {
                return Err("set: an object".into());
            }
            Step::Set(template("set")?)
        }
        "post" => send("POST")?,
        "put" => send("PUT")?,
        "patch" => send("PATCH")?,
        "delete" => send("DELETE")?,
        "toast" => {
            known(o, &["toast", "tone", "if"])?;
            Step::Toast { text: template("toast")?, tone: field(o, "tone").unwrap_or("neutral").into() }
        }
        "notify" => {
            known(o, &["notify", "text", "if"])?;
            Step::Notify { title: template("notify")?, text: template("text")? }
        }
        "navigate" => Step::Navigate(template("navigate")?),
        "confirm" => Step::Confirm(template("confirm")?),
        "reload" => Step::Reload,
        _ => Step::Clear,
    };
    Ok((expression(o, "if")?, s))
}

impl Page {
    fn read(v: &Value, panel: bool) -> Result<Self, String> {
        let o = v.as_object().ok_or("an object")?;
        let id = field(o, "id").unwrap_or_default().to_string();
        if !name_ok(&id) || id.bytes().any(|c| c.is_ascii_uppercase()) {
            return Err("id: lowercase letters, digits and -".into());
        }
        let at = |e: String| format!("{id}: {e}");
        known(o, &["id", "title", "icon", "slot", "refresh", "data", "state", "remember", "actions", "show"]).map_err(at)?;
        let title: String = field(o, "title").unwrap_or_default().chars().take(60).collect();
        if title.is_empty() {
            return Err(at("title: a text".into()));
        }
        let slot = match (panel, field(o, "slot")) {
            (false, _) => None,
            (true, Some(s @ ("dashboard" | "room"))) => Some(s.to_string()),
            _ => return Err(at("slot: dashboard or room".into())),
        };
        let map = |k: &str| match o.get(k) {
            None => Ok(Map::new()),
            Some(Value::Object(m)) => Ok(m.clone()),
            _ => Err(at(format!("{k}: an object"))),
        };
        let mut sources = Vec::new();
        for (name, v) in map("data")? {
            sources.push(Source::read(&name, &v).map_err(|e| at(format!("data.{name}: {e}")))?);
        }
        if sources.len() > 12 {
            return Err(at("data: 12 at most".into()));
        }
        let mut actions = BTreeMap::new();
        for (name, v) in map("actions")? {
            let list = match v {
                Value::Array(l) => l,
                v => vec![v],
            };
            let steps = list.iter().map(step).collect::<Result<Vec<_>, _>>().map_err(|e| at(format!("actions.{name}: {e}")))?;
            actions.insert(name, steps);
        }
        Ok(Page {
            title,
            icon: field(o, "icon").unwrap_or("box").into(),
            slot,
            refresh: o.get("refresh").and_then(Value::as_u64).map(|s| s.max(15)),
            sources,
            state: map("state")?,
            remember: o.get("remember").and_then(Value::as_array).map(|l| l.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            actions,
            show: Template::new(o.get("show").ok_or_else(|| at("show: the components".into()))?).map_err(|e| at(format!("show: {e}")))?,
            id,
        })
    }

    pub fn steps(&self, action: &str) -> Vec<(bool, Step)> {
        self.actions.get(action).map(|l| l.iter().map(|(w, s)| (w.is_some(), s.clone())).collect()).unwrap_or_default()
    }

    /// L'étape `i` de `action` a lieu (son `if`).
    pub fn happens(&self, action: &str, i: usize, s: &Scope) -> bool {
        self.actions.get(action).and_then(|l| l.get(i)).is_some_and(|(w, _)| w.as_ref().is_none_or(|w| truthy(&s.eval(w))))
    }

    /// Les composants à montrer, encore à vérifier (`components::check`).
    pub fn show(&self, s: &mut Scope) -> Result<Value, String> {
        self.show.fill(s)
    }
}

/// Lit et vérifie tout `view.json` : une erreur se voit à l'installation.
pub fn read(json: &str) -> Result<Plan, String> {
    if json.len() > 512 * 1024 {
        return Err("view.json: 512 KB at most".into());
    }
    let v: Value = serde_json::from_str(json).map_err(|e| format!("view.json: {e}"))?;
    let o = v.as_object().ok_or("view.json: an object")?;
    known(o, &["format", "strings", "pages", "panels"])?;
    if o.get("format") != Some(&json!(1)) {
        return Err("view.json: format 1 expected (a more recent client may be needed)".into());
    }
    let list = |k: &str| o.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut pages = Vec::new();
    for (k, panel) in [("pages", false), ("panels", true)] {
        let l = list(k);
        if l.len() > 5 {
            return Err(format!("{k}: 5 at most"));
        }
        for p in &l {
            pages.push(Page::read(p, panel).map_err(|e| format!("{k}: {e}"))?);
        }
    }
    if pages.is_empty() {
        return Err("view.json: no page and no panel".into());
    }
    let strings: HashMap<String, HashMap<String, String>> = match o.get("strings") {
        Some(s) => serde_json::from_value(s.clone()).map_err(|_| "strings: { language: { text: translation } }")?,
        None => HashMap::new(),
    };
    for t in strings.values().flat_map(HashMap::values) {
        parts(t).map_err(|e| format!("strings: {e}"))?;
    }
    Ok(Plan { pages, strings })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 30 décembre 2026, 12 h UTC, français, Celsius.
    struct Fixed;
    impl Local for Fixed {
        fn number(&self, f: f64) -> String {
            let s = format!("{f:.2}");
            s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
        }
        fn fixed(&self, f: f64, digits: usize) -> String {
            format!("{f:.digits$}").replace('.', ",")
        }
        fn temp(&self, c: f64) -> String {
            format!("{} °C", self.fixed(c, 1))
        }
        fn date(&self, iso: &str) -> Option<String> {
            Some(format!("{}/{}", iso.get(8..10)?, iso.get(5..7)?))
        }
        fn time(&self, iso: &str) -> Option<String> {
            iso.get(11..16).map(str::to_string)
        }
        fn millis(&self, iso: Option<&str>) -> Option<i64> {
            match iso {
                None => Some(1_798_632_000_000),
                Some(s) => chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp_millis()),
            }
        }
        fn iso(&self, millis: i64) -> String {
            chrono::DateTime::from_timestamp_millis(millis).unwrap().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        }
    }

    #[test]
    fn shared_cases() {
        let all: Value = serde_json::from_str(include_str!("../../tests/plugin-engine.json")).unwrap();
        let vars = all["vars"].as_object().unwrap();
        for c in all["fill"].as_array().unwrap() {
            let mut s = Scope { vars: vars.clone(), local: &Fixed, display: c["display"] != json!(false), strings: None };
            let got = Template::new(&c["template"]).and_then(|t| t.fill(&mut s));
            assert_eq!(got.as_ref().ok(), Some(&c["gives"]), "{} : {got:?}", c["template"]);
            assert_eq!(&s.vars, vars, "{}", c["template"]);
        }
        for c in all["refused"].as_array().unwrap() {
            assert!(Template::new(c).is_err(), "{c}");
        }
        for c in all["plans"].as_array().unwrap() {
            let r = read(&c["view"].to_string());
            assert_eq!(r.is_ok(), c["ok"] == json!(true), "{} : {:?}", c["why"], r.err());
        }
        for c in all["requests"].as_array().unwrap() {
            let mut s = Scope { vars: vars.clone(), local: &Fixed, display: false, strings: None };
            let w = Source::read("x", &c["source"]).unwrap().wanted(&mut s).unwrap();
            let line = |r: &Request| format!("{} {}?{}", r.method, r.path, r.query.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&"));
            let got = match &w {
                Wanted::Nothing => vec![],
                Wanted::One(r) => vec![line(r)],
                Wanted::Each(l) => l.iter().map(line).collect(),
            };
            assert_eq!(json!(got), c["gives"]);
        }
    }

    #[test]
    fn bounded() {
        let mut s = Scope { vars: json!({ "l": vec![0; 400] }).as_object().unwrap().clone(), local: &Fixed, display: true, strings: None };
        let t = json!([{ "for": "l", "as": "a", "item": { "x": { "for": "l", "as": "b", "item": "{{b}}" } } }]);
        assert!(Template::new(&t).unwrap().fill(&mut s).is_err());
        assert!(parse(&"(".repeat(200)).is_err());
        assert!(parse(&"!".repeat(200)).is_err());
    }
}
