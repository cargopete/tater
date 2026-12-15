export function transfer(accounts: Account[], fromId: number, toId: number, amount: number): Result<Account[], TransferError> {
  if (amount <= 0) return { ok: false, error: { kind: "BadAmount" } };
  const from = accounts.find((account) => account.id === fromId);
  if (!from) return { ok: false, error: { kind: "UnknownAccount", id: fromId } };
  if (!accounts.some((account) => account.id === toId)) return { ok: false, error: { kind: "UnknownAccount", id: toId } };
  if (from.balance < amount) return { ok: false, error: { kind: "InsufficientFunds", missing: amount - from.balance } };
  const change = (id: number): number => (id === toId ? amount : 0) - (id === fromId ? amount : 0);
  return { ok: true, value: accounts.map(({ id, balance }) => ({ id, balance: balance + change(id) })) };
}
