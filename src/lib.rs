use std::cmp::max;
use std::error::Error;
use std::sync::Arc;
use std::collections::HashMap;
use std::cmp::Ordering;
use std::fmt::{
    Display, Formatter,
    Result as FmtResult,
};
use rug::float::Constant;
use rug::{ Assign, Float };
use rug::ops::{ Pow, NegAssign };
use phf::phf_map;
use phf::Map;

type Bytes = Arc<[u8]>;

#[derive(Debug, Clone)]
enum Marker {
    Init,
    Oper,
    Fact,
    Const,
    Number,
    Negate,
    LParen,
    Bifn(Bytes),
    RParen,
    Comma,
    Cond,
    Char,
    Func,
    Var,
    Sci,
}

#[derive(Clone)]
enum State {
    Initial,
    Operator,
    Operand,
    Custom,
}

#[derive(Clone)]
enum Negate {
    Init,
    Record,
    Read,
}

#[derive(Debug, PartialEq, Clone)]
pub enum Flow {
    Finish,
    Value(Float),
    Verify((&'static str, Bytes)),
    Info(String),
    Break,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Lt, // <
    Le, // <=
    Eq, // ==
    Ne, // !=
    Ge, // >=
    Gt, // >
}

#[derive(Debug, PartialEq, Clone)]
pub enum VarEntry {
    Value(Float),
    Expr(Bytes),
    Unset,
}

#[derive(Clone)]
enum CustomItem {
    Var(CustomVar),
    Cond(Option<Branch>),
    Bifn(BuiltinFn),
    Func(CustomFn),
}

#[derive(Clone)]
enum BuiltinFn {
    Expr(ExprSpec),
    Sum(SumSpec),
}

#[derive(Clone)]
enum ScopeTask {
    Cond(Bytes),
    Func((Bytes, Arc<ArgBind>)),
    Bifn(BuiltinFn),
    Var(Bytes),
}

#[derive(Clone)]
enum Mutability {
    Immutable,
    Mutable,
}

#[derive(Clone)]
enum ParsedExpr {
    Value(Float),
    Expr(Bytes),
}

#[derive(Clone, Debug)]
pub enum CalcError {
    /// Division by zero or modulo by zero.
    DivideByZero,
    /// An internal engine error that shouldn't normally be reached.
    UnknownError,
    /// A generic container for custom error strings.
    Custom(&'static str),
    /// Custom error with byte offset and message.
    CustomAt((usize, &'static str)),
    /// The character is not recognized as a valid operator or command.
    UnknownOperator,
    /// General syntax or structural error in the expression (e.g., unexpected token or missing operand).
    SyntaxError(usize),
    /// Unmatched or unbalanced parentheses (`(` or `)`) in the expression.
    UnmatchedParentheses(usize),
    /// The input value is outside the function's domain (e.g., `ln(-1)`).
    DomainError((usize, &'static str)),
    /// Custom function argument count mismatch with expected count and message.
    FuncArityMismatch((usize, usize)),
    /// The specified function name does not exist.
    UndefinedFunction((usize, usize)),
    /// The specified function name does not exist.
    UndefinedVariable((usize, usize)),
    /// Failed to parse a string literal into a valid floating-point number.
    InvalidNumber((usize, usize)),
    /// The character is not a recognized symbol.
    UndefinedSymbol(usize),
    /// Provided string is empty or contains only whitespace.
    EmptyExpression,
    /// Result is too large or too small for the current precision limits.
    BeyondAccuracy,
    /// An unexpected stack state occurred during evaluation.
    StackError,
}

impl Display for CalcError {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            CalcError::Custom(error) => write!(f, "{}", error),
            CalcError::UnknownError => write!(f, "Unknown Error"),
            CalcError::BeyondAccuracy => write!(f, "Beyond Accuracy"),
            CalcError::UnknownOperator => write!(f, "Unknown Operator"),
            CalcError::CustomAt((locat, error)) => write!(f, "{} Column {}", error, locat),
            CalcError::DomainError((locat, error)) => write!(f, "{} Column {}", error, locat),
            CalcError::SyntaxError(locat) => write!(f, "Syntax Error: Column {}", locat),
            CalcError::FuncArityMismatch((locat, num)) => write!(f, "Expects {} parameters Column {}", num, locat),
            CalcError::UnmatchedParentheses(number) => write!(f, "Unmatched Parentheses: {} unmatched", number),
            CalcError::UndefinedFunction((l, i)) => write!(f, "Undefined Function: Columns {}-{}", l, i),
            CalcError::UndefinedVariable((l, i)) => write!(f, "Undefined Variable: Columns {}-{}", l, i),
            CalcError::UndefinedSymbol(locat) => write!(f, "Undefined Symbol: Column {}", locat),
            CalcError::InvalidNumber((l, i)) => write!(f, "Invalid Number: Columns {}-{}", l, i),
            CalcError::EmptyExpression => write!(f, "Empty Expression"),
            CalcError::DivideByZero => write!(f, "Divide By Zero"),
            CalcError::StackError => write!(f, "Stack Error"),
        }
    }
}

// Standard Error trait implementation for CalcError.
impl Error for CalcError {}

/// Type alias for a single-parameter mathematical function.
type MathFn1 = fn(Float, &mut Float, &Context, usize) -> Result<Float, CalcError>;
static MATH1: Map<&'static [u8], MathFn1> = phf_map! {
    b"ai" => |v, _, ctx, _| v.ai().accuracy(ctx),
    b"li2" => |v, _, ctx, _| v.li2().accuracy(ctx),
    b"erf" => |v, _, ctx, _| v.erf().accuracy(ctx),
    b"erfc" => |v, _, ctx, _| v.erfc().accuracy(ctx),
    b"abs" => |v, _, ctx, _| v.abs().accuracy(ctx),
    b"ln" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Ln Requires Param > 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.ln().accuracy(ctx) },
    b"exp" => |v, _, ctx, _| v.exp().accuracy(ctx),
    b"exp2" => |v, _, ctx, _| v.exp2().accuracy(ctx),
    b"exp10" => |v, _, ctx, _| v.exp10().accuracy(ctx),
    b"trunc" => |v, _, ctx, _| v.trunc().accuracy(ctx),
    b"zeta" => |v, _, ctx, n| if v == 1.0 {
        let err = "Zeta Requires Param ≠ 1";
        Err(CalcError::DomainError((n, err)))
    } else { v.zeta().accuracy(ctx) },
    b"gamma" => |v, f, ctx, n| if v <= 0.0 && is_integer(&v, f) {
        let err = "Gamma Requires Param > 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.gamma().accuracy(ctx) },
    b"digamma" => |v, f, ctx, n| if v <= 0.0 && is_integer(&v, f) {
        let err = "DiGamma Requires Param > 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.digamma().accuracy(ctx) },
    b"eint" => |v, _, ctx, n| if v == 0.0 {
        let err = "Eint Requires Param ≠ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.eint().accuracy(ctx) },
    b"log2" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Log2 Requires Param > 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.log2().accuracy(ctx) },
    b"log10" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Log10 Requires Param > 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.log10().accuracy(ctx) },
    b"cos" => |v, _, ctx, _| v.cos().accuracy(ctx),
    b"sin" => |v, _, ctx, _| v.sin().accuracy(ctx),
    b"tan" => |v, _, ctx, _| v.tan().accuracy(ctx),
    b"sec" => |v, _, ctx, _| v.sec().accuracy(ctx),
    b"csc" => |v, _, ctx, n| if v == 0.0 {
        let err = "Csc Requires Param ≠ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.csc().accuracy(ctx) },
    b"cot" => |v, _, ctx, n| if v == 0.0 {
        let err = "Cot Requires Param ≠ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.cot().accuracy(ctx) },
    b"cosh" => |v, _, ctx, _| v.cosh().accuracy(ctx),
    b"sinh" => |v, _, ctx, _| v.sinh().accuracy(ctx),
    b"tanh" => |v, _, ctx, _| v.tanh().accuracy(ctx),
    b"ceil" => |v, _, ctx, _| v.ceil().accuracy(ctx),
    b"signum" => |v, _, ctx, _| v.signum().accuracy(ctx),
    b"floor" => |v, _, ctx, _| v.floor().accuracy(ctx),
    b"fract" => |v, _, ctx, _| v.fract().accuracy(ctx),
    b"ln_gamma" => |v, _, ctx, n| if v <= 0.0 {
        let err = "LnGamma Requires Param > 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.ln_gamma().accuracy(ctx) },
    b"j0" => |v, _, ctx, _| v.j0().accuracy(ctx),
    b"j1" => |v, _, ctx, _| v.j1().accuracy(ctx),
    b"y0" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Y0 Requires Param > 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.y0().accuracy(ctx) },
    b"y1" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Y1 Requires Param > 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.y1().accuracy(ctx) },
    b"square" => |v, _, ctx, _| v.square().accuracy(ctx),
    b"recip" => |v, _, ctx, n| if v == 0.0 {
        let err = "Recip Requires Param ≠ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.recip().accuracy(ctx) },
    b"csch" => |v, _, ctx, n| if v == 0.0 {
        let err = "Csch Requires Param ≠ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.csch().accuracy(ctx) },
    b"sech" => |v, _, ctx, _| v.sech().accuracy(ctx),
    b"coth" => |v, _, ctx, n| if v == 0.0 {
        let err = "Coth Requires Param ≠ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.coth().accuracy(ctx) },
    b"acos" => |v, _, ctx, n| if v < -1.0 || v > 1.0 {
        let err = "Acos Requires Param ≥ -1 and ≤ 1";
        Err(CalcError::DomainError((n, err)))
    } else { v.acos().accuracy(ctx) },
    b"asin" => |v, _, ctx, n| if v < -1.0 || v > 1.0 {
        let err = "Asin Requires Param ≥ -1 and ≤ 1";
        Err(CalcError::DomainError((n, err)))
    } else { v.asin().accuracy(ctx) },
    b"atan" => |v, _, ctx, _| v.atan().accuracy(ctx),
    b"acosh" => |v, _, ctx, n| if v < 1.0 {
        let err = "Acosh Requires Param ≥ 1";
        Err(CalcError::DomainError((n, err)))
    } else { v.acosh().accuracy(ctx) },
    b"asinh" => |v, _, ctx, _| v.asinh().accuracy(ctx),
    b"atanh" => |v, _, ctx, n| if v <= -1.0 || v >= 1.0 {
        let err = "Atanh Requires Param > -1 and < 1";
        Err(CalcError::DomainError((n, err)))
    } else { v.atanh().accuracy(ctx) },
    b"cbrt" => |v, _, ctx, _| v.cbrt().accuracy(ctx),
    b"sqrt" => |v, _, ctx, n| if v < 0.0 {
        let err = "Sqrt Requires Param ≥ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v.sqrt().accuracy(ctx) },
    b"fac" => |v, f, ctx, n| if v < 0.0 || !is_integer(&v, f) {
        let err = "Factorial Requires Param Non-negative Integer";
        Err(CalcError::DomainError((n, err)))
    } else {
        let to_u32 = v.to_u32_saturating().ok_or(CalcError::UnknownError)?;
        let max_allowed = std::cmp::min(10000, 100+((ctx.prec/64)*100));
        if to_u32 < max_allowed {
            let fac = Float::factorial(to_u32);
            Float::with_val(ctx.prec, fac).accuracy(ctx)
        } else {
            let err = "Factorial input is out of supported range";
            Err(CalcError::DomainError((n, err)))
        }
    },
};

/// Type alias for a two-parameter mathematical function.
type MathFn2 = fn(Float, &Float, &mut Float, &Context, usize) -> Result<Float, CalcError>;
static MATH2: Map<&'static [u8], MathFn2> = phf_map! {
    b"sinu" => |v1, v2, f, ctx, n| if *v2 < 0.0 || !is_integer(&v2, f) {
        let err = "SinU Requires Param2 Non-negative Integer";
        Err(CalcError::DomainError((n, err)))
    } else {
        let to_u32 = v2.to_u32_saturating().ok_or(CalcError::UnknownError)?;
        v1.sin_u(to_u32).accuracy(ctx)
    },
    b"tanu" => |v1, v2, f, ctx, n| if *v2 < 0.0 || !is_integer(&v2, f) {
        let err = "TanU Requires Param2 Non-negative Integer";
        Err(CalcError::DomainError((n, err)))
    } else {
        let to_u32 = v2.to_u32_saturating().ok_or(CalcError::UnknownError)?;
        v1.tan_u(to_u32).accuracy(ctx)
    },
    b"gamma_inc" => |v1, v2, _, ctx, n| if v1 <= 0.0 || *v2 < 0.0 {
        let err = "GammaInc Requires Param1 > 0 and Param2 ≥ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v1.gamma_inc(v2).accuracy(ctx) },
    b"remainder" | b"fmod" | b"rem" => |v1, v2, _, ctx, n| if *v2 == 0.0 {
        let err = "Remainder Requires Param2 ≠ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v1.remainder(v2).accuracy(ctx) },
    b"agm" => |v1, v2, _, ctx, n| if v1 < 0.0 || *v2 < 0.0 {
        let err = "Agm Requires Param(1 and 2) ≥ 0";
        Err(CalcError::DomainError((n, err)))
    } else { v1.agm(v2).accuracy(ctx) },
    b"max" => |v1, v2, _, ctx, _| v1.max(v2).accuracy(ctx),
    b"min" => |v1, v2, _, ctx, _| v1.min(v2).accuracy(ctx),
    b"atan2" => |v1, v2, _, ctx, _| v1.atan2(v2).accuracy(ctx),
    b"positive_diff" => |v1, v2, _, ctx, _| v1.positive_diff(v2).accuracy(ctx),
    b"copysign" => |v1, v2, _, ctx, _| v1.copysign(v2).accuracy(ctx),
    b"hypot" => |v1, v2, _, ctx, _| v1.hypot(v2).accuracy(ctx),
    b"pow" => |v1, v2, _, ctx, _| v1.pow(v2).accuracy(ctx),
    b"root" => |v1, v2, f, ctx, n| if *v2 <= 0.0 || !is_integer(&v2, f) {
        let err = "Root Requires Param2 > 0 and Non-negative Integer";
        Err(CalcError::DomainError((n, err)))
    } else {
        let to_u32 = v2.to_u32_saturating().ok_or(CalcError::UnknownError)?;
        v1.root(to_u32).accuracy(ctx)
    },
    b"rooti" => |v1, v2, f, ctx, n| if *v2 == 0.0 || !is_integer(&v2, f) {
        let err = "RootI Requires Param2 ≠ 0 and Exact Integer";
        Err(CalcError::DomainError((n, err)))
    } else {
        let to_i32 = v2.to_i32_saturating().ok_or(CalcError::UnknownError)?;
        v1.root_i(to_i32).accuracy(ctx)
    },
    b"jn" => |v1, v2, f, ctx, n| if !is_integer(&v2, f) {
        let err = "Jn Requires Param2 Exact Integer";
        Err(CalcError::DomainError((n, err)))
    } else {
        let to_i32 = v2.to_i32_saturating().ok_or(CalcError::UnknownError)?;
        v1.jn(to_i32).accuracy(ctx)
    },
    b"yn" => |v1, v2, f, ctx, n| if v1 <= 0.0 || !is_integer(&v2, f) {
        let err = "Yn Requires Param1 > 0 and Param2 Exact Integer";
        Err(CalcError::DomainError((n, err)))
    } else {
        let to_i32 = v2.to_i32_saturating().ok_or(CalcError::UnknownError)?;
        v1.yn(to_i32).accuracy(ctx)
    },
};

#[derive(Clone)]
struct Branch {
    locat: usize,
    lhs_value: Float,
    pos_name: Vec<Arc<str>>,
    operator: Option<CmpOp>,
    rst_expr: Option<Bytes>,
    lhs_expr: Option<Bytes>,
    rhs_expr: Option<Bytes>,
    rhs_value: Float,
}

#[derive(Clone)]
struct ArgBind {
    args: Vec<Float>,
    params: Vec<Bytes>,
}

#[derive(Clone)]
struct CustomFn {
    locat: usize,
    params: Arc<ArgBind>,
    expression: Bytes,
}

#[derive(Clone)]
struct CustomVar {
    locat: usize,
    expression: Bytes,
}

#[derive(Clone)]
struct SumSpec {
    locat: usize,
    start: Float,
    current: Float,
    expression: Bytes,
    is_finalized: bool,
    rst_expr: Option<Bytes>,
    accumulator: Float,
    params: ArgBind,
    args: Vec<Arc<str>>,
    variable: Bytes,
    name: Bytes,
    step: Float,
    end: Float,
}

#[derive(Clone)]
struct ExprSpec {
    locat: usize,
    expression: Bytes,
    name: Bytes,
}

#[derive(Clone)]
pub struct FuncEntry {
    params: Vec<Bytes>,
    expression: Bytes,
}

#[derive(Clone)]
struct Environment {
    variables: HashMap<Vec<u8>, VarEntry>,
    var_revert: HashMap<Vec<u8>, VarEntry>,
    functions: HashMap<Vec<u8>, FuncEntry>,
    fun_revert: HashMap<Vec<u8>, FuncEntry>,
}

#[derive(Clone)]
struct Context {
    pub max: Float,
    pub enable: bool,
    pub prec: u32,
}

#[derive(Clone)]
pub struct Calculator {
    marker: Marker,
    context: Context,
    operator: Vec<u8>,
    environ: Environment,
    negations: Vec<Negate>,
    custom_items: Vec<CustomItem>,
    swap_items: Vec<CustomItem>,
    function: Vec<(Option<MathFn1>, Option<MathFn2>)>,
    custom_funcs: Vec<Option<FuncEntry>>,
    parameter: Vec<Option<usize>>,
    numbers: Vec<Float>,
    negate: Negate,
    bracket: usize,
    filter: bool,
    state: State,
    locat: usize,
}

fn is_integer(v: &Float, scratch: &mut Float) -> bool {
    scratch.assign(v.fract_ref());
    scratch.is_zero()
}

fn max_value(prec: u32) -> Float {
    let k = (prec as f64 * 0.0025).floor() as u32;
    let d = (prec as f64 * 0.3010299956639812).floor() as u32;
    let max_val = Float::i_pow_u(10, d-k);
    Float::with_val(prec, max_val)
}

fn extract(expr: &[u8], ctx: &Context, n: usize, i: usize) -> Result<Float, CalcError> {
    match Float::parse(&expr[n..i]) {
        Ok(valid) => Float::with_val(ctx.prec, valid).accuracy(ctx),
        Err(_) => Err(CalcError::InvalidNumber((n, i))),
    }
}

fn find_rparen(expr: &[u8]) -> Option<usize> {
    let (mut lparen, mut rparen) = (0u32, 0u32);
    expr.iter().position(|x| {
        if *x == b'(' { lparen += 1 }
        if *x == b')' { rparen += 1 }
        *x == b')' && rparen > lparen
    })
}

fn extract_arg_groups(
    bytes: &[u8], params: &mut Vec<Bytes>, end: usize,
) -> Result<(), CalcError> {
    let (mut depth, mut start) = (0, 0);
    let param = &bytes[..end];
    for (i, &byte) in param.iter().enumerate() {
        match byte {
            b'(' => depth += 1,
            b')' => if depth == 0 {
                let err = "Expected opening parenthesis '('";
                return Err(CalcError::Custom(err));
            } else { depth -= 1; },
            b',' if depth == 0 => {
                let param = param[start..i].trim_ascii();
                params.push(Arc::from(param));
                start = i + 1; },
            _ => continue,
        }
    }
    if depth != 0 {
        let err = "Expected opening parenthesis ')'";
        Err(CalcError::Custom(err))
    } else {
        let param = param[start..].trim_ascii();
        params.push(Arc::from(param)); Ok(())
    }
}

fn split_cmp(expr: &[u8]) -> Result<(&[u8], CmpOp, &[u8]), CalcError> {
    let op_start = expr.iter().position(|b|
        matches!(b, b'<' | b'>' | b'=' | b'!'))
        .ok_or(CalcError::SyntaxError(0))?;
    let op_len = expr[op_start..].iter().take_while(
        |b| matches!(b, b'<' | b'>' | b'=' | b'!')).count();
    let op_end = op_start + op_len;
    let operator = &expr[op_start..op_end];
    let cmp_op = match operator {
        b"<" => CmpOp::Lt, b">" => CmpOp::Gt,
        b"<=" => CmpOp::Le, b">=" => CmpOp::Ge,
        b"==" => CmpOp::Eq, b"!=" => CmpOp::Ne,
        _ => return Err(CalcError::UnknownOperator),
    };
    let lhs_cond = expr[..op_start].trim_ascii();
    let rhs_cond = expr[op_end..].trim_ascii();
    Ok((lhs_cond, cmp_op, rhs_cond))
}

fn parsed_expr(expr: &[u8], ctx: &Context) -> Result<ParsedExpr, CalcError> {
    match Float::parse(expr) {
        Err(_) => return Ok(ParsedExpr::Expr(Arc::from(expr))),
        Ok(valid) => {
            let value = Float::with_val(ctx.prec, valid).accuracy(ctx)?;
            Ok(ParsedExpr::Value(value))
        }
    }
}

/// Extension trait for `u8` to handle operator logic.
trait ByteExt {
    /// Returns the precedence of the operator. Higher values mean higher priority.
    fn priority(&self) -> Result<u8, CalcError>;
    /// Performs the mathematical operation using the top two numbers from the calculator stack.
    fn computing(&self, calc: &mut Calculator) -> Result<Float, CalcError>;
}

/// Extension trait for `rug::Float` to provide formatting and accuracy checks.
trait FloatExt {
    /// Validates if the result is a finite number and within the allowed magnitude.
    fn accuracy(self, context: &Context) -> Result<Float, CalcError>;
    /// Converts the arbitrary-precision float to a rounded string representation.
    /// Supports custom precision up to 10000 decimal places.
    fn to_round(&self, digits: Option<u32>) -> Result<String, CalcError>;
}

/// Extension trait for `String` to facilitate raw data parsing and formatting.
trait StringExt {
    /// Parses a raw Rug Float string into its components (sign, digits, exponent).
    fn parse_rug_raw(&self) -> (bool, Vec<u8>, i32);
    /// Formats a float string into a fixed-point representation without trailing zeros.
    fn to_fixed_clean(&self) -> Result<String, CalcError>;
    /// Rounds the floating-point string to a specific number of decimal places.
    fn to_fixed_round(&self, prec: u32) -> Result<String, CalcError>;
}

impl ByteExt for u8 {
    fn priority(&self) -> Result<u8, CalcError> {
        match self {
            b'+' | b'-' => Ok(1),
            b'*' | b'/' | b'%' => Ok(2),
            b'^' => Ok(3),
            b'&' => Err(CalcError::Custom("Invalid Relational Op")),
            _ => Err(CalcError::UnknownOperator),
        }
    }

    fn computing(&self, calc: &mut Calculator) -> Result<Float, CalcError> {
        let context = &calc.context;
        let c1 = calc.numbers.pop().ok_or(CalcError::StackError)?;
        let c2 = calc.numbers.pop().ok_or(CalcError::StackError)?;
        match self {
            b'+' => Float::with_val(context.prec, &c2 + &c1).accuracy(context),
            b'-' => Float::with_val(context.prec, &c2 - &c1).accuracy(context),
            b'*' => Float::with_val(context.prec, &c2 * &c1).accuracy(context),
            b'/' if &c1 != &0.0 => Float::with_val(context.prec, &c2 / &c1).accuracy(context),
            b'%' if &c1 != &0.0 => c2.remainder(&c1).accuracy(context),
            b'^' => Float::with_val(context.prec, &c2.pow(&c1)).accuracy(context),
            _ => Err(CalcError::DivideByZero),
        }
    }
}

impl FloatExt for Float {
    fn accuracy(self, context: &Context) -> Result<Float, CalcError> {
        if self.is_nan() || self.is_infinite() {
            return Err(CalcError::BeyondAccuracy);
        } else if context.enable {
            if self > context.max || self < *context.max.as_neg() {
                return Err(CalcError::BeyondAccuracy);
            }
        } Ok(self)
    }

    fn to_round(&self, digits: Option<u32>) -> Result<String, CalcError> {
        if let Some(precision) = digits {
            if precision < 1 || precision > 10000 {
                let err = "Set Precision: ≥ 1 and < 10000";
                return Err(CalcError::Custom(err));
            }
        }
        let raw = self.to_string_radix(10, None);
        match digits {
            None => raw.to_fixed_clean(),
            Some(digits) => raw.to_fixed_round(digits),
        }
    }
}

impl StringExt for String {
    fn parse_rug_raw(&self) -> (bool, Vec<u8>, i32) {
        let bytes = self.as_bytes();
        let is_neg = bytes.starts_with(&[b'-']);
        let start = if is_neg { 1 } else { 0 };
        let e_pos = bytes.iter().position(|&b| b == b'e');
        let end = e_pos.unwrap_or(bytes.len());
        let mantissa = &bytes[start..end];
        let mut digits = Vec::with_capacity(mantissa.len());
        let mut dot_pos = None;
        for (index, &byte) in mantissa.iter().enumerate() {
            if byte == b'.' {
                dot_pos = Some(index as i32);
            } else { digits.push(byte); }
        }
        let raw_exp: i32 = e_pos.map(|pos|{
            self[pos+1..].parse().unwrap_or(0)
        }).unwrap_or(0);
        let adj_exp = dot_pos.map(|pos| raw_exp+pos)
            .unwrap_or(raw_exp+digits.len() as i32);
        (is_neg, digits, adj_exp)
    }

    fn to_fixed_clean(&self) -> Result<String, CalcError> {
        let (negative, digits, exp) = self.parse_rug_raw();
        let digits_len = digits.len();
        let exp_abs = (exp.unsigned_abs()+2) as usize;
        if exp_abs > 1000000 || digits_len > 10000 {
            return Err(CalcError::BeyondAccuracy); }
        let mut cursor = 0;
        let capacity = digits_len + exp_abs;
        let mut buf = vec![b'0'; capacity];
        if negative {
            buf[cursor] = b'-';
            cursor += 1;
        }
        let dot_pos: Option<usize>;
        if exp <= 0 {
            buf[cursor..cursor+2]
                .copy_from_slice(b"0.");
            dot_pos = Some(cursor+1);
            cursor += 2;
            let zeros = exp.abs() as usize;
            cursor += zeros;
            buf[cursor..cursor+digits_len]
                .copy_from_slice(&digits);
            cursor += digits_len;
        } else {
            let dot_idx = exp as usize;
            if dot_idx >= digits_len {
                buf[cursor..cursor+digits_len]
                    .copy_from_slice(&digits);
                cursor += digits_len;
                let trailing_zeros = dot_idx-digits_len;
                cursor += trailing_zeros;
                dot_pos = None;
            } else {
                buf[cursor..cursor+dot_idx]
                    .copy_from_slice(&digits[..dot_idx]);
                cursor += dot_idx;
                buf[cursor] = b'.';
                dot_pos = Some(cursor);
                cursor += 1;
                let rem = digits_len-dot_idx;
                buf[cursor..cursor+rem]
                    .copy_from_slice(&digits[dot_idx..]);
                cursor += rem;
            }
        }
        let mut final_len = cursor;
        if let Some(dot) = dot_pos {
            let dec_len = cursor-dot;
            final_len = dec_len.min(10000);
            while final_len > 0 {
                match buf[final_len-1] {
                    b'0' => final_len -= 1,
                    b'.' => { final_len -= 1; break; }
                    _ => break,
                }
            }
        }
        buf.truncate(final_len);
        let result = String::from_utf8(buf).unwrap();
        Ok(result)
    }

    fn to_fixed_round(&self, prec: u32) -> Result<String, CalcError> {
        let (negative, digits, exp) = self.parse_rug_raw();
        if exp.abs() > 1000000 || digits.len() > 10000 || prec > 10000 {
            return Err(CalcError::BeyondAccuracy); }
        let round_pos = exp + prec as i32;
        let round_idx = round_pos as usize;
        let mut carry = if round_pos >= 0 && round_idx < digits.len() {
            digits[round_idx] >= b'5' } else { false };
        let max_bound = round_pos - 1;
        let min_bound = std::cmp::min(0, exp-1);
        let capacity = ((max_bound-min_bound).max(0) as usize) + 9;
        let mut buf = vec![b'0'; capacity];
        let mut cursor = capacity - 1;
        for index in (min_bound..=max_bound).rev() {
            if index == exp-1 && prec > 0 {
                buf[cursor] = b'.';
                cursor -= 1;
            }
            let idx = index as usize;
            let mut digit = if index >= 0 && idx < digits.len() {
                digits[idx] } else { b'0' };
            if carry {
                if digit == b'9' {
                    digit = b'0';
                } else {
                    digit += 1;
                    carry = false;
                }
            }
            buf[cursor] = digit;
            cursor -= 1;
        }
        if carry {
            buf[cursor] = b'1';
            cursor -= 1;
        }
        if negative {
            buf[cursor] = b'-';
            cursor -= 1;
        }
        let final_buf = &buf[cursor+1..capacity];
        let mut final_len = final_buf.len();
        for index in final_buf.iter().rev() {
            match index {
                b'0' => final_len -= 1,
                b'.' => { final_len -= 1; break; }
                _ => break,
            }
        }
        let final_vec = final_buf[..final_len].to_vec();
        let result = String::from_utf8(final_vec).unwrap();
        Ok(result)
    }
}

impl CmpOp {
    #[inline]
    pub fn matches(self, ord: Option<Ordering>) -> bool {
        match (self, ord) {
            (Self::Lt, Some(Ordering::Less)) => true,
            (Self::Ge, Some(Ordering::Greater | Ordering::Equal)) => true,
            (Self::Ne, Some(Ordering::Less | Ordering::Greater) | None) => true,
            (Self::Le, Some(Ordering::Less | Ordering::Equal)) => true,
            (Self::Gt, Some(Ordering::Greater)) => true,
            (Self::Eq, Some(Ordering::Equal)) => true,
            _ => false,
        }
    }
}

impl SumSpec {
    fn new(prec: u32) -> Self {
        Self {
            locat: 0,
            rst_expr: None,
            name: Arc::new([]),
            is_finalized: false,
            start: Float::new(prec),
            current: Float::new(prec),
            expression: Arc::new([]),
            accumulator: Float::new(prec),
            variable: Arc::new([]),
            params: ArgBind::new(),
            step: Float::new(prec),
            end: Float::new(prec),
            args: Vec::new(),
        }
    }
}

impl ExprSpec {
    fn from(name: Bytes, expr: Bytes) -> Self {
        Self {
            locat: 0, name,
            expression: expr,
        }
    }
}

impl Branch {
    fn new(prec: u32) -> Self {
        Self {
            operator: None,
            lhs_expr: None,
            pos_name: Vec::new(),
            lhs_value: Float::new(prec),
            rhs_value: Float::new(prec),
            rst_expr: None,
            rhs_expr: None,
            locat: 0,
        }
    }
}

impl FuncEntry {
    fn new() -> Self {
        Self {
            params: Vec::new(),
            expression: Arc::new([]),
        }
    }
    fn from(
        params: Vec<Bytes>,
        expression: Bytes,
    ) -> Self {
        Self { params, expression }
    }
}

impl ArgBind {
    fn new() -> Self {
        Self {
            args: Vec::new(),
            params: Vec::new(),
        }
    }
    fn from(args: Vec<Float>, params: Vec<Bytes>) -> Self {
        Self { args, params }
    }
}

impl CustomFn {
    fn from(params: Arc<ArgBind>, expr: Bytes) -> Self {
        Self {
            locat: 0, params,
            expression: expr,
        }
    }
}

impl CustomVar {
    fn from(expression: Bytes) -> Self {
        Self { locat: 0, expression }
    }
}

impl Environment {
    fn new() -> Self {
        Self {
            variables: HashMap::new(),
            var_revert: HashMap::new(),
            functions: HashMap::new(),
            fun_revert: HashMap::new(),
        }
    }
}

impl Context {
    fn new(prec: u32) -> Self {
        Self {
            prec, enable: false,
            max: max_value(prec),
        }
    }
    fn set_disable_max(&mut self) {
        self.enable = false;
    }
    fn set_enable_max(&mut self) {
        self.enable = true;
    }
}

impl Calculator {
    /// Initializes a new Calculator instance with pre-allocated capacities.
    pub fn new(prec: u32) -> Self {
        let prec = max(64, prec);
        Self {
            filter: false,
            marker: Marker::Init,
            state: State::Initial,
            environ: Environment::new(),
            context: Context::new(prec),
            numbers: Vec::with_capacity(96),
            operator: Vec::with_capacity(64),
            custom_items: Vec::with_capacity(96),
            swap_items: Vec::with_capacity(32),
            negations: vec![Negate::Init; 64],
            function: vec![(None, None); 32],
            custom_funcs: vec![None; 32],
            parameter: vec![None; 32],
            negate: Negate::Init,
            bracket: 0,
            locat: 0,
        }
    }

    /// Sets whether to filter or skip whitespace and control characters during parsing.
    /// By default, whitespace is not filtered.
    pub fn set_filter(&mut self, filter: bool) -> &mut Self {
        self.filter = filter; self
    }

    /// Pre-allocates capacity for the numbers stack to avoid frequent reallocations.
    pub fn set_numbers_size(&mut self, size: usize) -> &mut Self {
        self.custom_items = Vec::with_capacity(size.max(96));
        self.numbers = Vec::with_capacity(size.max(96)); self
    }

    /// Pre-allocates capacity for the operator stack to avoid frequent reallocations.
    pub fn set_operator_size(&mut self, size: usize) -> &mut Self {
        self.operator = Vec::with_capacity(size.max(64));
        self.negations = vec![Negate::Init; size.max(64)]; self
    }

    /// Pre-allocates capacity for the function and parameter storage vectors to avoid frequent reallocations.
    pub fn set_function_size(&mut self, size: usize) -> &mut Self {
        self.swap_items = Vec::with_capacity(size.max(32));
        self.custom_funcs = vec![None; size.max(32)];
        self.function = vec![(None, None); size.max(32)];
        self.parameter = vec![None; size.max(32)]; self
    }

    /// Returns a reference to the variable entry associated with `name`, if it exists.
    pub fn get_variable(&self, name: &[u8]) -> Option<&VarEntry> {
        self.environ.variables.get(name)
    }

    /// Returns a reference to the function entry associated with `name`, if it exists.
    pub fn get_function(&self, name: &[u8]) -> Option<&FuncEntry> {
        self.environ.functions.get(name)
    }

    /// Removes and returns the variable entry associated with `name`, if present.
    pub fn remove_variable(&mut self, name: &[u8]) -> Option<VarEntry> {
        self.environ.var_revert.remove(name);
        self.environ.variables.remove(name)
    }

    /// Removes and returns the function entry associated with `name`, if present.
    pub fn remove_function(&mut self, name: &[u8]) -> Option<FuncEntry> {
        self.environ.fun_revert.remove(name);
        self.environ.functions.remove(name)
    }

    /// Checks whether a variable with the given `name` is defined in the environment.
    pub fn has_variable(&self, name: &[u8]) -> bool {
        self.environ.variables.contains_key(name)
    }

    /// Checks whether a function with the given `name` is defined in the environment.
    pub fn has_function(&self, name: &[u8]) -> bool {
        self.environ.functions.contains_key(name)
    }

    /// Removes all variables from the environment.
    pub fn clear_variables(&mut self) {
        self.environ.variables.clear()
    }

    /// Removes all custom functions from the environment.
    pub fn clear_functions(&mut self) {
        self.environ.functions.clear()
    }

    fn reset(&mut self) {
        self.numbers.clear();
        self.custom_items.clear();
        self.state = State::Initial;
        self.context.set_disable_max();
        self.function.fill((None, None));
        self.negations.fill(Negate::Init);
        self.negate = Negate::Init;
        self.marker = Marker::Init;
        self.custom_funcs.fill(None);
        self.parameter.fill(None);
        self.operator.clear();
        self.bracket = 0;
        self.locat = 0;
    }

    fn implicit_mul(&mut self) {
        self.state = State::Operator;
        self.operator.push(b'*');
    }

    fn apply_unary_minus(&mut self, value: &mut Float) {
        let len = self.operator.len();
        if let Some(negate) = self.negations.get(len) {
            if matches!(negate, Negate::Record) {
                self.negations[len] = Negate::Init;
                value.neg_assign();
            }
        }
    }

    fn apply_power_negation(&mut self, op: u8, value: &mut Float) {
        let len = self.operator.len();
        if let Some(negate) = self.negations.get(len) {
            if op == b'^' && matches!(negate, Negate::Read) {
                self.negations[len] = Negate::Init;
                self.negate = Negate::Init;
                value.neg_assign();
            }
        }
    }

    fn eval_power_first(&mut self) -> Result<(), CalcError> {
        while let Some(op) = self.operator.last() {
            if op.priority()? < 3 { break; }
            let op = self.operator.pop().unwrap();
            let mut value = op.computing(self)?;
            self.apply_power_negation(op, &mut value);
            self.numbers.push(value);
        } Ok(())
    }

    fn is_resize_neg(&mut self, target_idx: usize) {
        if target_idx >= self.negations.len() {
            let len = self.negations.len();
            self.negations.resize(target_idx+(len/2), Negate::Init);
        }
    }

    fn is_resize_func(&mut self, target_idx: usize) {
        if target_idx >= self.function.len() {
            let len = self.function.len();
            self.custom_funcs.resize(target_idx+(len/2), None);
            self.function.resize(target_idx+(len/2), (None, None));
            self.parameter.resize(target_idx+(len/2), None);
        }
    }

    fn handle_user_custom<F>(
        &mut self, expr: &[u8], params: Option<&ArgBind>,
        locat: usize, index: usize, eval_factorial: F
    ) -> Result<Option<Flow>, CalcError> 
    where F: FnOnce(&mut Self, Float) -> Result<Option<Flow>, CalcError> {
        let name = &expr[locat..index];
        if let Some(param) = params {
            if param.params.len() == param.args.len() {
                let find_param = param.params.iter().position(|x| x.as_ref() == name);
                if let Some(index) = find_param {
                    let value = param.args.get(index).ok_or(CalcError::UnknownError)?;
                    self.state = State::Operand;
                    return eval_factorial(self, value.to_owned());
                }
            } else {
                let num = param.params.len();
                let index = if expr.len() > index { index + 1 } else { index };
                return Err(CalcError::FuncArityMismatch((index, num)));
            }
        }
        if let Some(value) = self.environ.variables.get(name) {
            if let VarEntry::Value(val) = value {
                self.numbers.push(val.to_owned());
                self.state = State::Operand;
            } else if let VarEntry::Expr(expr) = value {
                let info = "Variable data is empty.";
                match self.custom_items.last_mut() {
                    Some(CustomItem::Var(var)) => var.locat += index,
                    Some(_) => { return Err(CalcError::CustomAt((index, info))) },
                    None => self.locat += index,
                }
                let value = CustomVar::from(expr.clone());
                self.custom_items.push(CustomItem::Var(value));
                self.state = State::Initial;
                self.marker = Marker::Init;
                return Ok(Some(Flow::Break));
            }
            return Ok(None);
        } else {
            return Err(CalcError::UndefinedVariable((locat, index)));
        }
    }

    fn dispatch_operand(
        &mut self, expr: &[u8], params: Option<&ArgBind>,
        locat: usize, index: usize
    ) -> Result<Option<Flow>, CalcError> {
        if matches!(self.marker, Marker::Char) {
            self.handle_user_custom(expr, params, locat, index,
                |this, value| { this.numbers.push(value); Ok(None) })
        } else if matches!(self.marker, Marker::Number) {
            self.numbers.push(extract(expr, &self.context, locat, index)?);
            self.state = State::Operand; Ok(None)
        } else {
            Err(CalcError::SyntaxError(index))
        }
    }

    fn mark_cond_scope(
        &mut self, expr: &[u8], locat: usize, end: usize,
    ) -> Result<(), CalcError> {
        let info = "Branch data is empty.";
        match self.custom_items.last_mut() {
            Some(CustomItem::Cond(Some(cond))) => {
                if let Some(rst) = &cond.rst_expr {
                    if rst.len() != expr.len() {
                        cond.locat = 0; } }
                cond.rst_expr = Some(Arc::from(expr));
                cond.locat += locat; Ok(()) },
            Some(_) => { Err(CalcError::CustomAt((end+1, info))) },
            None => { self.locat += locat; Ok(()) },
        }
    }

    fn mark_sum_scope(
        &mut self, expr: &[u8], locat: usize, end: usize, is_finalized: bool,
    ) -> Result<(), CalcError> {
        let info = "SumFn data is empty.";
        match self.custom_items.last_mut() {
            Some(CustomItem::Bifn(BuiltinFn::Sum(sum))) => {
                let rst_expr = sum.rst_expr.as_ref()
                .is_some_and(|rst| rst.len() != expr.len());
                let expr_len = (sum.locat + locat) >= sum.expression.len();
                if rst_expr || expr_len { sum.locat = 0; }
                sum.rst_expr = Some(Arc::from(expr));
                sum.is_finalized = is_finalized;
                sum.locat += locat; Ok(()) },
            Some(_) => { Err(CalcError::CustomAt((end+1, info))) },
            None => { self.locat += locat; Ok(()) },
        }
    }

    fn builtin_func(
        &mut self, bytes: &[u8], name: Option<&[u8]>,
        params: Option<&ArgBind>, index: usize,
    ) -> Result<Option<Flow>, CalcError> {
        let name = if let Marker::Bifn(bifn) = &self.marker {
            bifn.as_ref()
        } else if let Some(name) = name { name } else {
            return Err(CalcError::UnknownError)
        };
        if matches!(name, b"if") {
            let cond_tail = &bytes[index+1..];
            let end = find_rparen(cond_tail)
            .ok_or(CalcError::SyntaxError(index+1))?;
            if let Marker::Bifn(_) = &self.marker {
                let mut item = self.swap_items.pop()
                    .ok_or(CalcError::StackError)?;
                let CustomItem::Cond(Some(cond)) = &mut item else {
                    return Err(CalcError::Custom("No matching entry"))
                };
                for arg in &cond.pos_name {
                    let value = self.numbers.pop()
                        .ok_or(CalcError::StackError)?;
                    let error = Err(CalcError::UnknownError);
                    match arg.as_ref() {
                        "lhs" => cond.lhs_value = value,
                        "rhs" => cond.rhs_value = value,
                        _ => return error
                    }
                }
                self.mark_cond_scope(bytes, index+1+end, end)?;
                self.custom_items.push(item);
            } else if matches!(self.marker, Marker::Char) {
                let mut params: Vec<Bytes> = Vec::new();
                extract_arg_groups(cond_tail, &mut params, end)?;
                if params.len() != 3 {
                    return Err(CalcError::FuncArityMismatch((end+1, 3)));
                }
                let mut branch = Branch::new(self.context.prec);
                let (lhs, cmp_op, rhs) = split_cmp(&params[0])?;
                branch.lhs_expr = Some(params[1].clone());
                branch.rhs_expr = Some(params[2].clone());
                branch.operator = Some(cmp_op);
                let mut items: Vec<CustomItem> = Vec::new();
                match parsed_expr(lhs, &self.context)? {
                    ParsedExpr::Value(val) => branch.lhs_value = val,
                    ParsedExpr::Expr(expr) => {
                        branch.pos_name.push(Arc::from("lhs"));
                        let spec = ExprSpec::from(Arc::from(name), expr);
                        items.push(CustomItem::Bifn(BuiltinFn::Expr(spec)));
                    }
                }
                match parsed_expr(rhs, &self.context)? {
                    ParsedExpr::Value(val) => branch.rhs_value = val,
                    ParsedExpr::Expr(expr) => {
                        branch.pos_name.push(Arc::from("rhs"));
                        let spec = ExprSpec::from(Arc::from(name), expr);
                        items.push(CustomItem::Bifn(BuiltinFn::Expr(spec)));
                    }
                }
                let cond = CustomItem::Cond(Some(branch));
                if items.is_empty() {
                    self.mark_cond_scope(bytes, index+1+end, end)?;
                    self.custom_items.push(cond);
                } else {
                    self.swap_items.push(cond);
                    self.mark_cond_scope(bytes, index, index)?;
                    self.custom_items.append(&mut items);
                    self.state = State::Initial;
                    self.marker = Marker::Init;
                    return Ok(Some(Flow::Break));
                }
            } else {
                return Err(CalcError::SyntaxError(index+1));
            }
            self.bracket += 1;
            self.operator.push(b'(');
            self.state = State::Initial;
            self.marker = Marker::Init;
            return Ok(Some(Flow::Break));
        } else if matches!(name, b"sum") {
            let sum_tail = &bytes[index+1..];
            let end = find_rparen(sum_tail)
            .ok_or(CalcError::SyntaxError(index+1))?;
            if let Marker::Bifn(_) = &self.marker {
                let mut item = self.swap_items.pop()
                    .ok_or(CalcError::StackError)?;
                let CustomItem::Bifn(BuiltinFn::Sum(sum)) = &mut item else {
                    return Err(CalcError::UnknownError)
                };
                for arg in &sum.args {
                    let value = self.numbers.pop()
                        .ok_or(CalcError::StackError)?;
                    let error = Err(CalcError::UnknownError);
                    match arg.as_ref() {
                        "end" => sum.end = value,
                        "start" => {
                            sum.current = value.clone();
                            sum.params.args.push(value.clone());
                            sum.start = value;
                        },
                        "step" => sum.step = value,
                        _ => return error
                    }
                }
                self.mark_sum_scope(bytes, index+1+end, end, true)?;
                self.custom_items.push(item);
            } else if matches!(self.marker, Marker::Char) {
                let mut sum = SumSpec::new(self.context.prec);
                let mut sum_params: Vec<Bytes> = Vec::new();
                extract_arg_groups(sum_tail, &mut sum_params, end)?;
                if sum_params.len() != 5 {
                    return Err(CalcError::FuncArityMismatch((end+1, 5)));
                } else if let Some(bind) = params {
                    sum.params = bind.to_owned();
                }
                sum.variable = Arc::from(sum_params[0].clone());
                sum.expression = Arc::from(sum_params[4].clone());
                sum.params.params.push(Arc::from(sum_params[0].clone()));
                sum.name = Arc::from(name);
                let mut items: Vec<CustomItem> = Vec::new();
                match parsed_expr(&sum_params[1], &self.context)? {
                    ParsedExpr::Value(value) => {
                        sum.current = value.clone();
                        sum.params.args.push(value.clone());
                        sum.start = value;
                    },
                    ParsedExpr::Expr(expr) => {
                        sum.args.push(Arc::from("start"));
                        let spec = ExprSpec::from(Arc::from(name), expr);
                        items.push(CustomItem::Bifn(BuiltinFn::Expr(spec)));
                    }
                }
                match parsed_expr(&sum_params[2], &self.context)? {
                    ParsedExpr::Value(value) => sum.end = value,
                    ParsedExpr::Expr(expr) => {
                        sum.args.push(Arc::from("end"));
                        let spec = ExprSpec::from(Arc::from(name), expr);
                        items.push(CustomItem::Bifn(BuiltinFn::Expr(spec)));
                    }
                }
                match parsed_expr(&sum_params[3], &self.context)? {
                    ParsedExpr::Value(value) => sum.step = value,
                    ParsedExpr::Expr(expr) => {
                        sum.args.push(Arc::from("step"));
                        let spec = ExprSpec::from(Arc::from(name), expr);
                        items.push(CustomItem::Bifn(BuiltinFn::Expr(spec)));
                    }
                }
                let sum_fn = BuiltinFn::Sum(sum);
                let sum_item = CustomItem::Bifn(sum_fn);
                if items.is_empty() {
                    self.mark_sum_scope(bytes, index+1+end, end, true)?;
                    self.custom_items.push(sum_item);
                } else {
                    self.swap_items.push(sum_item);
                    self.mark_sum_scope(bytes, index, index, false)?;
                    self.custom_items.append(&mut items);
                    self.state = State::Initial;
                    self.marker = Marker::Init;
                    return Ok(Some(Flow::Break));
                }
            } else {
                return Err(CalcError::SyntaxError(index+1));
            }
            self.bracket += 1;
            self.operator.push(b'(');
            self.state = State::Initial;
            self.marker = Marker::Init;
            return Ok(Some(Flow::Break));
        }
        Ok(None)
    }

    fn finish(
        &mut self, expr: &[u8], params: Option<&ArgBind>,
        locat: usize, end_idx: usize,
    ) -> Result<Flow, CalcError> {
        if matches!(self.marker, Marker::Init) {
            return Err(CalcError::EmptyExpression);
        } else if matches!(self.marker, Marker::Negate | Marker::Oper) {
            return Err(CalcError::SyntaxError(end_idx));
        } else if self.bracket > 0 && self.custom_items.is_empty() {
            return Err(CalcError::UnmatchedParentheses(self.bracket));
        }
        if matches!(self.state, State::Operator | State::Initial) {
            if let Some(break_res) = self.dispatch_operand(
                expr, params, locat, end_idx
            )? { return Ok(break_res); }
        }
        while self.operator.last().is_some_and(|&op| op != b'(') {
            if let Some(op) = self.operator.pop() {
                let mut value = op.computing(self)?;
                self.apply_power_negation(op, &mut value);
                self.numbers.push(value);
            }
        }
        match self.custom_items.last() {
            None => {
                let result = self.numbers.pop()
                    .ok_or(CalcError::StackError)?;
                self.reset(); Ok(Flow::Value(result))
            },
            Some(CustomItem::Bifn(item)) => {
                self.state = State::Initial;
                self.marker = match item {
                    BuiltinFn::Expr(expr) =>
                        Marker::Bifn(expr.name.clone()),
                    BuiltinFn::Sum(sum) =>
                        Marker::Bifn(sum.name.clone()),
                }; Ok(Flow::Finish)
            },
            Some(CustomItem::Func(_)) => {
                self.marker = Marker::Func;
                Ok(Flow::Finish)
            },
            Some(CustomItem::Cond(_)) => {
                self.marker = Marker::Cond;
                Ok(Flow::Finish)
            },
            Some(CustomItem::Var(_)) => {
                self.marker = Marker::Var;
                Ok(Flow::Finish)
            }
        }
    }

    fn parse(&mut self, bytes: &[u8]) -> Result<Flow, CalcError> {
        let mut verify: Option<Bytes> = None;
        let mut info: Option<(&'static str, Bytes)> = None;
        loop {
            if self.custom_items.is_empty() {
                let owned: Vec<Vec<u8>>;
                let bytes: &[u8] = if let Some(v) = &verify {
                    owned = v.split(|&b| b == b'|')
                        .map(|chunk| chunk.to_vec()).collect();
                    if owned.len() == 2 { owned[1].as_ref()
                    } else { owned[0].as_ref() }
                } else {
                    &bytes[self.locat..]
                };
                match self.parse_scope(bytes, None) {
                    Ok(value) => match value {
                        Flow::Break => if verify.is_some() {
                            verify = None;
                            continue;
                        },
                        Flow::Verify(val) => {
                            verify = Some(val.1.clone());
                            info = Some(val);
                            continue;
                        },
                        _ => if let Some(v) = &info {
                            let s = "stored and validated:";
                            let parts: Vec<&[u8]> = v.1.split(|&b| b == b'|').collect();
                            let name = if parts.len() == 2 {
                                str::from_utf8(parts[1]).unwrap()
                            } else { str::from_utf8(parts[0]).unwrap() };
                            let info = format!("Custom {} {} {}", v.0, s, name);
                            if v.0 == "variable" {
                                self.environ.var_revert.remove(parts[0]);
                            } else if v.0 == "function" {
                                self.environ.fun_revert.remove(parts[0]);
                            } return Ok(Flow::Info(info));
                        } else {
                            return Ok(value);
                        },
                    },
                    Err(err) => if let Some(v) = &info {
                        if v.0 == "variable" {
                            self.environ.variables.remove(v.1.as_ref());
                            if let Some(rollback) = self.environ.var_revert.remove(v.1.as_ref()) {
                                self.environ.variables.insert(v.1.to_vec(), rollback);
                            } return Err(err);
                        } else if v.0 == "function" {
                            let func: Vec<&[u8]> = v.1.split(|&b| b == b'|').collect();
                            self.environ.functions.remove(func[0]);
                            if let Some(rollback) = self.environ.fun_revert.remove(v.1.as_ref()) {
                                self.environ.functions.insert(v.1.to_vec(), rollback);
                            } return Err(err);
                        }
                    } else {
                        return Err(err);
                    },
                }
            } else if self.custom_items.len() > 0 {
                let mut scope_task: Option<ScopeTask> = {
                    let custom = self.custom_items.last_mut()
                        .ok_or(CalcError::StackError)?;
                    match custom {
                        CustomItem::Func(func) => {
                            let expression = func.expression.as_ref();
                            let bytes = Arc::from(&expression[func.locat..]);
                            let params = func.params.clone();
                            Some(ScopeTask::Func((bytes, params)))
                        },
                        CustomItem::Cond(branch) => {
                            if let Some(cond) = branch.as_mut() {
                                let lhs_value = &cond.lhs_value;
                                let rhs_value = &cond.rhs_value;
                                let value = lhs_value.partial_cmp(rhs_value);
                                let op = cond.operator.unwrap();
                                let expr = if op.matches(value) {
                                    cond.lhs_expr.take()
                                } else { cond.rhs_expr.take() };
                                if let Some(take) = expr {
                                    Some(ScopeTask::Cond(Arc::from(take)))
                                } else if let Some(expr) = &cond.rst_expr {
                                    let bytes = Arc::from(&expr[cond.locat..]);
                                    Some(ScopeTask::Cond(bytes))
                                } else { None }
                            } else {
                                let info = "Branch data is empty.";
                                return Err(CalcError::Custom(info));
                            }
                        },
                        CustomItem::Var(var) => {
                            let expression = var.expression.as_ref();
                            let bytes = Arc::from(&expression[var.locat..]);
                            Some(ScopeTask::Var(bytes))
                        },
                        CustomItem::Bifn(bifn) => {
                            let result = bifn.to_owned();
                            Some(ScopeTask::Bifn(result))
                        },
                    }
                };
                if let Some(task) = &mut scope_task {
                    let flow = match task {
                        ScopeTask::Cond(expr) => self.parse_scope(expr.as_ref(), None),
                        ScopeTask::Func((bytes, params)) => self.parse_scope(bytes.as_ref(), Some(params)),
                        ScopeTask::Var(expr) => self.parse_scope(expr.as_ref(), None),
                        ScopeTask::Bifn(bifn) => match bifn {
                            BuiltinFn::Expr(expr) => {
                                let expression = expr.expression.as_ref();
                                self.parse_scope(&expression[expr.locat..], None)
                            },
                            BuiltinFn::Sum(sum) => {
                                let mut res_flow = Flow::Finish;
                                match sum.step.cmp0() {
                                    Some(Ordering::Equal) | None => {
                                        return Err(CalcError::Custom("Step size cannot be zero."))
                                    },
                                    Some(Ordering::Greater) => {
                                        while sum.current <= sum.end || sum.is_finalized {
                                            let args = sum.params.args.last_mut()
                                                .ok_or(CalcError::StackError)?;
                                            *args = sum.current.to_owned();
                                            let expression = sum.expression.as_ref();
                                            let expr = &expression[sum.locat..];
                                            match self.parse_scope(expr, Some(&sum.params)) {
                                                Ok(Flow::Finish) => {
                                                    sum.accumulator += self.numbers.pop()
                                                    .ok_or(CalcError::StackError)?;
                                                    self.marker = Marker::Init;
                                                },
                                                Ok(Flow::Break) => {
                                                    let tmp = self.custom_items.pop()
                                                        .ok_or(CalcError::StackError)?;
                                                    let custom = self.custom_items.last_mut()
                                                        .ok_or(CalcError::StackError)?;
                                                    let CustomItem::Bifn(BuiltinFn::Sum(curr_sum)) = custom else {
                                                        return Err(CalcError::Custom("Unmatched custom item"));
                                                    };
                                                    sum.current += &sum.step;
                                                    curr_sum.accumulator = sum.accumulator.clone();
                                                    curr_sum.current = sum.current.clone();
                                                    self.custom_items.push(tmp);
                                                    res_flow = Flow::Break;
                                                    break;
                                                },
                                                Ok(_) => return Err(CalcError::UnknownError),
                                                Err(err) => return Err(err),
                                            }
                                            if sum.is_finalized {
                                                let custom = self.custom_items.last_mut()
                                                    .ok_or(CalcError::StackError)?;
                                                let CustomItem::Bifn(BuiltinFn::Sum(curr_sum)) = custom else {
                                                    return Err(CalcError::Custom("Unmatched custom item"));
                                                };
                                                res_flow = Flow::Break;
                                                curr_sum.accumulator = sum.accumulator.clone();
                                                curr_sum.is_finalized = false;
                                                curr_sum.locat = 0;
                                                break;
                                            } else {
                                                sum.current += &sum.step;
                                            }
                                        }
                                    },
                                    Some(Ordering::Less) => {
                                        while sum.current >= sum.end || sum.is_finalized {
                                            let args = sum.params.args.last_mut()
                                                .ok_or(CalcError::StackError)?;
                                            *args = sum.current.to_owned();
                                            let expression = sum.expression.as_ref();
                                            let expr = &expression[sum.locat..];
                                            match self.parse_scope(expr, Some(&sum.params)) {
                                                Ok(Flow::Finish) => {
                                                    sum.accumulator += self.numbers.pop()
                                                    .ok_or(CalcError::StackError)?;
                                                    self.marker = Marker::Init;
                                                },
                                                Ok(Flow::Break) => {
                                                    let tmp = self.custom_items.pop()
                                                        .ok_or(CalcError::StackError)?;
                                                    let custom = self.custom_items.last_mut()
                                                        .ok_or(CalcError::StackError)?;
                                                    let CustomItem::Bifn(BuiltinFn::Sum(curr_sum)) = custom else {
                                                        return Err(CalcError::Custom("Unmatched custom item"));
                                                    };
                                                    sum.current += &sum.step;
                                                    curr_sum.accumulator = sum.accumulator.clone();
                                                    curr_sum.current = sum.current.clone();
                                                    self.custom_items.push(tmp);
                                                    res_flow = Flow::Break;
                                                    break;
                                                },
                                                Ok(_) => return Err(CalcError::UnknownError),
                                                Err(err) => return Err(err),
                                            }
                                            if sum.is_finalized {
                                                let custom = self.custom_items.last_mut()
                                                    .ok_or(CalcError::StackError)?;
                                                let CustomItem::Bifn(BuiltinFn::Sum(curr_sum)) = custom else {
                                                    return Err(CalcError::Custom("Unmatched custom item"));
                                                };
                                                res_flow = Flow::Break;
                                                curr_sum.accumulator = sum.accumulator.clone();
                                                curr_sum.is_finalized = false;
                                                curr_sum.locat = 0;
                                                break;
                                            } else {
                                                sum.current += &sum.step;
                                            }
                                        }
                                    },
                                }
                                if matches!(res_flow, Flow::Finish) {
                                    self.numbers.push(sum.accumulator.clone());
                                    self.marker = Marker::Bifn(sum.name.clone());
                                    self.state = State::Operand;
                                }
                                Ok(res_flow)
                            },
                        },
                    };
                    match flow {
                        Err(err) => return Err(err),
                        Ok(val) => if let Flow::Break = val {
                            continue;
                        } else if let Flow::Finish = val {
                            self.custom_items.pop();
                            continue;
                        },
                    }
                } else {
                    self.custom_items.pop();
                    continue;
                }
            }
        }
    }

    fn parse_scope(
        &mut self, bytes: &[u8], params: Option<&ArgBind>,
    ) -> Result<Flow, CalcError> {
        let mut locat: usize = 0;
        let mut cond: Option<Branch> = None;
        let mut variable: Option<&[u8]> = None;
        let mut function: Option<&[u8]> = None;
        let mut expression: Option<&[u8]> = None;
        let mut action: Mutability = Mutability::Immutable;
        let mut scratch = Float::new(self.context.prec);
        for (index, &valid) in bytes.iter().enumerate() {
            match valid {
                b'0'..=b'9' | b'.' => {
                    if matches!(self.marker, Marker::Char) {
                        continue;
                    } else if matches!(self.marker, Marker::Fact | Marker::Const) {
                        return Err(CalcError::SyntaxError(index));
                    } else if matches!(self.marker, Marker::RParen) {
                        self.eval_power_first()?;
                        self.implicit_mul();
                    }
                    self.marker = Marker::Number;
                    continue;
                },
                ch @ b'a'..=b'z' | ch @ b'_' => {
                    if matches!(self.state, State::Custom) {
                        if matches!(self.marker, Marker::Number) {
                            let err = "Names cannot start with a number";
                            return Err(CalcError::CustomAt((index, err)));
                        } else {
                            self.marker = Marker::Char;
                            continue;
                        }
                    } else if ch == b'e' {
                        if matches!(self.marker, Marker::Number) {
                            self.marker = Marker::Sci;
                            continue;
                        }
                    }
                    if matches!(self.marker, Marker::Negate) {
                        self.is_resize_neg(self.operator.len());
                        self.negations[self.operator.len()] = Negate::Record;
                        locat = index;
                    } else if matches!(self.marker, Marker::RParen | Marker::Const | Marker::Fact) {
                        self.eval_power_first()?;
                        self.implicit_mul();
                    } else if matches!(self.marker, Marker::Number | Marker::Sci) {
                        let ctx = &self.context;
                        let index = if matches!(self.marker, Marker::Sci) {
                            index - 1 } else { index };
                        self.numbers.push(extract(bytes, ctx, locat, index)?);
                        self.eval_power_first()?;
                        self.implicit_mul();
                        locat = index;
                    }
                    self.marker = Marker::Char;
                    continue;
                },
                ch @ b'+' | ch @ b'-' | ch @ b'*' | ch @ b'/' | ch @ b'%' | ch @ b'^' => {
                    if matches!(self.state, State::Custom) {
                        let err = "Custom name conflicts with operator.";
                        return Err(CalcError::CustomAt((index, err)));
                    } else if (ch == b'-' || ch == b'+') && matches!(self.marker, Marker::Sci) {
                        self.marker = Marker::Number;
                        continue;
                    } else if matches!(self.marker, Marker::Sci) {
                        return Err(CalcError::InvalidNumber((locat, index)));
                    } else if ch == b'-' && matches!(self.marker, Marker::Init | Marker::LParen | Marker::Oper | Marker::Comma) {
                        self.marker = Marker::Negate;
                        self.negate = Negate::Record;
                        continue;
                    } else if !matches!(self.marker, Marker::Number | Marker::RParen | Marker::Const | Marker::Fact | Marker::Char | Marker::Var) {
                        return Err(CalcError::SyntaxError(index));
                    }
                    if matches!(self.state, State::Operator | State::Initial) {
                        if matches!(self.marker, Marker::Char) {
                            if let Some(break_res) = self.handle_user_custom(
                                bytes, params, locat, index, |this, value| {
                                this.numbers.push(value); Ok(None)
                            })? { return Ok(break_res); }
                        } else if matches!(self.marker, Marker::Number) {
                            if ch == b'^' && matches!(self.negate, Negate::Record) {
                                self.is_resize_neg(self.operator.len());
                                self.negations[self.operator.len()] = Negate::Read;
                                self.negate = Negate::Read; locat += 1;
                            } else if !matches!(self.negate, Negate::Read) {
                                self.negate = Negate::Init;
                            }
                            let ctx = &self.context;
                            self.numbers.push(extract(bytes, ctx, locat, index)?);
                            self.state = State::Operand;
                        } else {
                            return Err(CalcError::UnknownError);
                        }
                    }
                    while self.operator.last().is_some_and(|&op| !matches!(op, b'(' | b'&')) {
                        let mut curr_prec = ch.priority()?;
                        let prev_prec = self.operator.last().unwrap().priority()?;
                        if prev_prec == 3 && curr_prec == 3 { curr_prec += 1; }
                        if prev_prec < curr_prec { break; }
                        let op = self.operator.pop().unwrap();
                        let mut value = op.computing(self)?;
                        self.apply_power_negation(op, &mut value);
                        self.numbers.push(value);
                    }
                    self.operator.push(ch);
                    self.state = State::Operator;
                    self.marker = Marker::Oper;
                    locat = index + 1;
                    continue;
                },
                ch @ b'<' | ch @ b'>' => {
                    if matches!(self.state, State::Custom) {
                        let err = "Custom name conflicts with comparison operator.";
                        return Err(CalcError::CustomAt((index, err)));
                    } else if matches!(self.state, State::Operator | State::Initial) {
                        if let Some(break_res) = self.dispatch_operand(
                            bytes, params, locat, index
                        )? { return Ok(break_res); }
                    }
                    let bytes_len = bytes.len() > index+2;
                    if bytes_len && !matches!(&bytes[index..index+2], b"<=" | b">=") {
                        let mut branch = Branch::new(self.context.prec);
                        let cmp_op = if ch == b'<' { CmpOp::Lt } else { CmpOp::Gt };
                        let numbers = self.numbers.pop().ok_or(CalcError::StackError)?;
                        branch.operator = Some(cmp_op);
                        branch.lhs_value = numbers;
                        cond = Some(branch);
                        self.operator.push(b'&');
                        self.state = State::Initial;
                        self.marker = Marker::Cond;
                        locat = index + 1;
                        continue;
                    }
                    self.marker = Marker::Cond;
                    locat = index;
                    continue;
                },
                b'!' => {
                    if matches!(self.state, State::Custom) {
                        let err = "Custom name conflicts with factorial symbol.";
                        return Err(CalcError::CustomAt((index+1, err)));
                    } else if bytes.len() > index+2 && matches!(&bytes[index..index+2], b"!=") {
                        if matches!(self.state, State::Operator | State::Initial) {
                            if let Some(break_res) = self.dispatch_operand(
                                bytes, params, locat, index
                            )? { return Ok(break_res); }
                        }
                        self.marker = Marker::Cond;
                        locat = index;
                        continue;
                    } else if matches!(self.state, State::Operand) {
                        let func = MATH1.get(b"fac").unwrap();
                        let value = self.numbers.pop().ok_or(CalcError::StackError)?;
                        self.numbers.push(func(value, &mut scratch, &self.context, index)?);
                    } else if matches!(self.state, State::Operator | State::Initial) {
                        let func = MATH1.get(b"fac").unwrap();
                        if matches!(self.marker, Marker::Char) {
                            if let Some(break_res) = self.handle_user_custom(
                                bytes, params, locat, index, |this, value| {
                                let value = func(value, &mut scratch, &this.context, index)?;
                                this.numbers.push(value); Ok(None)
                            })? { return Ok(break_res); }
                        } else if matches!(self.marker, Marker::Number) {
                            let value = extract(bytes, &self.context, locat, index)?;
                            self.numbers.push(func(value, &mut scratch, &self.context, index)?);
                        } else {
                            return Err(CalcError::SyntaxError(index+1));
                        }
                    } else if matches!(self.marker, Marker::Cond) {
                        return Err(CalcError::SyntaxError(index+1));
                    }
                    self.state = State::Operand;
                    self.marker = Marker::Fact;
                    locat = index + 1;
                    continue;
                },
                ch @ b'(' => {
                    if matches!(self.state, State::Custom) {
                        if matches!(self.marker, Marker::Char) {
                            let name = &bytes[locat..index];
                            let find = self.has_function(name);
                            if matches!(action, Mutability::Immutable) && find {
                                let err = "Function name already exists.";
                                return Err(CalcError::CustomAt((index, err)));
                            } else if find {
                                let old = self.environ.functions.insert(name.to_vec(), FuncEntry::new());
                                self.environ.fun_revert.insert(name.to_vec(), old.unwrap());
                            } else {
                                self.environ.functions.insert(name.to_vec(), FuncEntry::new());
                            }
                            function = Some(name);
                            self.marker = Marker::LParen;
                            locat = index + 1;
                            continue;
                        } else {
                            return Err(CalcError::SyntaxError(index));
                        }
                    } else if matches!(self.marker, Marker::Cond) {
                        self.operator.pop().ok_or(CalcError::StackError)?;
                    } else if matches!(self.marker, Marker::Bifn(_)) {
                        let if_func = self.builtin_func(bytes, None, None, index)?;
                        if let Some(break_func) = if_func {
                            return Ok(break_func);
                        }
                    } else if matches!(self.marker, Marker::Char) {
                        let name = &bytes[locat..index];
                        let if_func = self.builtin_func(bytes, Some(name), params, index)?;
                        self.negate = Negate::Init;
                        let target_idx = self.bracket + 1;
                        self.is_resize_func(target_idx);
                        if let Some(break_func) = if_func {
                            return Ok(break_func);
                        } else if let Some(&func_ptr) = MATH1.get(name) {
                            self.function[target_idx] = (Some(func_ptr), None);
                            self.parameter[target_idx] = Some(1);
                        } else if let Some(&func_ptr) = MATH2.get(name) {
                            self.function[target_idx] = (None, Some(func_ptr));
                            self.parameter[target_idx] = Some(1);
                        } else if let Some(func) = self.environ.functions.get(name) {
                            self.custom_funcs[target_idx] = Some(func.to_owned());
                            self.parameter[target_idx] = Some(1);
                        } else{
                            return Err(CalcError::UndefinedFunction((locat, index)));
                        }
                    } else if matches!(self.marker, Marker::RParen | Marker::Const | Marker::Fact) {
                        self.eval_power_first()?;
                        self.implicit_mul();
                    } else if matches!(self.marker, Marker::Negate) {
                        self.is_resize_neg(self.operator.len());
                        self.negations[self.operator.len()] = Negate::Record;
                        self.negate = Negate::Init;
                    } else if matches!(self.marker, Marker::Number | Marker::Sci) {
                        let ctx = &self.context;
                        self.numbers.push(extract(bytes, ctx, locat, index)?);
                        self.eval_power_first()?;
                        self.implicit_mul();
                    }
                    locat = index + 1;
                    self.bracket += 1;
                    self.marker = Marker::LParen;
                    self.operator.push(ch);
                    continue;
                },
                ch @ b')' | ch @ b',' => {
                    if matches!(self.state, State::Custom) {
                        if matches!(self.marker, Marker::Number) {
                            let err = "Parameters cannot start with a number";
                            return Err(CalcError::CustomAt((index+1, err)));
                        } else {
                            if ch == b')' {
                                if let Some(name) = function {
                                    let params = &bytes[locat..index];
                                    if let Some(val) = self.environ.functions.get_mut(name) {
                                        val.params = params.split(|&b| b == b',')
                                            .map(Arc::from).collect();
                                        self.marker = Marker::RParen;
                                    } else {
                                        let err = "Custom function name not found.";
                                        return Err(CalcError::CustomAt((index+1, err)));
                                    }
                                } else {
                                    let err = "Invalid custom expression.";
                                    return Err(CalcError::CustomAt((index+1, err)));
                                }
                            } else {
                                self.marker = Marker::Comma;
                            }
                            continue;
                        }
                    } else if matches!(self.state, State::Operator | State::Initial) {
                        if let Some(break_res) = self.dispatch_operand(
                            bytes, params, locat, index
                        )? { return Ok(break_res); }
                    }
                    if matches!(self.state, State::Operand) {
                        if self.bracket > 0 {
                            while self.operator.last() != Some(&b'(') {
                                if let Some(op) = self.operator.pop() {
                                    let mut value = op.computing(self)?;
                                    self.apply_power_negation(op, &mut value);
                                    self.numbers.push(value);
                                }
                            }
                            if ch == b',' {
                                let increment = self.parameter[self.bracket].map(|v| v + 1);
                                self.parameter[self.bracket] = increment;
                                self.state = State::Initial;
                                self.marker = Marker::Comma;
                                locat = index + 1;
                                continue;
                            }
                            if matches!(self.marker, Marker::Func | Marker::Cond | Marker::Bifn(_)) {
                                self.operator.pop().ok_or(CalcError::StackError)?;
                                let mut func_val = self.numbers.pop().ok_or(CalcError::StackError)?;
                                self.apply_unary_minus(&mut func_val);
                                self.numbers.push(func_val);
                            } else if let Some(func) = self.custom_funcs[self.bracket].take() {
                                if self.parameter[self.bracket].take() == Some(func.params.len()) {
                                    let mut user_params: Vec<Float> = func.params.iter()
                                        .map(|_| self.numbers.pop().ok_or(CalcError::StackError))
                                        .collect::<Result<Vec<Float>, CalcError>>()?;
                                    user_params.reverse();  // Reverse to match the expected parameter order
                                    let params = ArgBind::from(user_params, func.params);
                                    let value = CustomFn::from(Arc::from(params), func.expression);
                                    let info = "Function data is empty.";
                                    match self.custom_items.last_mut() {
                                        Some(CustomItem::Func(fun)) => fun.locat += index,
                                        Some(_) => { return Err(CalcError::CustomAt((index+1, info))) },
                                        None => self.locat += index,
                                    }
                                    self.custom_items.push(CustomItem::Func(value));
                                    self.state = State::Initial;
                                    self.marker = Marker::Init;
                                    return Ok(Flow::Break);
                                } else {
                                    let num = func.params.len();
                                    return Err(CalcError::FuncArityMismatch((index+1, num)));
                                }
                            } else if let Some(func) = self.function[self.bracket].0.take() {
                                if self.parameter[self.bracket].take() == Some(1) {
                                    self.operator.pop().ok_or(CalcError::StackError)?;
                                    let value = self.numbers.pop().ok_or(CalcError::StackError)?;
                                    let mut func_val = func(value, &mut scratch, &self.context, index)?;
                                    self.apply_unary_minus(&mut func_val);
                                    self.numbers.push(func_val);
                                } else {
                                    return Err(CalcError::FuncArityMismatch((index+1, 1)));
                                }
                            } else if let Some(func) = self.function[self.bracket].1.take() {
                                if self.parameter[self.bracket].take() == Some(2) {
                                    self.operator.pop().ok_or(CalcError::StackError)?;
                                    let value2 = self.numbers.pop().ok_or(CalcError::StackError)?;
                                    let value1 = self.numbers.pop().ok_or(CalcError::StackError)?;
                                    let mut func_val = func(value1, &value2, &mut scratch, &self.context, index)?;
                                    self.apply_unary_minus(&mut func_val);
                                    self.numbers.push(func_val);
                                } else {
                                    return Err(CalcError::FuncArityMismatch((index+1, 2)));
                                }
                            } else {
                                self.operator.pop().ok_or(CalcError::StackError)?;
                            }
                            let len = self.operator.len();
                            if matches!(self.negations[len], Negate::Record) {
                                let value = self.numbers.last_mut()
                                    .ok_or(CalcError::StackError)?;
                                self.negations[len] = Negate::Init;
                                value.neg_assign();
                            }
                            locat = index + 1;
                            self.marker = Marker::RParen;
                            self.bracket -= 1;
                            continue;
                        } else {
                            let err = "Expected opening parenthesis '('";
                            return Err(CalcError::CustomAt((index+1, err)));
                        }
                    } else {
                        return Err(CalcError::SyntaxError(index+1));
                    }
                },
                ch @ b'@' | ch @ b'$' => {
                    if !matches!(self.marker, Marker::Init) {
                        let err = "Custom prefix must be empty";
                        return Err(CalcError::CustomAt((index+1, err)));
                    } else {
                        self.state = State::Custom;
                        if ch == b'$' { action = Mutability::Mutable };
                        locat = index + 1;
                        continue;
                    }
                },
                b'=' => {
                    if matches!(self.state, State::Custom) {
                        if matches!(self.marker, Marker::RParen) {
                            expression = Some(&bytes[index+1..]);
                            break;
                        } else if matches!(self.marker, Marker::Char) {
                            let name = &bytes[locat..index];
                            let find = self.has_variable(name);
                            if matches!(action, Mutability::Immutable) && find {
                                let err = "Variable name already exists.";
                                return Err(CalcError::CustomAt((index, err)));
                            } else if find {
                                let old = self.environ.variables.insert(name.to_vec(), VarEntry::Unset);
                                self.environ.var_revert.insert(name.to_vec(), old.unwrap());
                            } else {
                                self.environ.variables.insert(name.to_vec(), VarEntry::Unset);
                            }
                            variable = Some(name);
                            expression = Some(&bytes[index+1..]);
                            break;
                        } else {
                            return Err(CalcError::SyntaxError(index));
                        }
                    } else if bytes.len() > index+2 && matches!(&bytes[index..index+2], b"==") {
                        if matches!(self.state, State::Operator | State::Initial) {
                            if let Some(break_res) = self.dispatch_operand(
                                bytes, params, locat, index
                            )? { return Ok(break_res); }
                        }
                        self.marker = Marker::Cond;
                        locat = index;
                        continue;
                    } else if matches!(self.marker, Marker::Cond) {
                        let operator = &bytes[locat..index+1];
                        let cmp_op = match operator {
                            b"<=" => Some(CmpOp::Le), b">=" => Some(CmpOp::Ge),
                            b"==" => Some(CmpOp::Eq), b"!=" => Some(CmpOp::Ne),
                            _ => None,
                        };
                        let mut branch = Branch::new(self.context.prec);
                        let numbers = self.numbers.pop().ok_or(CalcError::StackError)?;
                        branch.operator = cmp_op;
                        branch.lhs_value = numbers;
                        cond = Some(branch);
                        self.operator.push(b'&');
                        self.state = State::Initial;
                        self.marker = Marker::Cond;
                        locat = index + 1;
                        continue;
                    } else {
                        return self.finish(bytes, params, locat, index);
                    }
                },
                b'?' => {
                    if matches!(self.state, State::Custom) {
                        let err = "Custom name conflicts with conditional operator.";
                        return Err(CalcError::CustomAt((index+1, err)));
                    } else if let Some(cond) = &cond {
                        if cond.operator.is_none() {
                            return Err(CalcError::SyntaxError(index+1));
                        } else if matches!(self.state, State::Operator | State::Initial) {
                            if let Some(break_res) = self.dispatch_operand(
                                bytes, params, locat, index
                            )? { return Ok(break_res); }
                            while self.operator.last() != Some(&b'&') {
                                if let Some(op) = self.operator.pop() {
                                    let mut value = op.computing(self)?;
                                    self.apply_power_negation(op, &mut value);
                                    self.numbers.push(value);
                                }
                            }
                            self.state = State::Operand;
                            self.operator.pop();
                        }
                    }
                    if matches!(self.state, State::Operand) {
                        let cond_len: usize;
                        let cond_tail = &bytes[index+1..];
                        let cond_end = find_rparen(cond_tail);
                        let (lhs_expr, rhs_expr): (Arc<[u8]>, Arc<[u8]>);
                        if bytes.len() > index+2 && matches!(&bytes[index..index+2], b"?(") {
                            let lhs_tail = &bytes[index+2..];
                            let lhs_end = find_rparen(lhs_tail);
                            let lhs_len: usize;
                            if let Some(end) = lhs_end {
                                lhs_len = index+2+end;
                                lhs_expr = Arc::from(&lhs_tail[..end]);
                            } else {
                                return Err(CalcError::SyntaxError(index+1));
                            }
                            if bytes.len() > lhs_len+2 && matches!(&bytes[lhs_len..lhs_len+2], b"):") {
                                rhs_expr = if let Some(end) = cond_end {
                                    cond_len = index+1+end;
                                    Arc::from(&bytes[lhs_len+2..cond_len])
                                } else {
                                    cond_len = bytes.len();
                                    Arc::from(&bytes[lhs_len+2..])
                                };
                            } else {
                                return Err(CalcError::SyntaxError(index+1));
                            }
                        } else {
                            let exprs = if let Some(end) = cond_end {
                                cond_len = index+1+end; &cond_tail[..end]
                            } else { cond_len = bytes.len(); cond_tail };
                            if let Some(end) = exprs.iter().position(|x| *x == b':') {
                                lhs_expr = Arc::from(&exprs[..end]);
                                rhs_expr = Arc::from(&exprs[end+1..]);
                            } else {
                                return Err(CalcError::SyntaxError(index+1));
                            }
                        }
                        if let Some(branch) = &mut cond {
                            branch.lhs_expr = Some(lhs_expr);
                            branch.rhs_value = self.numbers.pop()
                                .ok_or(CalcError::StackError)?;
                            branch.rhs_expr = Some(rhs_expr);
                        } else {
                            return Err(CalcError::SyntaxError(index+1));
                        }
                        self.mark_cond_scope(bytes, cond_len, index)?;
                        self.custom_items.push(CustomItem::Cond(cond));
                        self.state = State::Initial;
                        self.marker = Marker::Init;
                        return Ok(Flow::Break);
                    } else {
                        return Err(CalcError::SyntaxError(index+1));
                    }
                },
                b':' => {
                    if matches!(action, Mutability::Mutable) {
                        let del_name = &bytes[index+1..];
                        let del_type = &bytes[locat..index];
                        if matches!(del_type, b"var") {
                            if self.environ.variables.remove(del_name).is_some() {
                                self.environ.var_revert.remove(del_name);
                                let key = str::from_utf8(del_name).unwrap();
                                let info = format!("Removed variable ${}", key);
                                self.reset(); return Ok(Flow::Info(info));
                            } else {
                                return Err(CalcError::UndefinedVariable((index, bytes.len())));
                            }
                        } else if matches!(del_type, b"fn" | b"fun" | b"func") {
                            if self.environ.functions.remove(del_name).is_some() {
                                self.environ.fun_revert.remove(del_name);
                                let key = str::from_utf8(del_name).unwrap();
                                let info = format!("Removed function ${}()", key);
                                self.reset(); return Ok(Flow::Info(info));
                            } else {
                                return Err(CalcError::UndefinedFunction((index, bytes.len())));
                            }
                        } else {
                            let err = "Undefined deletion type";
                            return Err(CalcError::CustomAt((index, err)));
                        }
                    } else {
                        let err = "Only the $ prefix allows remove operations";
                        return Err(CalcError::CustomAt((index, err)));
                    }
                },
                ch @ b'P' | ch @ b'Y' | ch @ b'G' | ch @ b'L' | ch @ b'E' => {
                    if matches!(self.state, State::Custom) {
                        let err = "Custom name conflict with constants.";
                        return Err(CalcError::CustomAt((index+1, err)));
                    } else if matches!(self.marker, Marker::RParen | Marker::Const | Marker::Fact) {
                        self.eval_power_first()?;
                        self.implicit_mul();
                    }
                    let mut constant = match ch {
                        b'P' => Float::with_val(self.context.prec, &Constant::Pi),
                        b'Y' => Float::with_val(self.context.prec, &Constant::Euler),
                        b'G' => Float::with_val(self.context.prec, &Constant::Catalan),
                        b'L' => Float::with_val(self.context.prec, &Constant::Log2),
                        b'E' => Float::with_val(self.context.prec, 1.0).exp(),
                        _ => return Err(CalcError::UnknownError)
                    };
                    if !matches!(self.marker, Marker::Char) {
                        if matches!(self.marker, Marker::Negate) {
                            constant.neg_assign();
                        } else if matches!(self.marker, Marker::Number | Marker::Sci) {
                            let ctx = &self.context;
                            self.numbers.push(extract(bytes, ctx, locat, index)?);
                            self.eval_power_first()?;
                            self.implicit_mul();
                        }
                        self.numbers.push(constant);
                        self.state = State::Operand;
                        self.marker = Marker::Const;
                        locat = index + 1;
                        continue;
                    } else {
                        return Err(CalcError::SyntaxError(index+1));
                    }
                },
                _ => return Err(CalcError::UndefinedSymbol(index+1)),
            }
        }
        if matches!(self.state, State::Custom) {
            if let None = expression {
                let err = "Invalid custom expression.";
                Err(CalcError::CustomAt((bytes.len(), err)))
            } else if let Some(name) = variable {
                let var = expression.unwrap();
                let user_val = match extract(var, &self.context, 0, var.len()) {
                    Ok(val) => VarEntry::Value(val),
                    Err(_) => VarEntry::Expr(Arc::from(var)),
                };
                if let Some(value) = self.environ.variables.get_mut(name) {
                    *value = user_val; self.reset();
                    return Ok(Flow::Verify(("variable", Arc::from(name))));
                } else {
                    let err = "Custom variable name not found.";
                    return Err(CalcError::CustomAt((bytes.len(), err)));
                }
            } else if let Some(name) = function {
                let func = expression.unwrap();
                let exprs: Vec<Bytes> = func.split(|&b| b == b'|')
                    .map(Arc::from).collect();
                if exprs.len() != 2 {
                    self.environ.functions.remove(name);
                    let err = "Custom functions require a verification case.";
                    if let Some(rollback) = self.environ.fun_revert.remove(name) {
                        self.environ.functions.insert(name.to_vec(), rollback);
                    } return Err(CalcError::CustomAt((bytes.len(), err)));
                }
                let (expr, info) = (exprs[0].clone(), exprs[1].clone());
                if let Some(value) = self.environ.functions.get_mut(name) {
                    value.expression = expr; self.reset();
                    let name_info = [name, info.as_ref()].join(&b'|');
                    return Ok(Flow::Verify(("function", Arc::from(name_info))));
                } else {
                    let err = "Custom function name not found.";
                    return Err(CalcError::CustomAt((bytes.len(), err)));
                }
            } else {
                let err = "Undeclared variable or function";
                Err(CalcError::CustomAt((bytes.len(), err)))
            }
        } else {
            self.finish(bytes, params, locat, bytes.len())
        }
    }

    /// Inserts or overwrites a variable with a direct `Float` value and returns the previous entry, if any.
    pub fn replace_variable<S: AsRef<[u8]>>(
        &mut self, name: S, value: Float,
    ) -> Option<VarEntry> {
        let key = name.as_ref().to_vec();
        self.environ.variables.insert(key, VarEntry::Value(value))
    }

    /// Defines a new variable with a direct `Float` value if `name` is not already present.
    pub fn set_variable<S: AsRef<[u8]>>(
        &mut self, name: S, value: Float,
    ) -> Result<Option<VarEntry>, CalcError> {
        if !self.has_variable(name.as_ref()) {
            Ok(self.replace_variable(name, value))
        } else {
            let err = "Variable name already exists.";
            Err(CalcError::Custom(err))
        }
    }

    /// Inserts or overwrites a variable from an expression or literal and validates expression evaluation.
    pub fn replace_variable_expr<S: AsRef<[u8]>>(
        &mut self, name: S, expr: S,
    ) -> Result<Flow, CalcError> {
        let expr = expr.as_ref();
        let user_val = match extract(expr, &self.context, 0, expr.len()) {
            Ok(val) => VarEntry::Value(val),
            Err(_) => VarEntry::Expr(Arc::from(expr)),
        };
        let key = name.as_ref();
        let old = self.environ.variables.insert(key.to_vec(), user_val);
        if let Some(value) = self.environ.variables.get(key) {
            if let VarEntry::Expr(_) = value {
                let result = self.parse(name.as_ref()).map_err(|error| {
                    self.remove_variable(key); if let Some(rollback) = old {
                        self.environ.variables.insert(key.to_vec(), rollback);
                    } self.reset(); error });
                return result.map(|result| { if let Flow::Value(_) = result {
                    let var = str::from_utf8(key).unwrap();
                    Flow::Info(format!("Custom variable stored and validated: {}", var))
                } else { result } });
            } else if let VarEntry::Value(val) = value {
                return Ok(Flow::Value(val.to_owned()));
            }
        }
        let err = "Custom variable failed";
        Err(CalcError::Custom(err))
    }

    /// Defines a new expression or literal variable if `name` is not already present.
    pub fn set_variable_expr<S: AsRef<[u8]>>(
        &mut self, name: S, expr: S,
    ) -> Result<Flow, CalcError> {
        if !self.has_variable(name.as_ref()) {
            self.replace_variable_expr(&name, &expr)
        } else {
            let err = "Variable name already exists.";
            Err(CalcError::Custom(err))
        }
    }

    /// Inserts or overwrites a custom function and validates it with test arguments.
    pub fn replace_function<S: AsRef<[u8]>>(
        &mut self, name: S, params: &[&str], args: &[f64], expr: S,
    ) -> Result<Flow, CalcError> {
        if params.len() == args.len() {
            let func_name = name.as_ref();
            let args = args.iter().map(|x| x.to_string()).collect::<Vec<String>>().join(",");
            let params = params.iter().map(|s| Arc::<[u8]>::from(s.as_bytes())).collect::<Vec<Bytes>>();
            let func = FuncEntry::from(params, Arc::from(expr.as_ref()));
            let old = self.environ.functions.insert(func_name.to_vec(), func);
            let verify = format!("{}({})", str::from_utf8(func_name).unwrap(), args);
            let result = self.parse(verify.as_ref()).map_err(|error| {
                self.remove_function(func_name); if let Some(rollback) = old {
                    self.environ.functions.insert(func_name.to_vec(), rollback);
                } self.reset(); error });
            result.map(|result| { if let Flow::Value(_) = result {
                Flow::Info(format!("Custom function stored and validated: {}", verify))
            } else { result } })
        } else {
            let err = "Argument count mismatch";
            Err(CalcError::Custom(err))
        }
    }

    /// Defines a new custom function if `name` is not already present.
    pub fn define_function<S: AsRef<[u8]>>(
        &mut self, name: S, params: &[&str], args: &[f64], expr: S,
    ) -> Result<Flow, CalcError> {
        if !self.has_function(name.as_ref()) {
            self.replace_function(&name, params, args, &expr)
        } else {
            let err = "Function name already exists.";
            Err(CalcError::Custom(err))
        }
    }

    /// Evaluates an expression after optionally stripping ASCII whitespace, resetting state on error.
    pub fn eval<S: AsRef<[u8]>>(&mut self, expr: S) -> Result<Flow, CalcError> {
        let vec_expr: Vec<u8>;
        let new_expr = if self.filter {
            vec_expr = expr.as_ref().iter().copied()
                .filter(|&b| !b.is_ascii_whitespace()).collect();
            vec_expr.as_ref() } else { expr.as_ref() };
        self.parse(new_expr).map_err(|error| {
            self.reset(); error
        })
    }

    /// Evaluates an expression with maximum precision enabled and formats numeric output to `digits` decimal places.
    pub fn eval_round<S: AsRef<[u8]>>(
        &mut self, expr: S, digits: Option<u32>
    ) -> Result<String, CalcError> {
        self.context.set_enable_max();
        match self.eval(expr) {
            Ok(flow) => match flow {
                Flow::Value(val) => Ok(val.to_round(digits)?),
                Flow::Info(info) => Ok(info),
                _ => Err(CalcError::UnknownError),
            },
            Err(err) => Err(err),
        }
    }
}