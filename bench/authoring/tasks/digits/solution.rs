pub fn digit_sum(n: i64) -> i64 {
    if n < 10 { n } else { n % 10 + digit_sum(n / 10) }
}

pub fn reversed_digits(n: i64) -> i64 {
    let (mut rest, mut out) = (n, 0);
    while rest > 0 {
        out = out * 10 + rest % 10;
        rest /= 10;
    }
    out
}

pub fn is_palindrome(n: i64) -> bool {
    reversed_digits(n) == n
}
