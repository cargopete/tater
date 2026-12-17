//! AST with byte spans.

use crate::diag::Span;

#[derive(Clone, Debug)]
pub struct TypeExpr {
    pub name: String,
    pub args: Vec<TypeExpr>,
    pub span: Span,
}

impl std::fmt::Display for TypeExpr {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.name)?;
        if !self.args.is_empty() {
            let a: Vec<String> = self.args.iter().map(|t| t.to_string()).collect();
            write!(f, "<{}>", a.join(", "))?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<TypeExpr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeBody {
    Record(Vec<Param>),
    Sum(Vec<Variant>),
}

#[derive(Clone, Debug)]
pub struct TypeDecl {
    pub name: String,
    pub name_span: Span,
    pub body: TypeBody,
    pub doc: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Uses {
    pub effects: Vec<(String, Span)>,
    /// span of `uses {...}`
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    /// Declared with `tool`: an `fn` that is also exported across the JSON boundary.
    pub tool: bool,
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub ret: TypeExpr,
    pub uses: Option<Uses>,
    pub requires: Vec<Expr>,
    pub ensures: Vec<Expr>,
    pub body: Expr,
    pub doc: Vec<String>,
}

impl FnDecl {
    pub fn declared_effects(&self) -> Vec<String> {
        self.uses.as_ref().map(|u| u.effects.iter().map(|e| e.0.clone()).collect()).unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub struct Trans {
    pub event: String,
    pub from: (String, Span),
    pub to: (String, Span),
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Never {
    pub from: (String, Span),
    pub to: (String, Span),
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Machine {
    pub name: String,
    pub name_span: Span,
    pub states: Vec<(String, Span)>,
    pub initial: (String, Span),
    pub finals: Vec<(String, Span)>,
    pub trans: Vec<Trans>,
    pub nevers: Vec<Never>,
    pub doc: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub name: String,
    pub effect: (String, Span),
    pub glob: String,
    pub span: Span,
    pub doc: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct EffectDecl {
    pub name: String,
    pub name_span: Span,
    pub span: Span,
    pub doc: Vec<String>,
}

/// One `extern_fn = replacement` of a test's `using` clause.
#[derive(Clone, Debug)]
pub struct Swap {
    pub target: (String, Span),
    pub with: (String, Span),
}

#[derive(Clone, Debug)]
pub struct Using {
    pub swaps: Vec<Swap>,
    /// span of `using {...}`
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Test {
    pub name: String,
    pub using: Option<Using>,
    pub body: Expr,
    pub span: Span,
}

/// One `(input, expected)` of an `eval`.
#[derive(Clone, Debug)]
pub struct EvalCase {
    pub input: Expr,
    pub expected: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum EvalValue {
    Cases(Vec<EvalCase>, Span),
    Expr(Expr),
}

/// `key: value` in an `eval`, with the comma that follows it.
#[derive(Clone, Debug)]
pub struct EvalEntry {
    pub key: String,
    pub key_span: Span,
    pub value: EvalValue,
    pub span: Span,
}

/// `eval "name" { run: f, cases: [(input, expected), ...], pass: 90 }`: scores `f` over the cases. The parser takes
/// any entries, so that it and the grammar agree; the checker holds them to `run`, `cases` and `pass`, once each.
#[derive(Clone, Debug)]
pub struct Eval {
    pub name: String,
    pub name_span: Span,
    pub entries: Vec<EvalEntry>,
    pub span: Span,
    pub doc: Vec<String>,
}

impl Eval {
    fn entry(&self, key: &str) -> Option<&EvalValue> {
        self.entries.iter().find(|e| e.key == key).map(|e| &e.value)
    }
    /// The function to score, if `run` is a name.
    pub fn run(&self) -> Option<(&str, Span)> {
        match self.entry("run") {
            Some(EvalValue::Expr(Expr { kind: ExprKind::Var(n), span })) => Some((n, *span)),
            _ => None,
        }
    }
    pub fn cases(&self) -> Option<(&[EvalCase], Span)> {
        match self.entry("cases") {
            Some(EvalValue::Cases(c, s)) => Some((c, *s)),
            _ => None,
        }
    }
    pub fn pass(&self) -> Option<&Expr> {
        match self.entry("pass") {
            Some(EvalValue::Expr(e)) => Some(e),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Item {
    Type(TypeDecl),
    Fn(FnDecl),
    /// An `extern fn`. Its `body` is an empty placeholder where the declaration ends.
    Extern(FnDecl),
    Effect(EffectDecl),
    Machine(Machine),
    Rule(Rule),
    Test(Test),
    Eval(Eval),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn as_str(self) -> &'static str {
        use BinOp::*;
        match self {
            Add => "+",
            Sub => "-",
            Mul => "*",
            Div => "/",
            Eq => "==",
            Ne => "!=",
            Lt => "<",
            Le => "<=",
            Gt => ">",
            Ge => ">=",
            And => "&&",
            Or => "||",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Pattern {
    Wild(Span),
    Ctor(String, Vec<String>, Span),
}

impl Pattern {
    pub fn span(&self) -> Span {
        match self {
            Pattern::Wild(s) | Pattern::Ctor(_, _, s) => *s,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: Pattern,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let(String, Option<TypeExpr>, Expr, Span),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i64),
    Str(String),
    Bool(bool),
    Unit,
    Var(String),
    Upper(String),
    Record(String, Vec<(String, Expr)>),
    Field(Box<Expr>, String),
    Call(Box<Expr>, Vec<Expr>),
    Try(Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Match(Box<Expr>, Vec<Arm>),
    Block(Vec<Stmt>, Box<Expr>),
    List(Vec<Expr>),
}
