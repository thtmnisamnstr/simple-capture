//! Numbers as people say them, in words the lists have.

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const THOUSANDS: [&str; 7] = [
    "",
    "thousand",
    "million",
    "billion",
    "trillion",
    "quadrillion",
    "quintillion",
];

fn below_thousand(n: u64, out: &mut Vec<&'static str>) {
    let (hundreds, rest) = ((n / 100) as usize, (n % 100) as usize);
    if hundreds > 0 {
        out.extend([ONES[hundreds], "hundred"]);
    }
    if rest >= 20 {
        out.push(TENS[rest / 10]);
        if rest % 10 > 0 {
            out.push(ONES[rest % 10]);
        }
    } else if rest > 0 || n == 0 {
        out.push(ONES[rest]);
    }
}

pub fn cardinal(n: u64) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut groups = Vec::new();
    let mut rest = n;
    while rest > 0 {
        groups.push(rest % 1000);
        rest /= 1000;
    }
    for (i, g) in groups.iter().enumerate().rev().filter(|(_, g)| **g > 0) {
        below_thousand(*g, &mut out);
        if i > 0 {
            out.push(THOUSANDS[i]);
        }
    }
    if out.is_empty() {
        out.push(ONES[0]);
    }
    out
}

pub fn ordinal(n: u64) -> Vec<&'static str> {
    let mut out = cardinal(n);
    if let Some(last) = out.last_mut() {
        *last = match *last {
            "zero" => "zeroth",
            "one" => "first",
            "two" => "second",
            "three" => "third",
            "four" => "fourth",
            "five" => "fifth",
            "six" => "sixth",
            "seven" => "seventh",
            "eight" => "eighth",
            "nine" => "ninth",
            "ten" => "tenth",
            "eleven" => "eleventh",
            "twelve" => "twelfth",
            "thirteen" => "thirteenth",
            "fourteen" => "fourteenth",
            "fifteen" => "fifteenth",
            "sixteen" => "sixteenth",
            "seventeen" => "seventeenth",
            "eighteen" => "eighteenth",
            "nineteen" => "nineteenth",
            "twenty" => "twentieth",
            "thirty" => "thirtieth",
            "forty" => "fortieth",
            "fifty" => "fiftieth",
            "sixty" => "sixtieth",
            "seventy" => "seventieth",
            "eighty" => "eightieth",
            "ninety" => "ninetieth",
            "hundred" => "hundredth",
            "thousand" => "thousandth",
            "million" => "millionth",
            "billion" => "billionth",
            w => w,
        };
    }
    out
}

/// Four digits in pairs, the way years and picture heights are said: 1984, 1080, 2005, 1900.
pub fn in_pairs(n: u64) -> Vec<&'static str> {
    let (high, low) = (n / 100, n % 100);
    if !(1000..10_000).contains(&n) || high % 10 == 0 && low < 10 {
        return cardinal(n);
    }
    let mut out = cardinal(high);
    match low {
        0 => out.push("hundred"),
        1..=9 => out.extend(["oh", ONES[low as usize]]),
        _ => out.extend(cardinal(low)),
    }
    out
}

pub fn digits(text: &str) -> Vec<&'static str> {
    text.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| ONES[usize::from(b - b'0')])
        .collect()
}

/// `text` holds digits, with commas between thousands and a point if it has a part after it.
/// More digits than anyone would say as one number are said one by one.
pub fn number(text: &str) -> Vec<&'static str> {
    let plain = text.replace(',', "");
    let (whole, part) = match plain.split_once('.') {
        Some((w, p)) => (w, Some(p)),
        None => (plain.as_str(), None),
    };
    let long_code = whole.len() > 1 && whole.starts_with('0') || whole.len() > 15;
    let mut out = match whole.parse() {
        Ok(n) if !long_code => cardinal(n),
        _ => digits(whole),
    };
    if let Some(part) = part.filter(|p| !p.is_empty()) {
        out.push("point");
        out.extend(digits(part));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(words: Vec<&str>) -> String {
        words.join(" ")
    }

    #[test]
    fn numbers_are_said_whole() {
        assert_eq!(said(cardinal(0)), "zero");
        assert_eq!(said(cardinal(21)), "twenty one");
        assert_eq!(said(cardinal(700)), "seven hundred");
        assert_eq!(
            said(number("1,234,567")),
            "one million two hundred thirty four thousand five hundred sixty seven"
        );
        assert_eq!(said(number("2.05")), "two point zero five");
        assert_eq!(said(number(".5")), "point five");
        assert_eq!(said(number("007")), "zero zero seven");
        assert_eq!(said(number("12345678901234567890")).split(' ').count(), 20);
    }

    #[test]
    fn years_are_said_in_pairs() {
        assert_eq!(said(in_pairs(1984)), "nineteen eighty four");
        assert_eq!(said(in_pairs(2026)), "twenty twenty six");
        assert_eq!(said(in_pairs(2005)), "two thousand five");
        assert_eq!(said(in_pairs(1905)), "nineteen oh five");
        assert_eq!(said(in_pairs(1900)), "nineteen hundred");
        assert_eq!(said(in_pairs(1080)), "ten eighty");
        assert_eq!(said(in_pairs(2000)), "two thousand");
    }

    #[test]
    fn ordinals_change_the_last_word() {
        assert_eq!(said(ordinal(1)), "first");
        assert_eq!(said(ordinal(22)), "twenty second");
        assert_eq!(said(ordinal(100)), "one hundredth");
    }
}
