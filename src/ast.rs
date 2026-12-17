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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SKind {
    /// No substates.
    Simple,
    /// Exactly one substate is active at a time.
    Compound,
    /// Every substate (a region) is active at once.
    Parallel,
}

/// A state of a statechart, with its substates.
#[derive(Clone, Debug)]
pub struct SState {
    pub name: String,
    pub span: Span,
    /// The whole declaration, from `state` to its last token; the whole lines when it has them to itself.
    pub decl: Span,
    /// Where the body's `{` ends, or the end of the name when there is none.
    pub open: usize,
    pub kind: SKind,
    /// The substate a compound state starts in, with the span of the whole `initial` line.
    pub initial: Option<(String, Span)>,
    pub is_final: bool,
    pub children: Vec<SState>,
}

/// `on event: From -> To when guard`. Guards are opaque names; the checker takes them as possibly true.
#[derive(Clone, Debug)]
pub struct STrans {
    pub event: String,
    pub from: (String, Span),
    pub to: (String, Span),
    pub guard: Option<String>,
    pub span: Span,
    /// The whole line when the transition has it to itself, for taking it out.
    pub line: Span,
}

/// A hierarchical machine: nested and parallel states. Its states are named once, chart-wide.
#[derive(Clone, Debug)]
pub struct Statechart {
    pub name: String,
    pub name_span: Span,
    /// Where the body's `{` ends.
    pub open: usize,
    pub initial: Option<(String, Span)>,
    pub states: Vec<SState>,
    pub trans: Vec<STrans>,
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
pub struct Test {
    pub name: String,
    pub body: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Item {
    Type(TypeDecl),
    Fn(FnDecl),
    Machine(Machine),
    Statechart(Statechart),
    Rule(Rule),
    Test(Test),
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
