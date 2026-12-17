# Mutation measurements

Measured on 2026-12-17 with the debug binary on this macOS worker. These are
single runs, including baseline checks and process startup, not benchmarks.
Concurrent repository tests were running; wall times are not performance targets.

## Indexer

Command: `target/debug/tato mutate examples/nuthatch/indexer.tato`

```text
survivor OrderState:21: -Filled +Open
survivor OrderState:21: -Filled +PartiallyFilled
survivor OrderState:21: -Filled +Cancelled
survivor OrderState:23: -Cancelled +Filled
survivor Indexer:39: -Halted +Syncing
survivor Indexer:39: -Halted +Live
survivor Indexer:39: -Halted +Reorging
survivor Indexer:40: -Halted +Syncing
survivor Indexer:40: -Halted +Live
survivor Indexer:40: -Halted +Reorging
survivor Indexer:41: -Halted +Syncing
survivor Indexer:41: -Halted +Live
survivor Indexer:41: -Halted +Reorging
survivor balance_of:81: -requires i >= 0 +
survivor total_supply:91: -requires i >= 0 +
survivor all_non_negative:101: -requires i >= 0 +
survivor set_balance:111: -requires amount >= 0 +
survivor set_balance:112: -requires i >= 0 +
survivor apply_transfer:134: -requires amount > 0 +
survivor apply_transfer:135: -requires all_non_negative(bals, 0) +
survivor apply_fill:168: -requires qty > 0 +
survivor apply_fill:169: -requires qty <= remaining(o) +
survivor find_order:184: -requires i >= 0 +
survivor replace_order:193: -requires i >= 0 +
survivor price_of:205: -requires i >= 0 +
survivor set_price:214: -requires price >= 0 && price <= 10000 +
survivor set_price:215: -requires i >= 0 +
survivor set_price:218: -found +!(found)
survivor notional:233: -requires qty >= 0 +
survivor notional:234: -requires price >= 0 && price <= 10000 +
survivor process_reorg:333: -- ++
survivor process_all:367: -requires i >= 0 +
survivor dispatch_alerts:430: -requires i >= 0 +
survivor dispatch_alerts:436: -worth_posting(a) +!(worth_posting(a))
survivor dispatch_alerts:437: -+ +-
survivor print_balances:443: -requires i >= 0 +
survivor print_balances:449: -+ +-
survivor print_orders:455: -requires i >= 0 +
survivor print_orders:461: -+ +-
39/194 survivors; 3 timeouts; 8.745s wall time
```

Each `requires` survivor removes an input guard while the existing tests continue
using valid inputs. These need negative-input contract tests; passing valid inputs
does not demonstrate that a precondition is enforced.

The OrderState and Indexer survivors leave a legal machine but change an event's
destination. Existing tests and `never` constraints do not distinguish those
specific destinations. Add assertions for each listed event and source state.

`set_price` lacks an assertion distinguishing replacement of an existing market
from insertion when `found` is true. `process_reorg` lacks an assertion on the
resulting block height. `dispatch_alerts` lacks assertions on filtering and the
reported count; `print_balances` and `print_orders` lack output/traversal assertions.
These are coverage gaps, not claims that the mutants are equivalent.

The three timeouts remain inconclusive and are excluded from survivors.

## Raft

Command: `target/debug/tato mutate examples/raft/raft.tato --timeout-ms 10000`
The default one-second baseline deadline was insufficient on this worker.

```text
survivor Role:14: -Candidate +Follower
survivor Role:14: -Candidate +Leader
survivor Role:14: -Candidate +Removed
survivor Role:16: -Follower +Candidate
survivor Role:16: -Follower +Leader
survivor Role:16: -Follower +Removed
survivor Role:20: -Removed +Follower
survivor Role:20: -Removed +Candidate
survivor Role:20: -Removed +Leader
survivor Role:21: -Removed +Follower
survivor Role:21: -Removed +Candidate
survivor Role:21: -Removed +Leader
survivor Ballot:32: -Spent +Open
survivor Ballot:32: -Spent +Granted
survivor Ballot:33: -Spent +Granted
survivor majority:93: -requires size >= 1 +
survivor int_at:98: -requires i >= 0 +
survivor has_int:107: -requires i >= 0 +
survivor set_int:117: -requires j >= 0 +
survivor fill_int:128: -requires k >= 0 +
survivor term_at:135: -requires i >= 0 +
survivor term_at:142: -- ++
survivor take:151: -requires i >= 0 +
survivor drop:165: -requires i >= 0 +
survivor first_change:175: -requires i >= 0 +
survivor first_change:179: -list.get(new, i) == Some(e) +!(list.get(new, i) == Some(e))
survivor first_change:179: -== +!=
survivor first_change:179: -+ +-
survivor kv_set:185: -requires i >= 0 +
survivor new_node:194: -requires id >= 1 && id <= size +
survivor entry_state:217: -requires i >= 1 +
survivor fmt_entries:236: -requires i >= 0 +
survivor fmt_entries:240: -i == 0 +!(i == 0)
survivor fmt_entries:240: -== +!=
survivor fmt_pairs:247: -requires i >= 0 +
survivor fmt_pairs:251: -i == 0 +!(i == 0)
survivor fmt_pairs:251: -== +!=
survivor fmt_msg:263: -v.granted +!(v.granted)
survivor fmt_msg:264: -list.len(a.entries) == 0 +!(list.len(a.entries) == 0)
survivor fmt_msg:264: -== +!=
survivor fmt_msg:265: -r.success +!(r.success)
survivor leader_append_only:315: -!= +==
survivor leader_append_only:315: -!= +==
survivor leader_append_only:315: -!= +==
survivor raft_adopt_term:337: -requires t > n.term +
survivor raft_vote_requests:346: -requires p >= 1 +
survivor raft_on_request_vote:376: -requires r.to == n.id +
survivor raft_append_for:399: -requires p >= 1 && p <= l.size +
survivor raft_appends:406: -requires p >= 1 +
survivor raft_become_leader:420: -requires n.role == Role.Candidate +
survivor raft_become_leader:421: -requires list.len(n.votes) >= majority(n.size) +
survivor raft_on_vote:430: -requires v.to == n.id +
survivor raft_follow:447: -requires t >= n.term +
survivor raft_merge:464: -requires at >= 1 && j >= 0 +
survivor raft_merge:469: -+ +-
survivor raft_merge:473: -+ +-
survivor raft_commit_to:484: -requires k <= last_index(n.log) +
survivor raft_apply:496: -requires n.commit <= last_index(n.log) +
survivor raft_append_notes:518: -before.role == Role.Leader +!(before.role == Role.Leader)
survivor raft_append_notes:518: -== +!=
survivor raft_append_notes:519: -- ++
survivor raft_append_notes:520: -after.commit > before.commit +!(after.commit > before.commit)
survivor raft_append_notes:520: -> +<=
survivor raft_on_append:526: -requires a.to == n.id +
survivor raft_replicas:548: -requires p >= 1 +
survivor raft_replicas:553: -+ +-
survivor raft_replicas:553: -== +!=
survivor raft_replicas:553: ->= +<
survivor raft_advance_commit:560: -requires l.role == Role.Leader +
survivor raft_advance_commit:561: -requires k <= last_index(l.log) +
survivor entry_text:576: -requires i >= 1 +
survivor entry_text:578: -- ++
survivor raft_commit_notes:589: -after.commit > before.commit +!(after.commit > before.commit)
survivor raft_commit_notes:589: -> +<=
survivor raft_commit_notes:591: -> +<=
survivor raft_commit_notes:591: -!= +==
survivor raft_commit_notes:591: ->= +<
survivor raft_commit_notes:591: -< +>=
survivor raft_on_append_ack:601: -requires r.to == n.id +
survivor logs_match:669: -requires k >= 1 +
survivor pairs_safe:694: -requires i >= 0 && j >= 0 +
survivor new_nodes:714: -requires id >= 1 +
survivor replace_node:718: -requires i >= 0 +
survivor push_msgs:728: -requires i >= 0 +
survivor push_texts:737: -requires i >= 0 +
survivor tail_msgs:746: -requires i >= 0 +
survivor sim_new:755: -requires size >= 1 +
survivor sim_deliver:782: -+ +-
survivor sim_deliver:786: -+ +-
survivor fmt_ids:826: -requires i >= 0 +
survivor fmt_ids:830: -i == 0 +!(i == 0)
survivor fmt_ids:830: -== +!=
survivor status_lines:849: -requires i >= 0 +
survivor print_lines:884: -requires i >= 0 +
survivor print_lines:890: -+ +-
95/451 survivors; 14 timeouts; 202.346s wall time
```

As in Indexer, every removed `requires` survives valid-input tests. Negative-input
contract tests are needed for each listed guard. Role and Ballot mutations need
assertions for the changed event destinations; legality alone is insufficient.

The `fmt_*`, `status_lines`, `print_lines`, and `raft_append_notes` survivors
change presentation or traversal without an asserted output. `sim_deliver` changes
message accounting without an assertion on that counter. These need explicit
output and accounting checks.

`term_at` needs a check of its out-of-range sentinel. `first_change` needs cases
covering equal prefixes and changed entries. `raft_merge` needs assertions on
multi-entry replacement and its returned change index. The `leader_append_only`
survivors alter the guard of a contract helper while its preserved-log predicate
still holds on the tested inputs; directly test the helper against illegal log
changes as well as valid protocol executions.

These explanations identify missing observations, not equivalent-mutant proofs.
All 14 timeouts are inconclusive. The captured runs preceded the addition of
per-timeout location output; subsequent runs also print the owner and byte offset
for each timed-out candidate. No example contracts or tests were weakened.
