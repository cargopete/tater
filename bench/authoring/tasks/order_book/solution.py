def buy(asks: list[Ask], qty: int, limit: int) -> Fill:
    filled = cost = 0
    left: list[Ask] = []
    for ask in asks:
        taken = min(ask.qty, qty - filled) if ask.price <= limit else 0
        filled += taken
        cost += taken * ask.price
        if taken < ask.qty:
            left.append(Ask(ask.price, ask.qty - taken))
    return Fill(filled, cost, left)
