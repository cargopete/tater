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

/// What a rule forbids or demands. Names carry their spans so fixes can point at them.
#[derive(Clone, Debug)]
pub enum RuleKind {
    /// `forbid effect E`
    Effect((String, Span)),
    /// `forbid call F [instead G]`: `F` is a fn or a host binding such as `net.post`.
    Call { callee: (String, Span), instead: Option<(String, Span)> },
    /// `forbid type T instead U`: in the signatures of the matching fns.
    Type { ty: (String, Span), instead: (String, Span) },
    /// `requires call A precedes B`: a call that leads to `B` must come after one that leads to `A`.
    Order { first: (String, Span), then: (String, Span) },
}

impl Rule {
    /// The rule as written, without its name and glob.
    pub fn text(&self) -> String {
        match &self.kind {
            RuleKind::Effect(e) => format!("forbid effect {}", e.0),
            RuleKind::Call { callee, instead: None } => format!("forbid call {}", callee.0),
            RuleKind::Call { callee, instead: Some(i) } => format!("forbid call {} instead {}", callee.0, i.0),
            RuleKind::Type { ty, instead } => format!("forbid type {} instead {}", ty.0, instead.0),
            RuleKind::Order { first, then } => format!("requires call {} precedes {}", first.0, then.0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub name: String,
    pub kind: RuleKind,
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
