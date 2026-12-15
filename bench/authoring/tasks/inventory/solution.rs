pub fn level(stock: Vec<Stock>, sku: i64) -> i64 {
    stock.iter().find(|entry| entry.sku == sku).map_or(0, |entry| entry.qty)
}

fn store(mut stock: Vec<Stock>, sku: i64, qty: i64) -> Vec<Stock> {
    match stock.iter_mut().find(|entry| entry.sku == sku) {
        Some(entry) => entry.qty = qty,
        None => stock.push(Stock { sku, qty }),
    }
    stock
}

pub fn apply(stock: Vec<Stock>, movement: Movement) -> Result<Vec<Stock>, LedgerError> {
    match movement {
        Movement::Received(sku, qty) => {
            let before = level(stock.clone(), sku);
            Ok(store(stock, sku, before + qty))
        }
        Movement::Counted(sku, qty) => Ok(store(stock, sku, qty)),
        Movement::Sold(sku, qty) => {
            let left = level(stock.clone(), sku) - qty;
            if left < 0 { Err(LedgerError::Oversold(sku, -left)) } else { Ok(store(stock, sku, left)) }
        }
    }
}

pub fn replay(movements: Vec<Movement>) -> Result<Vec<Stock>, LedgerError> {
    movements.into_iter().try_fold(vec![], apply)
}
