use num_bigint::BigInt;

const MAX_INPUT_CHARS: usize = 128;
const MAX_MANTISSA_DIGITS: usize = 64;
const MAX_EXPONENT: i32 = 999;
const SIGNIFICANT_DIGITS: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decimal {
    negative: bool,
    digits: BigInt,
    exp: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberError {
    Empty,
    Invalid,
    TooLong,
}

fn normalize(negative: bool, mut digits: BigInt, mut exp: i32) -> Decimal {
    let zero = BigInt::from(0);
    if digits == zero {
        return Decimal {
            negative: false,
            digits: zero,
            exp: 0,
        };
    }
    let ten = BigInt::from(10);
    loop {
        let (quotient, remainder) = (&digits / &ten, &digits % &ten);
        if remainder == zero {
            digits = quotient;
            exp += 1;
        } else {
            break;
        }
    }
    Decimal {
        negative,
        digits,
        exp,
    }
}

fn pow10(exp: u32) -> BigInt {
    BigInt::from(10).pow(exp)
}

fn pow2(exp: u32) -> BigInt {
    BigInt::from(2).pow(exp)
}

fn pow5(exp: u32) -> BigInt {
    BigInt::from(5).pow(exp)
}

impl Decimal {
    pub fn zero() -> Self {
        normalize(false, BigInt::from(0), 0)
    }

    pub fn from_u64(value: u64) -> Self {
        normalize(false, BigInt::from(value), 0)
    }

    pub fn parse(text: &str) -> Result<Self, NumberError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(NumberError::Empty);
        }
        if text.len() > MAX_INPUT_CHARS {
            return Err(NumberError::TooLong);
        }
        let bytes = text.as_bytes();
        let mut index = 0;
        let mut negative = false;
        if matches!(bytes[index], b'+' | b'-') {
            negative = bytes[index] == b'-';
            index += 1;
        }
        let mut integer = String::new();
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            integer.push(bytes[index] as char);
            index += 1;
        }
        let mut fraction = String::new();
        if index < bytes.len() && bytes[index] == b'.' {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                fraction.push(bytes[index] as char);
                index += 1;
            }
        }
        if integer.is_empty() && fraction.is_empty() {
            return Err(NumberError::Invalid);
        }
        let mut exponent = 0i32;
        if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
            index += 1;
            let mut exponent_negative = false;
            if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
                exponent_negative = bytes[index] == b'-';
                index += 1;
            }
            let start = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
            let digits = &text[start..index];
            if digits.is_empty() {
                return Err(NumberError::Invalid);
            }
            if digits.len() > 4 {
                return Err(NumberError::TooLong);
            }
            let value = digits.parse::<i32>().map_err(|_| NumberError::TooLong)?;
            if value > MAX_EXPONENT {
                return Err(NumberError::TooLong);
            }
            exponent = if exponent_negative { -value } else { value };
        }
        if index != bytes.len() {
            return Err(NumberError::Invalid);
        }
        if integer.len() + fraction.len() > MAX_MANTISSA_DIGITS {
            return Err(NumberError::TooLong);
        }
        let fraction_len = fraction.len() as i32;
        integer.push_str(&fraction);
        let digits = BigInt::parse_bytes(integer.as_bytes(), 10).ok_or(NumberError::Invalid)?;
        let exponent = exponent
            .checked_sub(fraction_len)
            .ok_or(NumberError::TooLong)?;
        Ok(normalize(negative, digits, exponent))
    }

    pub fn is_zero(&self) -> bool {
        self.digits == BigInt::from(0)
    }

    pub fn is_negative(&self) -> bool {
        self.negative && !self.is_zero()
    }

    pub fn mul(&self, other: &Self) -> Self {
        normalize(
            self.negative ^ other.negative,
            &self.digits * &other.digits,
            self.exp + other.exp,
        )
    }

    // 分母只含 2 和 5 的因子时结果可精确表示为有限小数
    pub fn div_exact(&self, other: &Self) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        if self.is_zero() {
            return Some(Self::zero());
        }
        let common = gcd(self.digits.clone(), other.digits.clone());
        let numerator = &self.digits / &common;
        let denominator = &other.digits / &common;
        let (twos, fives, rest) = factor_2_5(&denominator);
        if rest != BigInt::from(1) {
            return None;
        }
        let e2 = self.exp - other.exp - twos;
        let e5 = self.exp - other.exp - fives;
        let shift = e2.min(e5).min(0);
        let digits = &numerator * pow2((e2 - shift) as u32) * pow5((e5 - shift) as u32);
        Some(normalize(self.negative ^ other.negative, digits, shift))
    }

    pub fn div_round(&self, other: &Self, significant: usize) -> Option<Self> {
        if other.is_zero() {
            return None;
        }
        if self.is_zero() {
            return Some(Self::zero());
        }
        let numerator = &self.digits;
        let denominator = &other.digits;
        let len_a = numerator.to_str_radix(10).len() as i32;
        let len_b = denominator.to_str_radix(10).len() as i32;
        let scale = (significant as i32 + 2 + len_b - len_a).max(0);
        let scaled = numerator * pow10(scale as u32);
        let quotient = &scaled / denominator;
        let remainder = &scaled % denominator;
        let scale_exp = scale - self.exp + other.exp;
        let text = quotient.to_str_radix(10);
        let drop = text.len() as i32 - significant as i32;
        if drop <= 0 {
            return Some(normalize(
                self.negative ^ other.negative,
                quotient,
                -scale_exp,
            ));
        }
        let divisor = pow10(drop as u32);
        let mut kept = &quotient / &divisor;
        let remainder_q = &quotient % &divisor;
        let twice = (&remainder_q * denominator + remainder) * BigInt::from(2);
        if twice >= denominator * &divisor {
            kept += BigInt::from(1);
        }
        let mut exp = drop - scale_exp;
        if kept.to_str_radix(10).len() > significant {
            kept /= BigInt::from(10);
            exp += 1;
        }
        Some(normalize(self.negative ^ other.negative, kept, exp))
    }

    pub fn round_sig(&self, significant: usize) -> Self {
        if self.is_zero() {
            return self.clone();
        }
        let text = self.digits.to_str_radix(10);
        if text.len() <= significant {
            return self.clone();
        }
        let drop = text.len() - significant;
        let divisor = pow10(drop as u32);
        let mut kept = &self.digits / &divisor;
        let remainder = &self.digits % &divisor;
        if remainder >= &divisor / BigInt::from(2) {
            kept += BigInt::from(1);
        }
        let mut exp = self.exp + drop as i32;
        if kept.to_str_radix(10).len() > significant {
            kept /= BigInt::from(10);
            exp += 1;
        }
        normalize(self.negative, kept, exp)
    }

    pub fn plain(&self) -> String {
        if self.is_zero() {
            return "0".into();
        }
        let digits = self.digits.to_str_radix(10);
        let sign = if self.negative { "-" } else { "" };
        if self.exp >= 0 {
            format!("{sign}{digits}{}", "0".repeat(self.exp as usize))
        } else {
            let point = digits.len() as i32 + self.exp;
            if point > 0 {
                let (integer, fraction) = digits.split_at(point as usize);
                format!("{sign}{integer}.{fraction}")
            } else {
                format!("{sign}0.{}{}", "0".repeat((-point) as usize), digits)
            }
        }
    }

    pub fn exact_grouped(&self) -> String {
        group_plain(&self.plain())
    }

    pub fn format_result(&self) -> String {
        if self.is_zero() {
            return "0".into();
        }
        let rounded = self.round_sig(SIGNIFICANT_DIGITS);
        let digits = rounded.digits.to_str_radix(10);
        let sign = if rounded.negative { "-" } else { "" };
        let msd_exp = digits.len() as i32 - 1 + rounded.exp;
        if msd_exp >= 15 || msd_exp <= -7 {
            let first = digits.as_bytes()[0] as char;
            let rest = &digits[1..];
            let mantissa = if rest.is_empty() {
                first.to_string()
            } else {
                format!("{first}.{rest}")
            };
            let exponent_sign = if msd_exp >= 0 { "+" } else { "-" };
            format!("{sign}{mantissa}e{exponent_sign}{}", msd_exp.abs())
        } else {
            group_plain(&rounded.plain())
        }
    }
}

fn gcd(mut left: BigInt, mut right: BigInt) -> BigInt {
    let zero = BigInt::from(0);
    while right != zero {
        let remainder = &left % &right;
        left = right;
        right = remainder;
    }
    left
}

fn factor_2_5(value: &BigInt) -> (i32, i32, BigInt) {
    let mut rest = value.clone();
    let mut twos = 0;
    let mut fives = 0;
    let two = BigInt::from(2);
    let five = BigInt::from(5);
    let zero = BigInt::from(0);
    while &rest % &two == zero {
        rest /= &two;
        twos += 1;
    }
    while &rest % &five == zero {
        rest /= &five;
        fives += 1;
    }
    (twos, fives, rest)
}

fn group_plain(text: &str) -> String {
    let (sign, body) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text),
    };
    let (integer, fraction) = match body.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (body, None),
    };
    let mut grouped = String::new();
    for (index, ch) in integer.chars().enumerate() {
        if index > 0 && (integer.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    match fraction {
        Some(fraction) => format!("{sign}{grouped}.{fraction}"),
        None => format!("{sign}{grouped}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Storage,
    Transfer,
    Css,
}

pub const STORAGE_UNITS: [&str; 13] = [
    "B", "KB", "MB", "GB", "TB", "PB", "EB", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB",
];

pub const TRANSFER_UNITS: [&str; 14] = [
    "bps", "Kbps", "Mbps", "Gbps", "Tbps", "B/s", "KB/s", "KiB/s", "MB/s", "MiB/s", "GB/s",
    "GiB/s", "TB/s", "TiB/s",
];

pub const CSS_UNITS: [&str; 3] = ["px", "rem", "em"];

impl Group {
    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Storage),
            1 => Some(Self::Transfer),
            2 => Some(Self::Css),
            _ => None,
        }
    }

    pub fn units(self) -> &'static [&'static str] {
        match self {
            Self::Storage => &STORAGE_UNITS,
            Self::Transfer => &TRANSFER_UNITS,
            Self::Css => &CSS_UNITS,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub unit: &'static str,
    pub result: String,
    pub relation: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub summary: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitsError {
    Empty,
    Invalid,
    TooLong,
    Negative,
    BaselineInvalid,
    BaselinePositive,
}

impl UnitsError {
    pub fn key(self) -> &'static str {
        match self {
            Self::Empty => "units.empty",
            Self::Invalid => "units.invalid",
            Self::TooLong => "units.too_long",
            Self::Negative => "units.negative",
            Self::BaselineInvalid => "units.baseline_invalid",
            Self::BaselinePositive => "units.baseline_positive",
        }
    }
}

fn storage_factor(index: usize) -> Option<Decimal> {
    let (p10, p2) = match index {
        0 => (0, 0),
        1 => (3, 0),
        2 => (6, 0),
        3 => (9, 0),
        4 => (12, 0),
        5 => (15, 0),
        6 => (18, 0),
        7 => (0, 10),
        8 => (0, 20),
        9 => (0, 30),
        10 => (0, 40),
        11 => (0, 50),
        12 => (0, 60),
        _ => return None,
    };
    Some(normalize(false, pow10(p10) * pow2(p2), 0))
}

fn transfer_factor(index: usize) -> Option<Decimal> {
    let (p10, p2, bytes) = match index {
        0 => (0, 0, false),
        1 => (3, 0, false),
        2 => (6, 0, false),
        3 => (9, 0, false),
        4 => (12, 0, false),
        5 => (0, 0, true),
        6 => (3, 0, true),
        7 => (0, 10, true),
        8 => (6, 0, true),
        9 => (0, 20, true),
        10 => (9, 0, true),
        11 => (0, 30, true),
        12 => (12, 0, true),
        13 => (0, 40, true),
        _ => return None,
    };
    let mut digits = pow10(p10) * pow2(p2);
    if bytes {
        digits *= BigInt::from(8);
    }
    Some(normalize(false, digits, 0))
}

fn css_factor(index: usize, root: &Decimal, parent: &Decimal) -> Option<Decimal> {
    match index {
        0 => Some(Decimal::from_u64(1)),
        1 => Some(root.clone()),
        2 => Some(parent.clone()),
        _ => None,
    }
}

fn format_relation(from: &str, to: &str, factor: &Decimal, exact: bool) -> String {
    if exact {
        format!("1 {from} = {} {to}", factor.exact_grouped())
    } else {
        format!("1 {from} ≈ {} {to}", factor.format_result())
    }
}

pub fn convert(
    group: Group,
    value_text: &str,
    unit_index: i32,
    root_text: &str,
    parent_text: &str,
) -> Result<Outcome, UnitsError> {
    let value = match Decimal::parse(value_text) {
        Ok(value) => value,
        Err(NumberError::Empty) => return Err(UnitsError::Empty),
        Err(NumberError::Invalid) => return Err(UnitsError::Invalid),
        Err(NumberError::TooLong) => return Err(UnitsError::TooLong),
    };
    if group != Group::Css && value.is_negative() {
        return Err(UnitsError::Negative);
    }
    let units = group.units();
    let from_index = usize::try_from(unit_index)
        .ok()
        .filter(|&index| index < units.len())
        .ok_or(UnitsError::Invalid)?;
    let (root, parent) = if group == Group::Css {
        let parse_baseline = |text: &str| match Decimal::parse(text) {
            Ok(value) if value.is_negative() || value.is_zero() => {
                Err(UnitsError::BaselinePositive)
            }
            Ok(value) => Ok(value),
            Err(NumberError::Empty) => Err(UnitsError::BaselineInvalid),
            Err(_) => Err(UnitsError::BaselineInvalid),
        };
        (parse_baseline(root_text)?, parse_baseline(parent_text)?)
    } else {
        (Decimal::zero(), Decimal::zero())
    };
    let factor = |index: usize| match group {
        Group::Storage => storage_factor(index),
        Group::Transfer => transfer_factor(index),
        Group::Css => css_factor(index, &root, &parent),
    };
    let from_factor = factor(from_index).ok_or(UnitsError::Invalid)?;
    let from_name = units[from_index];
    let mut rows = Vec::with_capacity(units.len());
    for (index, &to_name) in units.iter().enumerate() {
        let to_factor = factor(index).ok_or(UnitsError::Invalid)?;
        let scaled = value.mul(&from_factor);
        let (result, _) = match scaled.div_exact(&to_factor) {
            Some(exact) => (exact, true),
            None => (
                scaled
                    .div_round(&to_factor, SIGNIFICANT_DIGITS)
                    .ok_or(UnitsError::Invalid)?,
                false,
            ),
        };
        let (relation_factor, exact) = match from_factor.div_exact(&to_factor) {
            Some(exact) => (exact, true),
            None => (
                from_factor
                    .div_round(&to_factor, SIGNIFICANT_DIGITS)
                    .ok_or(UnitsError::Invalid)?,
                false,
            ),
        };
        rows.push(Row {
            unit: to_name,
            result: result.format_result(),
            relation: format_relation(from_name, to_name, &relation_factor, exact),
        });
    }
    Ok(Outcome {
        summary: format!("{} {from_name}", value_text.trim()),
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row<'a>(outcome: &'a Outcome, unit: &str) -> &'a Row {
        outcome.rows.iter().find(|row| row.unit == unit).unwrap()
    }

    #[test]
    fn storage_uses_decimal_and_binary_factors_exactly() {
        let outcome = convert(Group::Storage, "1", 6, "16", "16").unwrap();
        assert_eq!(outcome.rows.len(), 13);
        assert_eq!(row(&outcome, "B").result, "1e+18");
        assert_eq!(row(&outcome, "KB").result, "1e+15");
        assert_eq!(row(&outcome, "KiB").result, "976,562,500,000,000");
        assert_eq!(row(&outcome, "MB").result, "1,000,000,000,000");
        assert_eq!(row(&outcome, "MiB").result, "953,674,316,400");
        assert_eq!(row(&outcome, "GB").result, "1,000,000,000");
        assert_eq!(row(&outcome, "GiB").result, "931,322,574.6");
        assert_eq!(row(&outcome, "TB").result, "1,000,000");
        assert_eq!(row(&outcome, "TiB").result, "909,494.7018");
        assert_eq!(row(&outcome, "PB").result, "1,000");
        assert_eq!(row(&outcome, "PiB").result, "888.1784197");
        assert_eq!(row(&outcome, "EB").result, "1");
        assert_eq!(
            row(&outcome, "B").relation,
            "1 EB = 1,000,000,000,000,000,000 B"
        );
        assert_eq!(
            row(&outcome, "KiB").relation,
            "1 EB = 976,562,500,000,000 KiB"
        );
        assert_eq!(
            row(&outcome, "EiB").relation,
            "1 EB = 0.867361737988403547205962240695953369140625 EiB"
        );
        let kib = convert(Group::Storage, "1", 7, "16", "16").unwrap();
        assert_eq!(row(&kib, "B").result, "1,024");
        assert_eq!(row(&kib, "B").relation, "1 KiB = 1,024 B");
        let bytes = convert(Group::Storage, "1024", 0, "16", "16").unwrap();
        assert_eq!(row(&bytes, "KiB").result, "1");
    }

    #[test]
    fn transfer_keeps_bit_and_byte_rates_distinct() {
        let outcome = convert(Group::Transfer, "10", 3, "16", "16").unwrap();
        assert_eq!(outcome.rows.len(), 14);
        assert_eq!(row(&outcome, "bps").result, "10,000,000,000");
        assert_eq!(row(&outcome, "Kbps").result, "10,000,000");
        assert_eq!(row(&outcome, "Mbps").result, "10,000");
        assert_eq!(row(&outcome, "Gbps").result, "10");
        assert_eq!(row(&outcome, "Tbps").result, "0.01");
        assert_eq!(row(&outcome, "B/s").result, "1,250,000,000");
        assert_eq!(row(&outcome, "KB/s").result, "1,250,000");
        assert_eq!(row(&outcome, "KiB/s").result, "1,220,703.125");
        assert_eq!(row(&outcome, "MB/s").result, "1,250");
        assert_eq!(row(&outcome, "MiB/s").result, "1,192.092896");
        assert_eq!(row(&outcome, "GB/s").result, "1.25");
        assert_eq!(row(&outcome, "GiB/s").result, "1.164153218");
        assert_eq!(row(&outcome, "TB/s").result, "0.00125");
        assert_eq!(row(&outcome, "TiB/s").result, "0.001136868377");
        assert_eq!(row(&outcome, "MB/s").relation, "1 Gbps = 125 MB/s");
        assert_eq!(
            row(&outcome, "MiB/s").relation,
            "1 Gbps = 119.20928955078125 MiB/s"
        );
        let one = convert(Group::Transfer, "1", 3, "16", "16").unwrap();
        assert_eq!(row(&one, "MB/s").result, "125");
        let ten = convert(Group::Transfer, "10", 3, "16", "16").unwrap();
        assert_eq!(row(&ten, "MB/s").result, "1,250");
        let bytes = convert(Group::Transfer, "1", 5, "16", "16").unwrap();
        assert_eq!(row(&bytes, "bps").result, "8");
        assert_eq!(row(&bytes, "bps").relation, "1 B/s = 8 bps");
    }

    #[test]
    fn css_uses_independent_baselines_and_rounds_repeating_values() {
        let outcome = convert(Group::Css, "24", 0, "16", "16").unwrap();
        assert_eq!(outcome.rows.len(), 3);
        assert_eq!(row(&outcome, "px").result, "24");
        assert_eq!(row(&outcome, "rem").result, "1.5");
        assert_eq!(row(&outcome, "em").result, "1.5");
        assert_eq!(row(&outcome, "rem").relation, "1 px = 0.0625 rem");
        assert_eq!(row(&outcome, "em").relation, "1 px = 0.0625 em");
        let independent = convert(Group::Css, "24", 0, "12", "20").unwrap();
        assert_eq!(row(&independent, "rem").result, "2");
        assert_eq!(row(&independent, "em").result, "1.2");
        let rem = convert(Group::Css, "2", 1, "12", "20").unwrap();
        assert_eq!(row(&rem, "px").result, "24");
        assert_eq!(row(&rem, "em").result, "1.2");
        let repeating = convert(Group::Css, "1", 0, "12", "16").unwrap();
        assert_eq!(row(&repeating, "rem").result, "0.08333333333");
        assert_eq!(row(&repeating, "rem").relation, "1 px ≈ 0.08333333333 rem");
        let negative = convert(Group::Css, "-1.5", 1, "16", "16").unwrap();
        assert_eq!(row(&negative, "px").result, "-24");
        let reduced = convert(Group::Css, "1", 1, "18", "12").unwrap();
        assert_eq!(row(&reduced, "em").result, "1.5");
        assert_eq!(row(&reduced, "em").relation, "1 rem = 1.5 em");
        let same = convert(Group::Css, "1", 1, "1.5", "1.5").unwrap();
        assert_eq!(row(&same, "em").result, "1");
        assert_eq!(row(&same, "em").relation, "1 rem = 1 em");
        let common = convert(Group::Css, "1", 1, "6", "4").unwrap();
        assert_eq!(row(&common, "em").relation, "1 rem = 1.5 em");
    }

    #[test]
    fn rejects_invalid_numbers_negatives_and_baselines() {
        assert_eq!(
            convert(Group::Storage, "  ", 0, "16", "16"),
            Err(UnitsError::Empty)
        );
        for bad in ["abc", "NaN", "inf", "1e", ".", "1,000", "0x10", "1 0"] {
            assert_eq!(
                convert(Group::Storage, bad, 0, "16", "16"),
                Err(UnitsError::Invalid),
                "{bad}"
            );
        }
        for long in [
            "1e1000".to_string(),
            "1e-1000".to_string(),
            "1".repeat(65),
            "1".repeat(129),
        ] {
            assert_eq!(
                convert(Group::Storage, &long, 0, "16", "16"),
                Err(UnitsError::TooLong),
                "{long}"
            );
        }
        assert_eq!(
            convert(Group::Storage, "-1", 0, "16", "16"),
            Err(UnitsError::Negative)
        );
        assert_eq!(
            convert(Group::Transfer, "-0.5", 0, "16", "16"),
            Err(UnitsError::Negative)
        );
        assert_eq!(
            convert(Group::Css, "1", 0, "0", "16"),
            Err(UnitsError::BaselinePositive)
        );
        assert_eq!(
            convert(Group::Css, "1", 0, "16", "-2"),
            Err(UnitsError::BaselinePositive)
        );
        assert_eq!(
            convert(Group::Css, "1", 0, "abc", "16"),
            Err(UnitsError::BaselineInvalid)
        );
        assert_eq!(
            convert(Group::Storage, "1", 13, "16", "16"),
            Err(UnitsError::Invalid)
        );
        let zero = convert(Group::Storage, "0", 0, "16", "16").unwrap();
        assert!(zero.rows.iter().all(|row| row.result == "0"));
        let tiny = convert(Group::Storage, "1e-7", 0, "16", "16").unwrap();
        assert_eq!(row(&tiny, "B").result, "1e-7");
    }
}
