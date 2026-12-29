/// The largest whole number up to which every whole number is exact (`Number.MAX_SAFE_INTEGER`).
pub const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// `Math.round`: halves go up, so -2.5 gives -2.
pub fn round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// A number in a text: `String(value)`.
pub fn to_text(value: f64) -> String {
    ryu_js::Buffer::new().format(value).to_string()
}

/// `value.toFixed(digits)`, for up to 100 digits.
pub fn to_fixed(value: f64, digits: u8) -> String {
    ryu_js::Buffer::new()
        .format_to_fixed(value, digits)
        .to_string()
}

/// `base ** exponent`, which may differ from Node in the last bit.
pub fn pow(base: f64, exponent: f64) -> f64 {
    base.powf(exponent)
}

/// `Number(text)` for decimal numbers. Hexadecimal, octal and binary texts give NaN.
pub fn parse(text: &str) -> f64 {
    let text = crate::text::trim(text);
    let is_decimal = text
        .bytes()
        .all(|byte| byte.is_ascii_digit() || b"+-.eE".contains(&byte));
    match text {
        "" => 0.0,
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ if is_decimal => text.parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}
