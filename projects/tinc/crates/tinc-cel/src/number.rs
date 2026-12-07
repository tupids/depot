use std::cmp::Ordering;

use float_cmp::ApproxEq;
use num_traits::ToPrimitive;

use crate::{CelError, CelValue, CelValueConv};

#[derive(Clone, Copy, Debug)]
pub enum NumberTy {
    I64(i64),
    U64(u64),
    F64(f64),
}

impl NumberTy {
    /// Brings both sides to one type: a float wins, then signed, then unsigned.
    fn promote(left: Self, right: Self) -> Option<(Self, Self)> {
        match (left, right) {
            (NumberTy::I64(_), NumberTy::I64(_)) | (NumberTy::U64(_), NumberTy::U64(_)) => {
                Some((left, right))
            }
            (NumberTy::F64(_), _) | (_, NumberTy::F64(_)) => {
                Some((Self::F64(left.to_f64()?), Self::F64(right.to_f64()?)))
            }
            _ => Some((Self::I64(left.to_i64()?), Self::I64(right.to_i64()?))),
        }
    }

    /// Runs a checked operation on the promoted pair. `float` is `None` where floats have no
    /// such operation.
    fn checked(
        self,
        other: Self,
        op: &'static str,
        int: fn(i64, i64) -> Option<i64>,
        uint: fn(u64, u64) -> Option<u64>,
        float: Option<fn(f64, f64) -> f64>,
    ) -> Result<Self, CelError<'static>> {
        let result = match Self::promote(self, other) {
            Some((NumberTy::I64(l), NumberTy::I64(r))) => int(l, r).map(NumberTy::I64),
            Some((NumberTy::U64(l), NumberTy::U64(r))) => uint(l, r).map(NumberTy::U64),
            Some((NumberTy::F64(l), NumberTy::F64(r))) => float.map(|f| NumberTy::F64(f(l, r))),
            _ => None,
        };

        result.ok_or(CelError::NumberOutOfRange { op })
    }

    pub fn cel_add(self, other: Self) -> Result<Self, CelError<'static>> {
        self.checked(
            other,
            "addition",
            i64::checked_add,
            u64::checked_add,
            Some(|l, r| l + r),
        )
    }

    pub fn cel_sub(self, other: Self) -> Result<Self, CelError<'static>> {
        self.checked(
            other,
            "subtraction",
            i64::checked_sub,
            u64::checked_sub,
            Some(|l, r| l - r),
        )
    }

    pub fn cel_mul(self, other: Self) -> Result<Self, CelError<'static>> {
        self.checked(
            other,
            "multiplication",
            i64::checked_mul,
            u64::checked_mul,
            Some(|l, r| l * r),
        )
    }

    pub fn cel_div(self, other: Self) -> Result<Self, CelError<'static>> {
        if other == 0 {
            return Err(CelError::NumberOutOfRange {
                op: "division by zero",
            });
        }

        self.checked(
            other,
            "division",
            i64::checked_div,
            u64::checked_div,
            Some(|l, r| l / r),
        )
    }

    pub fn cel_rem(self, other: Self) -> Result<Self, CelError<'static>> {
        if other == 0 {
            return Err(CelError::NumberOutOfRange {
                op: "remainder by zero",
            });
        }

        self.checked(other, "remainder", i64::checked_rem, u64::checked_rem, None)
    }

    pub fn cel_neg(self) -> Result<NumberTy, CelError<'static>> {
        match self {
            NumberTy::F64(n) => Ok(NumberTy::F64(-n)),
            n => n
                .to_i64()
                .and_then(i64::checked_neg)
                .map(NumberTy::I64)
                .ok_or(CelError::NumberOutOfRange { op: "negation" }),
        }
    }
}

impl PartialOrd for NumberTy {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        match NumberTy::promote(*self, *other)? {
            (NumberTy::I64(l), NumberTy::I64(r)) => Some(l.cmp(&r)),
            (NumberTy::U64(l), NumberTy::U64(r)) => Some(l.cmp(&r)),
            (NumberTy::F64(l), NumberTy::F64(r))
                if l.approx_eq(r, float_cmp::F64Margin::default()) =>
            {
                Some(Ordering::Equal)
            }
            (NumberTy::F64(l), NumberTy::F64(r)) => {
                Some(l.partial_cmp(&r).unwrap_or(Ordering::Equal))
            }
            _ => None,
        }
    }
}

impl PartialEq for NumberTy {
    fn eq(&self, other: &Self) -> bool {
        match NumberTy::promote(*self, *other) {
            Some((NumberTy::I64(l), NumberTy::I64(r))) => l == r,
            Some((NumberTy::U64(l), NumberTy::U64(r))) => l == r,
            Some((NumberTy::F64(l), NumberTy::F64(r))) => {
                l.approx_eq(r, float_cmp::F64Margin::default())
            }
            _ => false,
        }
    }
}

impl std::fmt::Display for NumberTy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NumberTy::I64(n) => n.fmt(f),
            NumberTy::U64(n) => n.fmt(f),
            NumberTy::F64(n) => write!(f, "{n:.2}"),
        }
    }
}

impl ToPrimitive for NumberTy {
    fn to_i64(&self) -> Option<i64> {
        match self {
            NumberTy::I64(n) => Some(*n),
            NumberTy::U64(n) => n.to_i64(),
            NumberTy::F64(n) => n.to_i64(),
        }
    }

    fn to_u64(&self) -> Option<u64> {
        match self {
            NumberTy::I64(n) => n.to_u64(),
            NumberTy::U64(n) => Some(*n),
            NumberTy::F64(n) => n.to_u64(),
        }
    }

    fn to_f64(&self) -> Option<f64> {
        match self {
            NumberTy::I64(n) => n.to_f64(),
            NumberTy::U64(n) => n.to_f64(),
            NumberTy::F64(n) => Some(*n),
        }
    }
}

impl CelValueConv<'_> for NumberTy {
    fn conv(self) -> CelValue<'static> {
        CelValue::Number(self)
    }
}

/// `From`, `CelValueConv` and equality with `NumberTy` for each Rust number type.
macro_rules! impl_number {
    ($($ty:ty => $variant:ident($cast:ty)),* $(,)?) => {$(
        impl From<$ty> for NumberTy {
            fn from(value: $ty) -> Self {
                NumberTy::$variant(value as $cast)
            }
        }

        impl CelValueConv<'_> for $ty {
            fn conv(self) -> CelValue<'static> {
                CelValue::Number(self.into())
            }
        }

        impl PartialEq<$ty> for NumberTy {
            fn eq(&self, other: &$ty) -> bool {
                *self == NumberTy::from(*other)
            }
        }

        impl PartialEq<NumberTy> for $ty {
            fn eq(&self, other: &NumberTy) -> bool {
                other == self
            }
        }
    )*};
}

impl_number!(i32 => I64(i64), u32 => U64(u64), i64 => I64(i64), u64 => U64(u64), f32 => F64(f64), f64 => F64(f64));
