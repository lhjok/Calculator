use std::cmp::max;
use std::error::Error;
use std::collections::HashMap;
use std::fmt::{
    Display, Formatter,
    Result as FmtResult,
};
use rug::float::Constant;
use rug::{ Assign, Float };
use rug::ops::{ Pow, NegAssign };
use phf::phf_map;
use phf::Map;

#[derive(Clone)]
enum Marker {
    Init,
    Oper,
    Fact,
    Const,
    Number,
    NegSub,
    LParen,
    RParen,
    Comma,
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
enum NegPos {
    Init,
    Record,
    Read,
}

#[derive(Clone)]
pub enum ResVal {
    Finish,
    Value(Float),
    Verify((&'static str, String)),
    Info(String),
    Break,
}

#[derive(Clone)]
enum UserVal {
    Value(Float),
    Expr(String),
    None,
}

#[derive(Clone)]
enum UserCustom {
    Vars(UserVariable),
    Func(UserFunction),
}

#[derive(Clone)]
enum Action {
    Insert,
    Modify,
}

#[derive(Clone, Debug)]
pub enum CalcError {
    /// Division by zero or modulo by zero.
    DivideByZero,
    /// An internal engine error that shouldn't normally be reached.
    UnknownError,
    /// A generic container for custom error strings.
    Custom(&'static str),
    /// The character is not recognized as a valid operator or command.
    UnknownOperator,
    /// General syntax or structural error in the expression (e.g., unexpected token or missing operand).
    ExpressionError(usize),
    /// Unmatched or unbalanced parentheses (`(` or `)`) in the expression.
    UnmatchedParentheses(usize),
    /// The input value is outside the function's domain (e.g., `ln(-1)`).
    ParameterError((usize, String)),
    /// The specified function name does not exist.
    FunctionUndefined((usize, usize)),
    /// The specified function name does not exist.
    VariablesUndefined((usize, usize)),
    /// Failed to parse a string literal into a valid floating-point number.
    InvalidNumber((usize, usize)),
    /// The character is not a recognized operator.
    OperatorUndefined(usize),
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
            CalcError::ParameterError((locat, error)) => write!(f, "{} Column {}", error, locat),
            CalcError::ExpressionError(locat) => write!(f, "Expression Error: Column {}", locat),
            CalcError::UnmatchedParentheses(number) => write!(f, "Unmatched Parentheses: {} unmatched", number),
            CalcError::FunctionUndefined((l, i)) => write!(f, "Function Undefined: Columns {}-{}", l, i),
            CalcError::VariablesUndefined((l, i)) => write!(f, "Variables Undefined: Columns {}-{}", l, i),
            CalcError::OperatorUndefined(locat) => write!(f, "Operator Undefined: Column {}", locat),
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
        let err = "Ln Requires Param > 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.ln().accuracy(ctx) },
    b"exp" => |v, _, ctx, _| v.exp().accuracy(ctx),
    b"exp2" => |v, _, ctx, _| v.exp2().accuracy(ctx),
    b"exp10" => |v, _, ctx, _| v.exp10().accuracy(ctx),
    b"trunc" => |v, _, ctx, _| v.trunc().accuracy(ctx),
    b"zeta" => |v, _, ctx, n| if v == 1.0 {
        let err = "Zeta Requires Param ≠ 1".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.zeta().accuracy(ctx) },
    b"gamma" => |v, f, ctx, n| if v <= 0.0 && is_integer(&v, f) {
        let err = "Gamma Requires Param > 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.gamma().accuracy(ctx) },
    b"digamma" => |v, f, ctx, n| if v <= 0.0 && is_integer(&v, f) {
        let err = "DiGamma Requires Param > 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.digamma().accuracy(ctx) },
    b"eint" => |v, _, ctx, n| if v == 0.0 {
        let err = "Eint Requires Param ≠ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.eint().accuracy(ctx) },
    b"log2" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Log2 Requires Param > 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.log2().accuracy(ctx) },
    b"log10" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Log10 Requires Param > 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.log10().accuracy(ctx) },
    b"cos" => |v, _, ctx, _| v.cos().accuracy(ctx),
    b"sin" => |v, _, ctx, _| v.sin().accuracy(ctx),
    b"tan" => |v, _, ctx, _| v.tan().accuracy(ctx),
    b"sec" => |v, _, ctx, _| v.sec().accuracy(ctx),
    b"csc" => |v, _, ctx, n| if v == 0.0 {
        let err = "Csc Requires Param ≠ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.csc().accuracy(ctx) },
    b"cot" => |v, _, ctx, n| if v == 0.0 {
        let err = "Cot Requires Param ≠ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.cot().accuracy(ctx) },
    b"cosh" => |v, _, ctx, _| v.cosh().accuracy(ctx),
    b"sinh" => |v, _, ctx, _| v.sinh().accuracy(ctx),
    b"tanh" => |v, _, ctx, _| v.tanh().accuracy(ctx),
    b"ceil" => |v, _, ctx, _| v.ceil().accuracy(ctx),
    b"signum" => |v, _, ctx, _| v.signum().accuracy(ctx),
    b"floor" => |v, _, ctx, _| v.floor().accuracy(ctx),
    b"fract" => |v, _, ctx, _| v.fract().accuracy(ctx),
    b"ln_gamma" => |v, _, ctx, n| if v <= 0.0 {
        let err = "LnGamma Requires Param > 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.ln_gamma().accuracy(ctx) },
    b"j0" => |v, _, ctx, _| v.j0().accuracy(ctx),
    b"j1" => |v, _, ctx, _| v.j1().accuracy(ctx),
    b"y0" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Y0 Requires Param > 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.y0().accuracy(ctx) },
    b"y1" => |v, _, ctx, n| if v <= 0.0 {
        let err = "Y1 Requires Param > 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.y1().accuracy(ctx) },
    b"square" => |v, _, ctx, _| v.square().accuracy(ctx),
    b"recip" => |v, _, ctx, n| if v == 0.0 {
        let err = "Recip Requires Param ≠ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.recip().accuracy(ctx) },
    b"csch" => |v, _, ctx, n| if v == 0.0 {
        let err = "Csch Requires Param ≠ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.csch().accuracy(ctx) },
    b"sech" => |v, _, ctx, _| v.sech().accuracy(ctx),
    b"coth" => |v, _, ctx, n| if v == 0.0 {
        let err = "Coth Requires Param ≠ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.coth().accuracy(ctx) },
    b"acos" => |v, _, ctx, n| if v < -1.0 || v > 1.0 {
        let err = "Acos Requires Param ≥ -1 and ≤ 1".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.acos().accuracy(ctx) },
    b"asin" => |v, _, ctx, n| if v < -1.0 || v > 1.0 {
        let err = "Asin Requires Param ≥ -1 and ≤ 1".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.asin().accuracy(ctx) },
    b"atan" => |v, _, ctx, _| v.atan().accuracy(ctx),
    b"acosh" => |v, _, ctx, n| if v < 1.0 {
        let err = "Acosh Requires Param ≥ 1".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.acosh().accuracy(ctx) },
    b"asinh" => |v, _, ctx, _| v.asinh().accuracy(ctx),
    b"atanh" => |v, _, ctx, n| if v <= -1.0 || v >= 1.0 {
        let err = "Atanh Requires Param > -1 and < 1".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.atanh().accuracy(ctx) },
    b"cbrt" => |v, _, ctx, _| v.cbrt().accuracy(ctx),
    b"sqrt" => |v, _, ctx, n| if v < 0.0 {
        let err = "Sqrt Requires Param ≥ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v.sqrt().accuracy(ctx) },
    b"fac" => |v, f, ctx, n| if v < 0.0 || !is_integer(&v, f) {
        let err = "Factorial Requires Param Non-negative Integer".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else {
        let to_u32 = v.to_u32_saturating().ok_or(CalcError::UnknownError)?;
        let max_allowed = std::cmp::min(10000, 100+((ctx.prec/64)*100));
        if to_u32 < max_allowed {
            let fac = Float::factorial(to_u32);
            Float::with_val(ctx.prec, fac).accuracy(ctx)
        } else {
            let err = format!("Factorial Requires Expected Param < {}", max_allowed);
            Err(CalcError::ParameterError((n, err)))
        }
    },
};

/// Type alias for a two-parameter mathematical function.
type MathFn2 = fn(Float, &Float, &mut Float, &Context, usize) -> Result<Float, CalcError>;
static MATH2: Map<&'static [u8], MathFn2> = phf_map! {
    b"sinu" => |v1, v2, f, ctx, n| if *v2 < 0.0 || !is_integer(&v2, f) {
        let err = "SinU Requires Param2 Non-negative Integer".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else {
        let to_u32 = v2.to_u32_saturating().ok_or(CalcError::UnknownError)?;
        v1.sin_u(to_u32).accuracy(ctx)
    },
    b"tanu" => |v1, v2, f, ctx, n| if *v2 < 0.0 || !is_integer(&v2, f) {
        let err = "TanU Requires Param2 Non-negative Integer".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else {
        let to_u32 = v2.to_u32_saturating().ok_or(CalcError::UnknownError)?;
        v1.tan_u(to_u32).accuracy(ctx)
    },
    b"gamma_inc" => |v1, v2, _, ctx, n| if v1 <= 0.0 || *v2 < 0.0 {
        let err = "GammaInc Requires Param1 > 0 and Param2 ≥ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v1.gamma_inc(v2).accuracy(ctx) },
    b"remainder" | b"fmod" | b"rem" => |v1, v2, _, ctx, n| if *v2 == 0.0 {
        let err = "Remainder Requires Param2 ≠ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v1.remainder(v2).accuracy(ctx) },
    b"agm" => |v1, v2, _, ctx, n| if v1 < 0.0 || *v2 < 0.0 {
        let err = "Agm Requires Param(1 and 2) ≥ 0".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else { v1.agm(v2).accuracy(ctx) },
    b"max" => |v1, v2, _, ctx, _| v1.max(v2).accuracy(ctx),
    b"min" => |v1, v2, _, ctx, _| v1.min(v2).accuracy(ctx),
    b"atan2" => |v1, v2, _, ctx, _| v1.atan2(v2).accuracy(ctx),
    b"positive_diff" => |v1, v2, _, ctx, _| v1.positive_diff(v2).accuracy(ctx),
    b"copysign" => |v1, v2, _, ctx, _| v1.copysign(v2).accuracy(ctx),
    b"hypot" => |v1, v2, _, ctx, _| v1.hypot(v2).accuracy(ctx),
    b"pow" => |v1, v2, _, ctx, _| v1.pow(v2).accuracy(ctx),
    b"root" => |v1, v2, f, ctx, n| if *v2 <= 0.0 || !is_integer(&v2, f) {
        let err = "Root Requires Param2 > 0 and Non-negative Integer".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else {
        let to_u32 = v2.to_u32_saturating().ok_or(CalcError::UnknownError)?;
        v1.root(to_u32).accuracy(ctx)
    },
    b"rooti" => |v1, v2, f, ctx, n| if *v2 == 0.0 || !is_integer(&v2, f) {
        let err = "RootI Requires Param2 ≠ 0 and Exact Integer".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else {
        let to_i32 = v2.to_i32_saturating().ok_or(CalcError::UnknownError)?;
        v1.root_i(to_i32).accuracy(ctx)
    },
    b"jn" => |v1, v2, f, ctx, n| if !is_integer(&v2, f) {
        let err = "Jn Requires Param2 Exact Integer".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else {
        let to_i32 = v2.to_i32_saturating().ok_or(CalcError::UnknownError)?;
        v1.jn(to_i32).accuracy(ctx)
    },
    b"yn" => |v1, v2, f, ctx, n| if v1 <= 0.0 || !is_integer(&v2, f) {
        let err = "Yn Requires Param1 > 0 and Param2 Exact Integer".to_owned();
        Err(CalcError::ParameterError((n, err)))
    } else {
        let to_i32 = v2.to_i32_saturating().ok_or(CalcError::UnknownError)?;
        v1.yn(to_i32).accuracy(ctx)
    },
};

#[derive(Clone)]
struct FuncParams {
    args: Vec<Float>,
    params: Vec<String>,
}

#[derive(Clone)]
struct UserFunction {
    locat: usize,
    params: FuncParams,
    expression: String,
}

#[derive(Clone)]
struct UserVariable {
    locat: usize,
    expression: String,
}

#[derive(Clone)]
struct DefFunction {
    params: Vec<String>,
    expression: String,
}

#[derive(Clone)]
struct Environment {
    variables: HashMap<String, UserVal>,
    functions: HashMap<String, DefFunction>,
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
    negative: Vec<NegPos>,
    user_custom: Vec<UserCustom>,
    function: Vec<(Option<MathFn1>, Option<MathFn2>)>,
    def_function: Vec<Option<DefFunction>>,
    parameter: Vec<Option<usize>>,
    numbers: Vec<Float>,
    neg_state: NegPos,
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
        let result = String::from_utf8(buf)
            .map_err(|_| CalcError::UnknownError)?;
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
        let result = String::from_utf8(final_vec)
            .map_err(|_| CalcError::UnknownError)?;
        Ok(result)
    }
}

impl DefFunction {
    fn new() -> Self {
        Self {
            params: Vec::new(),
            expression: String::new(),
        }
    }
}

impl FuncParams {
    fn from(args: Vec<Float>, params: Vec<String>) -> Self {
        Self { args, params }
    }
}

impl UserFunction {
    fn from(params: FuncParams, expr: String) -> Self {
        Self {
            locat: 0, params,
            expression: expr,
        }
    }
}

impl UserVariable {
    fn from(expression: String) -> Self {
        Self { locat: 0, expression }
    }
}

impl Environment {
    fn new() -> Self {
        Self {
            variables: HashMap::new(),
            functions: HashMap::new(),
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
            marker: Marker::Init,
            state: State::Initial,
            environ: Environment::new(),
            context: Context::new(prec),
            numbers: Vec::with_capacity(96),
            operator: Vec::with_capacity(64),
            user_custom: Vec::with_capacity(64),
            negative: vec![NegPos::Init; 64],
            function: vec![(None, None); 32],
            def_function: vec![None; 32],
            parameter: vec![None; 32],
            neg_state: NegPos::Init,
            filter: false,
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
        self.numbers = Vec::with_capacity(size.max(96)); self
    }

    /// Pre-allocates capacity for the operator stack to avoid frequent reallocations.
    pub fn set_operator_size(&mut self, size: usize) -> &mut Self {
        self.operator = Vec::with_capacity(size.max(64));
        self.user_custom = Vec::with_capacity(size.max(64));
        self.negative = vec![NegPos::Init; size.max(64)]; self
    }

    /// Resizes and initializes the function and parameter storage vectors to the specified size.
    pub fn set_function_size(&mut self, size: usize) -> &mut Self {
        self.def_function = vec![None; size.max(32)];
        self.function = vec![(None, None); size.max(32)];
        self.parameter = vec![None; size.max(32)]; self
    }

    fn reset(&mut self) {
        self.numbers.clear();
        self.user_custom.clear();
        self.state = State::Initial;
        self.context.set_disable_max();
        self.function.fill((None, None));
        self.negative.fill(NegPos::Init);
        self.neg_state = NegPos::Init;
        self.marker = Marker::Init;
        self.def_function.fill(None);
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
        if let Some(negpos) = self.negative.get(len) {
            if matches!(negpos, NegPos::Record) {
                self.negative[len] = NegPos::Init;
                value.neg_assign();
            }
        }
    }

    fn apply_power_negation(&mut self, op: u8, value: &mut Float) {
        let len = self.operator.len();
        if let Some(negpos) = self.negative.get(len) {
            if op == b'^' && matches!(negpos, NegPos::Read) {
                self.negative[len] = NegPos::Init;
                self.neg_state = NegPos::Init;
                value.neg_assign();
            }
        }
    }

    fn eval_power_first(&mut self) -> Result<(), CalcError> {
        while let Some(operator) = self.operator.last() {
            if operator.priority()? == 3 {
                if let Some(op) = self.operator.pop() {
                    let mut value = op.computing(self)?;
                    self.apply_power_negation(op, &mut value);
                    self.numbers.push(value);
                }
            } else {
                return Ok(());
            }
        } Ok(())
    }

    fn is_resize_neg(&mut self, target_idx: usize) {
        if target_idx >= self.negative.len() {
            let len = self.negative.len();
            self.negative.resize(target_idx+(len/2), NegPos::Init);
        }
    }

    fn is_resize_func(&mut self, target_idx: usize) {
        if target_idx >= self.function.len() {
            let len = self.function.len();
            self.def_function.resize(target_idx+(len/2), None);
            self.function.resize(target_idx+(len/2), (None, None));
            self.parameter.resize(target_idx+(len/2), None);
        }
    }

    fn finish(
        &mut self, expr: &[u8], params: Option<&FuncParams>,
        locat: usize, end_idx: usize,
    ) -> Result<ResVal, CalcError> {
        if matches!(self.marker, Marker::Init) {
            return Err(CalcError::EmptyExpression);
        } else if matches!(self.marker, Marker::NegSub | Marker::Oper) {
            return Err(CalcError::ExpressionError(end_idx));
        } else if self.bracket > 0 && self.user_custom.is_empty() {
            return Err(CalcError::UnmatchedParentheses(self.bracket));
        }
        if matches!(self.state, State::Operator | State::Initial) {
            if matches!(self.marker, Marker::Char) {
                let name = &expr[locat..end_idx];
                let key = String::from_utf8(name.to_vec()).unwrap();
                if let Some(param) = params {
                    if param.params.len() == param.args.len() {
                        let pos = param.params.iter().position(|x| x == &key);
                        let index = pos.ok_or(CalcError::UnknownError)?;
                        let value = param.args.get(index).ok_or(CalcError::UnknownError)?;
                        self.numbers.push(value.clone());
                        self.state = State::Operand;
                    } else {
                        let err = format!("Expects {} parameters", param.params.len());
                        return Err(CalcError::ParameterError((end_idx, err)));
                    }
                } else if let Some(value) = self.environ.variables.get(&key) {
                    if let UserVal::Value(val) = value {
                        self.numbers.push(val.clone());
                    } else if let UserVal::Expr(expr) = value {
                        if self.user_custom.is_empty() {
                            self.locat += end_idx;
                        } else {
                            let user = self.user_custom.last_mut().unwrap();
                            if let UserCustom::Vars(var) = user {
                                var.locat += end_idx;
                            } else {
                                let err = "Expected User-Defined Variable";
                                return Err(CalcError::Custom(err));
                            }
                        }
                        let value = UserVariable::from(expr.clone());
                        self.user_custom.push(UserCustom::Vars(value));
                        self.state = State::Initial;
                        self.marker = Marker::Init;
                        return Ok(ResVal::Break);
                    }
                } else {
                    return Err(CalcError::VariablesUndefined((locat, end_idx)));
                }
            } else if matches!(self.marker, Marker::Number) {
                self.numbers.push(extract(expr, &self.context, locat, end_idx)?);
                self.state = State::Operand;
            } else {
                return Err(CalcError::ExpressionError(end_idx));
            }
        }
        while !self.operator.is_empty() && self.operator.last() != Some(&b'(') {
            if let Some(op) = self.operator.pop() {
                let mut value = op.computing(self)?;
                self.apply_power_negation(op, &mut value);
                self.numbers.push(value);
            }
        }
        if self.user_custom.is_empty() {
            let result = self.numbers.pop()
                .ok_or(CalcError::StackError)?;
            self.reset(); Ok(ResVal::Value(result))
        } else {
            match self.user_custom.last().unwrap() {
                UserCustom::Func(_) => {
                    self.marker = Marker::Func;
                    Ok(ResVal::Finish)
                },
                UserCustom::Vars(_) => {
                    self.marker = Marker::Var;
                    Ok(ResVal::Finish)
                },
            }
        }
    }

    fn parse(&mut self, bytes: &[u8]) -> Result<ResVal, CalcError> {
        let mut verify: Option<String> = None;
        let mut info: Option<(&'static str, String)> = None;
        loop {
            if self.user_custom.is_empty() {
                let owned: Vec<u8>;
                let bytes: &[u8] = if verify.is_some() {
                    let is_func: Vec<String> = verify.clone().unwrap()
                        .split('|').map(str::to_string).collect();
                    owned = if is_func.len() == 2 {
                        is_func[1].clone().into_bytes()
                    } else { is_func[0].clone().into_bytes() };
                    owned.as_ref()
                } else {
                    &bytes[self.locat..]
                };
                match self.parse_scope(bytes, None) {
                    Ok(value) => match value {
                        ResVal::Break => if verify.is_some() {
                            verify = None;
                            continue;
                        },
                        ResVal::Verify(val) => {
                            verify = Some(val.1.clone());
                            info = Some(val);
                            continue;
                        },
                        _ => if let Some(v) = info {
                            let s = "created and validated:";
                            let is_func: Vec<String> = v.1.split('|')
                                .map(str::to_string).collect();
                            let name = if is_func.len() == 2 {
                                is_func[1].to_owned()
                            } else { is_func[0].to_owned() };
                            let info = format!("Custom {} {} {}", v.0, s, name);
                            return Ok(ResVal::Info(info));
                        } else {
                            return Ok(value);
                        },
                    },
                    Err(err) => if info.is_some() {
                        let info = info.clone().unwrap();
                        if info.0 == "variable" {
                            self.environ.variables.remove(&info.1);
                            return Err(err);
                        } else if info.0 == "function" {
                            let func: Vec<String> = info.1.split('|')
                                .map(str::to_string).collect();
                            self.environ.functions.remove(&func[0]);
                            return Err(err);
                        }
                    } else {
                        return Err(err);
                    },
                }
            } else if self.user_custom.len() > 0 {
                let custom = self.user_custom.last()
                    .ok_or(CalcError::StackError)?.clone();
                match custom {
                    UserCustom::Func(func) => {
                        let expression: &[u8] = func.expression.as_ref();
                        let bytes = &expression[func.locat..];
                        match self.parse_scope(bytes, Some(&func.params)) {
                            Ok(val) => if let ResVal::Break = val {
                                continue;
                            } else if let ResVal::Finish = val {
                                self.user_custom.pop();
                                continue;
                            },
                            Err(err) => return Err(err),
                        }
                    },
                    UserCustom::Vars(var) => {
                        let expression: &[u8] = var.expression.as_ref();
                        let bytes = &expression[var.locat..];
                        match self.parse_scope(bytes, None) {
                            Ok(val) => if let ResVal::Break = val {
                                continue;
                            } else if let ResVal::Finish = val {
                                self.user_custom.pop();
                                continue;
                            },
                            Err(err) => return Err(err),
                        }
                    },
                };
            }
        }
    }

    fn parse_scope(
        &mut self, bytes: &[u8], params: Option<&FuncParams>,
    ) -> Result<ResVal, CalcError> {
        let mut locat: usize = 0;
        let mut variable: Option<&[u8]> = None;
        let mut function: Option<&[u8]> = None;
        let mut expression: Option<&[u8]> = None;
        let mut action: Action = Action::Insert;
        let mut scratch = Float::new(self.context.prec);
        for (index, &valid) in bytes.iter().enumerate() {
            match valid {
                b'0'..=b'9' | b'.' => {
                    if matches!(self.marker, Marker::Char) {
                        continue;
                    } else if matches!(self.marker, Marker::Fact | Marker::Const) {
                        return Err(CalcError::ExpressionError(index+1));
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
                            return Err(CalcError::Custom(err));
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
                    if matches!(self.marker, Marker::NegSub) {
                        self.is_resize_neg(self.operator.len());
                        self.negative[self.operator.len()] = NegPos::Record;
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
                        return Err(CalcError::Custom(err));
                    } else if (ch == b'-' || ch == b'+') && matches!(self.marker, Marker::Sci) {
                        self.marker = Marker::Number; continue;
                    } else if matches!(self.marker, Marker::Sci) {
                        return Err(CalcError::InvalidNumber((locat, index)));
                    } else if ch == b'-' && matches!(self.marker, Marker::Init | Marker::LParen | Marker::Oper | Marker::Comma) {
                        self.marker = Marker::NegSub;
                        self.neg_state = NegPos::Record; continue;
                    } else if !matches!(self.marker, Marker::Number | Marker::RParen | Marker::Const | Marker::Fact | Marker::Char | Marker::Var) {
                        return Err(CalcError::ExpressionError(index+1));
                    }
                    if matches!(self.state, State::Operator | State::Initial) {
                        if matches!(self.marker, Marker::Char) {
                            let name = &bytes[locat..index];
                            let key = String::from_utf8(name.to_vec()).unwrap();
                            if let Some(param) = params {
                                if param.params.len() == param.args.len() {
                                    let pos = param.params.iter().position(|x| x == &key);
                                    let index = pos.ok_or(CalcError::UnknownError)?;
                                    let value = param.args.get(index).ok_or(CalcError::UnknownError)?;
                                    self.numbers.push(value.clone());
                                    self.state = State::Operand;
                                } else {
                                    let err = format!("Expects {} parameters", param.params.len());
                                    return Err(CalcError::ParameterError((index+1, err)));
                                }
                            } else if let Some(value) = self.environ.variables.get(&key) {
                                if let UserVal::Value(val) = value {
                                    self.numbers.push(val.clone());
                                    self.state = State::Operand;
                                } else if let UserVal::Expr(expr) = value {
                                    if self.user_custom.is_empty() {
                                        self.locat += index;
                                    } else {
                                        let user = self.user_custom.last_mut().unwrap();
                                        if let UserCustom::Vars(var) = user {
                                            var.locat += index;
                                        } else {
                                            let err = "Expected User-Defined Variable";
                                            return Err(CalcError::Custom(err));
                                        }
                                    }
                                    let value = UserVariable::from(expr.clone());
                                    self.user_custom.push(UserCustom::Vars(value));
                                    self.state = State::Initial;
                                    self.marker = Marker::Init;
                                    return Ok(ResVal::Break);
                                }
                            } else {
                                return Err(CalcError::VariablesUndefined((locat, index)));
                            }
                        } else if matches!(self.marker, Marker::Number) {
                            if ch == b'^' && matches!(self.neg_state, NegPos::Record) {
                                self.is_resize_neg(self.operator.len());
                                self.negative[self.operator.len()] = NegPos::Read;
                                self.neg_state = NegPos::Read; locat += 1;
                            } else if !matches!(self.neg_state, NegPos::Read) {
                                self.neg_state = NegPos::Init;
                            }
                            let ctx = &self.context;
                            self.numbers.push(extract(bytes, ctx, locat, index)?);
                            self.state = State::Operand;
                        } else {
                            return Err(CalcError::UnknownError);
                        }
                    }
                    while !self.operator.is_empty() && self.operator.last() != Some(&b'(') {
                        let mut curr_operator = ch.priority()?;
                        let operator = self.operator.last().unwrap();
                        let prev_operator = operator.priority()?;
                        if prev_operator == 3 && curr_operator == 3 {
                            curr_operator += 1; }
                        if prev_operator >= curr_operator {
                            if let Some(op) = self.operator.pop() {
                                let mut value = op.computing(self)?;
                                self.apply_power_negation(op, &mut value);
                                self.numbers.push(value);
                            }
                        } else {
                            break;
                        }
                    }
                    self.operator.push(ch);
                    self.state = State::Operator;
                    self.marker = Marker::Oper;
                    locat = index + 1;
                    continue;
                },
                b'!' => {
                    let func = MATH1.get(b"fac").unwrap();
                    if matches!(self.state, State::Custom) {
                        let err = "Custom name conflicts with factorial symbol.";
                        return Err(CalcError::Custom(err));
                    } else if matches!(self.state, State::Operand) {
                        let value = self.numbers.pop().ok_or(CalcError::StackError)?;
                        self.numbers.push(func(value, &mut scratch, &self.context, index)?);
                    } else if matches!(self.state, State::Operator | State::Initial) {
                        if matches!(self.marker, Marker::Char) {
                            let name = &bytes[locat..index];
                            let key = String::from_utf8(name.to_vec()).unwrap();
                            if let Some(param) = params {
                                if param.params.len() == param.args.len() {
                                    let pos = param.params.iter().position(|x| x == &key);
                                    let index = pos.ok_or(CalcError::UnknownError)?;
                                    let value = param.args.get(index).ok_or(CalcError::UnknownError)?;
                                    self.numbers.push(func(value.clone(), &mut scratch, &self.context, index)?);
                                } else {
                                    let err = format!("Expects {} parameters", param.params.len());
                                    return Err(CalcError::ParameterError((index+1, err)));
                                }
                            } else if let Some(value) = self.environ.variables.get(&key) {
                                if let UserVal::Value(val) = value {
                                    self.numbers.push(func(val.clone(), &mut scratch, &self.context, index)?);
                                } else if let UserVal::Expr(expr) = value {
                                    if self.user_custom.is_empty() {
                                        self.locat += index;
                                    } else {
                                        let user = self.user_custom.last_mut().unwrap();
                                        if let UserCustom::Vars(var) = user {
                                            var.locat += index;
                                        } else {
                                            let err = "Expected User-Defined Variable";
                                            return Err(CalcError::Custom(err));
                                        }
                                    }
                                    let value = UserVariable::from(expr.clone());
                                    self.user_custom.push(UserCustom::Vars(value));
                                    self.state = State::Initial;
                                    self.marker = Marker::Init;
                                    return Ok(ResVal::Break);
                                }
                            } else {
                                return Err(CalcError::VariablesUndefined((locat, index)));
                            }
                        } else if matches!(self.marker, Marker::Number) {
                            let value = extract(bytes, &self.context, locat, index)?;
                            self.numbers.push(func(value, &mut scratch, &self.context, index)?);
                        } else {
                            return Err(CalcError::ExpressionError(index+1));
                        }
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
                            let key = String::from_utf8(name.to_vec()).unwrap();
                            let find = self.environ.functions.get(&key).is_some();
                            if matches!(action, Action::Insert) && find {
                                let err = "Function name already exists.";
                                return Err(CalcError::Custom(err));
                            } else {
                                function = Some(name);
                                self.environ.functions.insert(key, DefFunction::new());
                                self.marker = Marker::LParen;
                                locat = index + 1;
                                continue;
                            }
                        } else {
                            return Err(CalcError::ExpressionError(index+1));
                        }
                    } else if matches!(self.marker, Marker::Char) {
                        self.neg_state = NegPos::Init;
                        let name = &bytes[locat..index];
                        let target_idx = self.bracket + 1;
                        self.is_resize_func(target_idx);
                        let key = String::from_utf8(name.to_vec()).unwrap();
                        if let Some(&func_ptr) = MATH1.get(name) {
                            self.function[target_idx] = (Some(func_ptr), None);
                            self.parameter[target_idx] = Some(1);
                        } else if let Some(&func_ptr) = MATH2.get(name) {
                            self.function[target_idx] = (None, Some(func_ptr));
                            self.parameter[target_idx] = Some(1);
                        } else if let Some(func) = self.environ.functions.get(&key) {
                            self.def_function[target_idx] = Some(func.clone());
                            self.parameter[target_idx] = Some(1);
                        } else{
                            return Err(CalcError::FunctionUndefined((locat, index)));
                        }
                    } else if matches!(self.marker, Marker::RParen | Marker::Const | Marker::Fact) {
                        self.eval_power_first()?;
                        self.implicit_mul();
                    } else if matches!(self.marker, Marker::NegSub) {
                        self.is_resize_neg(self.operator.len());
                        self.negative[self.operator.len()] = NegPos::Record;
                        self.neg_state = NegPos::Init;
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
                            return Err(CalcError::Custom(err));
                        } else {
                            if ch == b')' {
                                if let Some(name) = function {
                                    let params = &bytes[locat..index];
                                    let key = String::from_utf8(name.to_vec()).unwrap();
                                    if let Some(val) = self.environ.functions.get_mut(&key) {
                                        val.params = params.split(|&b| b == b',')
                                        .map(|chunk| String::from_utf8(chunk.to_vec()).unwrap()).collect();
                                        self.marker = Marker::RParen;
                                    } else {
                                        let err = "Custom function name not found.";
                                        return Err(CalcError::Custom(err));
                                    }
                                } else {
                                    let err = "Invalid custom expression.";
                                    return Err(CalcError::Custom(err));
                                }
                            } else {
                                self.marker = Marker::Comma;
                            }
                            continue;
                        }
                    } else if matches!(self.state, State::Operator | State::Initial) {
                        if matches!(self.marker, Marker::Char) {
                            let name = &bytes[locat..index];
                            let key = String::from_utf8(name.to_vec()).unwrap();
                            if let Some(param) = params {
                                if param.params.len() == param.args.len() {
                                    let pos = param.params.iter().position(|x| x == &key);
                                    let index = pos.ok_or(CalcError::UnknownError)?;
                                    let value = param.args.get(index).ok_or(CalcError::UnknownError)?;
                                    self.numbers.push(value.clone());
                                    self.state = State::Operand;
                                } else {
                                    let err = format!("Expects {} parameters", param.params.len());
                                    return Err(CalcError::ParameterError((index+1, err)));
                                }
                            } else if let Some(value) = self.environ.variables.get(&key) {
                                if let UserVal::Value(val) = value {
                                    self.numbers.push(val.clone());
                                    self.state = State::Operand;
                                } else if let UserVal::Expr(expr) = value {
                                    if self.user_custom.is_empty() {
                                        self.locat += index;
                                    } else {
                                        let user = self.user_custom.last_mut().unwrap();
                                        if let UserCustom::Vars(var) = user {
                                            var.locat += index;
                                        } else {
                                            let err = "Expected User-Defined Variable";
                                            return Err(CalcError::Custom(err));
                                        }
                                    }
                                    let value = UserVariable::from(expr.clone());
                                    self.user_custom.push(UserCustom::Vars(value));
                                    self.state = State::Initial;
                                    self.marker = Marker::Init;
                                    return Ok(ResVal::Break);
                                }
                            } else {
                                return Err(CalcError::VariablesUndefined((locat, index)));
                            }
                        } else if matches!(self.marker, Marker::Number | Marker::Sci) {
                            let ctx = &self.context;
                            self.numbers.push(extract(bytes, ctx, locat, index)?);
                            self.state = State::Operand;
                        }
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
                            if matches!(self.marker, Marker::Func) {
                                self.operator.pop().ok_or(CalcError::StackError)?;
                                let mut func_val = self.numbers.pop().ok_or(CalcError::StackError)?;
                                self.apply_unary_minus(&mut func_val);
                                self.numbers.push(func_val);
                            } else if let Some(func) = self.def_function[self.bracket].take() {
                                if self.parameter[self.bracket].take() == Some(func.params.len()) {
                                    let mut user_params: Vec<Float> = func.params.iter()
                                        .map(|_| self.numbers.pop().ok_or(CalcError::StackError))
                                        .collect::<Result<Vec<Float>, CalcError>>()?;
                                    user_params.reverse();  // Reverse to match the expected parameter order
                                    let params = FuncParams::from(user_params, func.params.clone());
                                    let value = UserFunction::from(params, func.expression.clone());
                                    if self.user_custom.is_empty() {
                                        self.locat += index;
                                    } else {
                                        let user = self.user_custom.last_mut().unwrap();
                                        if let UserCustom::Func(fun) = user {
                                            fun.locat += index;
                                        } else {
                                            let err = "Expected User-Defined Function";
                                            return Err(CalcError::Custom(err));
                                        }
                                    }
                                    self.user_custom.push(UserCustom::Func(value));
                                    self.state = State::Initial;
                                    self.marker = Marker::Init;
                                    return Ok(ResVal::Break);
                                } else {
                                    let err = format!("Expects {} parameters", func.params.len());
                                    return Err(CalcError::ParameterError((index+1, err)));
                                }
                            } else if let Some(func) = self.function[self.bracket].0.take() {
                                if self.parameter[self.bracket].take() == Some(1) {
                                    self.operator.pop().ok_or(CalcError::StackError)?;
                                    let value = self.numbers.pop().ok_or(CalcError::StackError)?;
                                    let mut func_val = func(value, &mut scratch, &self.context, index)?;
                                    self.apply_unary_minus(&mut func_val);
                                    self.numbers.push(func_val);
                                } else {
                                    let err = "Expecting a parameter".to_owned();
                                    return Err(CalcError::ParameterError((index+1, err)));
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
                                    let err = "Expects two parameters".to_owned();
                                    return Err(CalcError::ParameterError((index+1, err)));
                                }
                            }
                            let len = self.operator.len();
                            if matches!(self.negative[len], NegPos::Record) {
                                let value = self.numbers.last_mut()
                                    .ok_or(CalcError::StackError)?;
                                self.negative[len] = NegPos::Init;
                                value.neg_assign();
                            }
                            locat = index + 1;
                            self.marker = Marker::RParen;
                            self.bracket -= 1;
                            continue;
                        } else {
                            let err = "Expected opening parenthesis '('";
                            return Err(CalcError::Custom(err));
                        }
                    } else {
                        return Err(CalcError::ExpressionError(index+1));
                    }
                },
                ch @ b'@' | ch @ b'$' => {
                    if !matches!(self.marker, Marker::Init) {
                        let err = "Custom prefix must be empty";
                        return Err(CalcError::Custom(err));
                    } else {
                        self.state = State::Custom;
                        if ch == b'$' { action = Action::Modify };
                        locat = index + 1;
                        continue;
                    }
                },
                b'=' => if matches!(self.state, State::Custom) {
                    if matches!(self.marker, Marker::RParen) {
                        expression = Some(&bytes[index+1..]);
                        break;
                    } else if matches!(self.marker, Marker::Char) {
                        let name = &bytes[locat..index];
                        let key = String::from_utf8(name.to_vec()).unwrap();
                        let find = self.environ.functions.get(&key).is_some();
                        if matches!(action, Action::Insert) && find {
                            let err = "Variable name already exists.";
                            return Err(CalcError::Custom(err));
                        } else {
                            variable = Some(name);
                            self.environ.variables.insert(key, UserVal::None);
                            expression = Some(&bytes[index+1..]);
                            break;
                        }
                    } else {
                        return Err(CalcError::ExpressionError(index+1));
                    }
                } else {
                    return self.finish(bytes, params, locat, index);
                },
                b':' => if matches!(action, Action::Modify) {
                    let del_name = &bytes[index+1..];
                    let key = String::from_utf8(del_name.to_vec()).unwrap();
                    let del_type = &bytes[locat..index];
                    if matches!(del_type, b"var") {
                        if self.environ.variables.remove(&key).is_some() {
                            let info = format!("Removed variable ${}", key);
                            self.reset(); return Ok(ResVal::Info(info));
                        } else {
                            return Err(CalcError::VariablesUndefined((index+1, bytes.len())));
                        }
                    } else if matches!(del_type, b"fn" | b"fun" | b"func") {
                        if self.environ.functions.remove(&key).is_some() {
                            let info = format!("Removed function ${}()", key);
                            self.reset(); return Ok(ResVal::Info(info));
                        } else {
                            return Err(CalcError::FunctionUndefined((index+1, bytes.len())));
                        }
                    } else {
                        let err = "Undefined deletion type";
                        return Err(CalcError::Custom(err));
                    }
                } else {
                    let err = "Only the $ prefix allows remove operations";
                    return Err(CalcError::Custom(err));
                },
                ch @ b'P' | ch @ b'Y' | ch @ b'G' | ch @ b'L' | ch @ b'E' => {
                    if matches!(self.state, State::Custom) {
                        let err = "Custom name conflict with constants.";
                        return Err(CalcError::Custom(err));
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
                        if matches!(self.marker, Marker::NegSub) {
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
                        return Err(CalcError::ExpressionError(index+1));
                    }
                },
                _ => return Err(CalcError::OperatorUndefined(index+1)),
            }
        }
        if matches!(self.state, State::Custom) {
            if let None = expression {
                let err = "Invalid custom expression.";
                Err(CalcError::Custom(err))
            } else if let Some(name) = variable {
                if let Some(var) = expression {
                    let ctx = &self.context;
                    let expr = String::from_utf8(var.to_vec()).unwrap();
                    let user_val = match extract(var, ctx, 0, var.len()) {
                        Ok(val) => UserVal::Value(val),
                        Err(_) => UserVal::Expr(expr),
                    };
                    let key = String::from_utf8(name.to_vec()).unwrap();
                    if let Some(value) = self.environ.variables.get_mut(&key) {
                        *value = user_val; self.reset();
                        return Ok(ResVal::Verify(("variable", key)));
                    } else {
                        let err = "Custom variable name not found.";
                        return Err(CalcError::Custom(err));
                    }
                } else {
                    let err = "Invalid custom expression.";
                    return Err(CalcError::Custom(err));
                }
            } else if let Some(name) = function {
                let name = String::from_utf8(name.to_vec()).unwrap();
                if let Some(func) = expression {
                    let exprs: Vec<String> = func.split(|&b| b == b'|')
                        .map(|chunk| String::from_utf8(chunk.to_vec()).unwrap()).collect();
                    if exprs.len() != 2 {
                        self.environ.functions.remove(&name);
                        let err = "Custom functions require a verification case.";
                        return Err(CalcError::Custom(err));
                    }
                    let (expr, info) = (exprs[0].to_owned(), exprs[1].to_owned());
                    if let Some(value) = self.environ.functions.get_mut(&name) {
                        value.expression = expr; self.reset();
                        let name_info = format!("{}|{}", name, info);
                        return Ok(ResVal::Verify(("function", name_info)));
                    } else {
                        let err = "Custom function name not found.";
                        return Err(CalcError::Custom(err));
                    }
                } else {
                    let err = "Invalid custom expression.";
                    return Err(CalcError::Custom(err));
                }
            } else {
                let err = "Undeclared variable or function";
                Err(CalcError::Custom(err))
            }
        } else {
            self.finish(bytes, params, locat, bytes.len())
        }
    }

    pub fn run<S: AsRef<[u8]>>(&mut self, expr: S) -> Result<ResVal, CalcError> {
        let vec_expr: Vec<u8>;
        let new_expr = if self.filter {
            vec_expr = expr.as_ref().iter().copied()
                .filter(|&b| !b.is_ascii_whitespace()).collect();
            vec_expr.as_ref() } else { expr.as_ref() };
        self.parse(new_expr).map_err(|error| {
            self.reset(); error
        })
    }

    pub fn run_round<S: AsRef<[u8]>>(
        &mut self, expr: S, digits: Option<u32>
    ) -> Result<String, CalcError> {
        self.context.set_enable_max();
        match self.run(expr) {
            Ok(resval) => match resval {
                ResVal::Value(val) => Ok(val.to_round(digits)?),
                ResVal::Info(info) => Ok(info),
                _ => Err(CalcError::UnknownError),
            },
            Err(err) => Err(err),
        }
    }
}