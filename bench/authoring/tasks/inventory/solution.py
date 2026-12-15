def level(stock: list[Stock], sku: int) -> int:
    return next((entry.qty for entry in stock if entry.sku == sku), 0)


def store(stock: list[Stock], sku: int, qty: int) -> list[Stock]:
    if all(entry.sku != sku for entry in stock):
        return [*stock, Stock(sku, qty)]
    return [Stock(sku, qty) if entry.sku == sku else entry for entry in stock]


def apply(stock: list[Stock], movement: Movement) -> Result[list[Stock], LedgerError]:
    match movement:
        case Received(sku, qty):
            return Ok(store(stock, sku, level(stock, sku) + qty))
        case Counted(sku, qty):
            return Ok(store(stock, sku, qty))
        case Sold(sku, qty):
            left = level(stock, sku) - qty
            return Err(Oversold(sku, -left)) if left < 0 else Ok(store(stock, sku, left))


def replay(movements: list[Movement]) -> Result[list[Stock], LedgerError]:
    stock: list[Stock] = []
    for movement in movements:
        applied = apply(stock, movement)
        if isinstance(applied, Err):
            return applied
        stock = applied.value
    return Ok(stock)
