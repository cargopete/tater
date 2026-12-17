//! Typed IR for the native subset: `Int`, `Bool`, `Unit` and payload-free enums (machine states included).
//!
//! A `Func` is self-contained: traps and call sites are indexed per function, and other functions are
//! referred to only by index, so one function can be compiled on its own thread.

use crate::diag::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Bool,
    Unit,
    /// Index into `Program::enums`. The value is the variant's position.
    Enum(usize),
    /// Type of `todo()` and of a self tail call: control does not come back.
    Never,
}

/// Why a function stays on the interpreter.
#[derive(Clone, Debug)]
pub struct Unsupported {
    pub span: Span,
    pub why: String,
}

#[derive(Debug)]
pub struct Program {
    /// Variant names by enum, in declaration order.
    pub enums: Vec<Vec<String>>,
    /// One entry per `fn` item, in source order.
    pub funcs: Vec<(String, Result<Func, Unsupported>)>,
}

pub type LocalId = usize;
pub type TrapId = usize;
pub type SiteId = usize;

#[derive(Clone, Debug)]
pub struct Func {
    /// Locals `0..params` are the parameters.
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    pub n_locals: usize,
    pub requires: Vec<(Expr, TrapId)>,
    pub ensures: Vec<(Expr, TrapId)>,
    /// `result` in `ensures`.
    pub result: LocalId,
    pub body: Expr,
    pub traps: Vec<Trap>,
    /// Spans of the calls this function makes; a failed contract points at one of them.
    pub sites: Vec<Span>,
    /// Functions called, by index into `Program::funcs`, each with its first call.
    pub callees: Vec<(usize, SiteId)>,
    /// Whether the body tail-calls itself, which compiles to a jump.
    pub loops: bool,
}

#[derive(Clone, Debug)]
pub struct Trap {
    pub code: &'static str,
    pub span: Span,
    pub msg: String,
    pub kind: TrapKind,
}

impl Trap {
    /// Every function checks its depth, so this is always trap 0.
    pub fn too_deep(span: Span) -> Trap {
        Trap { code: "E0406", span, msg: crate::interp::too_deep(), kind: TrapKind::TooDeep }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    Plain,
    /// Reported at the call site.
    TooDeep,
    /// Reported with the argument values, and for `ensures` the result.
    Requires,
    Ensures,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arith {
    Add,
    Sub,
    Mul,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub ty: Ty,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Const(i64),
    Local(LocalId),
    Not(Box<Expr>),
    Neg(Box<Expr>, TrapId),
    Arith(Arith, Box<Expr>, Box<Expr>, TrapId),
    /// `/`, or `%` when `rem`.
    Div {
        rem: bool,
        l: Box<Expr>,
        r: Box<Expr>,
        zero: TrapId,
        overflow: TrapId,
    },
    Cmp(Cmp, Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    /// Arms by variant index. Exhaustive when there is no default, so codegen needs no trap.
    Match {
        scrut: Box<Expr>,
        arms: Vec<(i64, Expr)>,
        default: Option<Box<Expr>>,
    },
    Block(Vec<Stmt>, Box<Expr>),
    Call {
        func: usize,
        args: Vec<Expr>,
        site: SiteId,
    },
    /// A self call in tail position.
    Loop {
        args: Vec<Expr>,
        site: SiteId,
    },
    Assert(Box<Expr>, TrapId),
    Trap(TrapId),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let(LocalId, Expr),
    Expr(Expr),
}
