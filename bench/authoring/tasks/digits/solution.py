def digit_sum(n: int) -> int:
    return sum(int(d) for d in str(n))


def reversed_digits(n: int) -> int:
    return int(str(n)[::-1])


def is_palindrome(n: int) -> bool:
    return str(n) == str(n)[::-1]
