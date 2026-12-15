pub fn transfer(accounts: Vec<Account>, from_id: i64, to_id: i64, amount: i64) -> Result<Vec<Account>, TransferError> {
    if amount <= 0 {
        return Err(TransferError::BadAmount);
    }
    let position = |id: i64| accounts.iter().position(|a| a.id == id).ok_or(TransferError::UnknownAccount(id));
    let (from, to) = (position(from_id)?, position(to_id)?);
    if accounts[from].balance < amount {
        return Err(TransferError::InsufficientFunds(amount - accounts[from].balance));
    }
    let mut accounts = accounts;
    accounts[from].balance -= amount;
    accounts[to].balance += amount;
    Ok(accounts)
}
