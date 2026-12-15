def subtotal(items: list[Item]) -> int:
    return sum(item.unit_cents * item.qty for item in items)


def total(items: list[Item], coupon: Coupon) -> int:
    before = subtotal(items)
    match coupon:
        case NoCoupon():
            return before
        case PercentOff(percent):
            return max(0, before - before * percent // 100)
        case CentsOff(cents):
            return max(0, before - cents)
