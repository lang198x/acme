//! How ACME prints values in its messages.

use super::{Amount, Value};

pub(super) fn message(value: &Value) -> Vec<u8> {
    match value {
        Value::Number(number) => match number.amount {
            Amount::Undefined => b"<UNDEFINED NUMBER>".to_vec(),
            // ACME prints 64 bits of its 32-bit numbers.
            Amount::Integer(number) => format!("{number} (0x{:x})", i64::from(number)).into_bytes(),
            Amount::Decimal(number) => decimal(number).into_bytes(),
        },
        // ACME stops at a zero.
        Value::String(text) => text.iter().copied().take_while(|&byte| byte != 0).collect(),
        Value::List(items) => {
            let mut text = b"[".to_vec();
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    text.extend(b", ");
                }
                text.extend(message(item));
            }
            text.push(b']');
            text
        }
    }
}

/// Writes a decimal as `%.30g` does in C: up to 30 digits, without zeros at the end.
fn decimal(number: f64) -> String {
    const DIGITS: i32 = 30;
    if number.is_nan() {
        return "nan".to_owned();
    }
    if number.is_infinite() {
        return if number > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    let text = format!("{number:.29e}");
    let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let short = |text: &str| text.trim_end_matches('0').trim_end_matches('.').to_owned();
    if (-4..DIGITS).contains(&exponent) {
        let places = usize::try_from(DIGITS - 1 - exponent).unwrap_or(0);
        let text = format!("{number:.places$}");
        return if places == 0 { text } else { short(&text) };
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{}e{sign}{:02}", short(digits), exponent.abs())
}
