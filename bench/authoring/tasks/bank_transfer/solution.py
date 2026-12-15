def transfer(accounts: list[Account], from_id: int, to_id: int, amount: int) -> Result[list[Account], TransferError]:
    if amount <= 0:
        return Err(BadAmount())
    balances = {account.id: account.balance for account in accounts}
    for id in (from_id, to_id):
        if id not in balances:
            return Err(UnknownAccount(id))
    if balances[from_id] < amount:
        return Err(InsufficientFunds(amount - balances[from_id]))
    balances[from_id] -= amount
    balances[to_id] += amount
    return Ok([Account(account.id, balances[account.id]) for account in accounts])
