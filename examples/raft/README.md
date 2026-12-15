# raft: the Raft consensus core in Tater

A from-scratch rewrite of the core of [Raft](https://raft.github.io/raft.pdf) (Ongaro & Ousterhout,
2014) in Tater: leader election, log replication, the election restriction, log backtracking and the
Figure 8 commit rule, plus a deterministic three-server simulation that partitions the cluster, creates
two stale leaders, and heals. One file, no network access. The point is what Tater's checker and contracts
can guarantee about a consensus core, not to run a production cluster.

**Why Raft.** Tater's pitch is "the compiler is the reviewer": machines with `never` invariants, effect
rules, and runtime contracts. Raft is where those matter most. Its safety argument is a short list of
invariants (Figure 3 of the paper), its classic bugs are invariant breaks (double voting after a restart,
overwriting committed entries, a wall clock leaking into the core), and every real implementation splits
a pure state machine from an effectful transport. It also fits Tater v0.1's grammar without workarounds:
roles, ballots and log entries are finite-state machines, and the safety properties are plain `Bool`
functions over records and lists. The alternatives considered were a Stripe-style PaymentIntent + ledger
and the TCP (RFC 9293) state machine. TCP is one big machine with few cross-node invariants, a payment
ledger overlaps with the existing nuthatch showcase, and a jq-core example already exists on another branch.

```sh
cargo build --release
./target/release/tater check examples/raft/raft.tater
./target/release/tater view  examples/raft/raft.tater --mermaid    # the shape: 3 machines, 6 rules, contracts
./target/release/tater test  examples/raft/raft.tater              # 10 tests
./target/release/tater run   examples/raft/raft.tater              # the partition scenario, 74 lines of trace
./target/release/tater check --json examples/raft/broken_demo.tater # 6 errors, on purpose
./target/release/tater fix --dry-run examples/raft/broken_demo.tater # 1 safe edit; 5 need a human
```

## What is in `raft.tater`

| Piece | Tater feature | What it guarantees |
|---|---|---|
| `machine Role`: Follower / Candidate / Leader / Removed | machine | every state reachable, none stuck; leaders have no `election_timeout` transition, so `Role.election_timeout(Leader)` is an `Err`; a `Removed` server can never return (final) |
| `machine Ballot`: Open / Granted / Spent | machine + `never Granted ~> Open` | within a term a granted vote is never taken back; granting twice is an `Err` (`Ballot.grant(Granted)`) |
| `machine EntryState`: Appended / Committed / Applied / Truncated | machine + `never Committed ~> Truncated` | committed entries can't be truncated; truncation calls `EntryState.conflict`, which refuses committed entries at runtime; each entry is applied exactly once |
| `raft_on_request_vote` | `requires`/`ensures` | the term never decreases; `votes_once`: a vote cast in a term never moves to another candidate; the election restriction (§5.4.1) |
| `raft_on_append`, `raft_on_append_ack` | `ensures keeps_committed` | commitIndex never goes back, committed entries never change, nothing past commitIndex is applied |
| `raft_advance_commit` | `ensures commits_own_term` | Figure 8: a leader only commits by counting replicas of an entry from its own term |
| `raft_propose`, `raft_handle` | `ensures leader_append_only` | Leader Append-Only: a leader never overwrites its own log |
| `raft_follow` | `Err` | two leaders in one term is reported as a broken invariant, not handled |
| `sim_deliver`, `sim_timeout`, `sim_write`, `sim_heartbeat`, `sim_scenario` | `ensures cluster_safe(result)` | after **every** message delivery, all of Figure 3 is checked across every pair of servers: Election Safety, Log Matching, Leader Completeness, State Machine Safety |
| 23 `raft_*` fns, 13 `sim_*` fns | 6 `rule`s | the consensus core never does `io`, `net` or `time`, and the simulator never does `io`, `net` or `time` (checked transitively). Time and the network come in as data; only `main` and `print_lines` print |
| `Msg` with 4 variants | exhaustive `match` | add an RPC and every dispatcher that forgot it fails to check (E0204) |

43 `requires` and 25 `ensures` in total; `tater view` lists them all next to each signature, without bodies.

All five Figure 3 properties are enforced as runtime contracts: four pairwise over the cluster
(`cluster_safe`, after each delivery) and Leader Append-Only per handler (`leader_append_only`).
`tests/raft.rs` checks that they really fire: a cluster with two leaders in term 1 fails
`ensures cluster_safe(result)` on the next delivery (E0404), and calling `raft_adopt_term` with an old
term, `raft_become_leader` on a follower, or `raft_commit_to` past the end of the log fails a `requires` (E0403).

## The scenario (`tater run`)

`sim_scenario` is pure: it returns the cluster with its trace as data, and `main` prints it. Three servers,
FIFO message delivery, partitions drop messages in both directions:

1. n1 times out and wins term 1; `x=1` commits everywhere.
2. n1 is partitioned away but still thinks it leads, and accepts `x=99`. That write can never commit.
3. The majority side elects n2 in term 2 and commits `x=2`. Two servers now believe they lead, in
   different terms, so Election Safety holds.
4. Heal: n2's heartbeat makes n1 step down and **truncate its uncommitted `x=99`**.
5. n3 drops out and n2 commits `y=3` with n1. Then n2 drops out and n3 comes back with a stale log, stands
   for term 3, and is **refused by the election restriction**.
6. n1 wins term 4. n3 is missing an entry, so n1 **backs up `next[n3]` and retries**. n1 now holds `y=3`
   (term 2) on a majority but **does not commit it by counting (Figure 8)**. It commits `z=4` (term 4),
   which commits `y=3` indirectly.
7. Heal: the term-2 leader n2 steps down. All three servers end with the same log, commit index and kv.

Excerpt of the real output (full run: 74 lines, deterministic, byte-identical across runs):

```
8. n2 drops out, n3 returns and stands with a stale log
  ~ partition: n2 cut off
  n3 times out and stands for term 3 (log 2@t2)
  n1 refuses n3 in term 3: candidate log 2@t2 is behind 3@t2 (election restriction)
    lost: n3 -> n2 RequestVote(t3, last 2@t2)
9. n1 stands for term 4
  n1 times out and stands for term 4 (log 3@t2)
    lost: n1 -> n2 RequestVote(t4, last 3@t2)
  n3 votes for n1 in term 4
  n1 wins term 4 with 2/3 votes and becomes leader
    lost: n1 -> n2 heartbeat(t4)
  n3 has no entry 3@t2, tells n1 to back up
  n1 backs next[n3] up to 3 and retries
  n1 has y=3@t2 on 2/3 servers but will not commit it by counting: it is from term 2, not 4 (Figure 8)
10. client writes z=4 to n1
  n1 (leader of term 4) appends z=4@t4 at index 4
    lost: n1 -> n2 AppendEntries(t4, [z=4@t4])
  n1 commits through index 4 (on 2/3 servers), kv {x=2, y=3, z=4}
11. heal: the term-2 leader n2 rejoins
  ~ partition healed
  n2 steps down: it led term 2, now sees term 4
  n2 commits through index 4, kv {x=2, y=3, z=4}
  n3 commits through index 4, kv {x=2, y=3, z=4}
  | n1 LEADER t4 log [x=1@t1, x=2@t2, y=3@t2, z=4@t4] commit 4 kv {x=2, y=3, z=4}
  | n2 follower t4 log [x=1@t1, x=2@t2, y=3@t2, z=4@t4] commit 4 kv {x=2, y=3, z=4}
  | n3 follower t4 log [x=1@t1, x=2@t2, y=3@t2, z=4@t4] commit 4 kv {x=2, y=3, z=4}
48 messages delivered, 11 lost to partitions; Figure 3 safety checked after every delivery
=> Ok(())
```

## The machines (`tater view --mermaid`, copied from real output)

```mermaid
stateDiagram-v2
  [*] --> Follower
  Follower --> Candidate: election_timeout
  Candidate --> Candidate: election_timeout
  Candidate --> Leader: win_election
  Candidate --> Follower: discover_leader
  Follower --> Follower: higher_term
  Candidate --> Follower: higher_term
  Leader --> Follower: higher_term
  Follower --> Removed: remove
  Candidate --> Removed: remove
  Leader --> Removed: remove
  Removed --> [*]
```

```mermaid
stateDiagram-v2
  [*] --> Open
  Open --> Granted: grant
  Open --> Spent: close
  Granted --> Spent: close
  Spent --> [*]
```

```mermaid
stateDiagram-v2
  [*] --> Appended
  Appended --> Committed: commit
  Committed --> Applied: apply
  Appended --> Truncated: conflict
  Applied --> [*]
  Truncated --> [*]
```

`tater view` prints the `never` lines next to each machine (`never Granted ~> Open`,
`never Committed ~> Truncated`); the checker proves them by BFS over the transition graph. Mermaid has no
syntax for them, so they are not in the diagrams.

## `broken_demo.tater`: five classic Raft bugs

Kept broken on purpose (do not fix it in place). `tater check --json` reports 6 errors:

| Bug | Code | Fix |
|---|---|---|
| 1. **Split brain**: a crash-recovery path `on restart: Granted -> Open` forgets `votedFor`, so a server can vote twice in one term | **E0505** `` `never Granted ~> Open` is violated by the path Granted --restart--> Open `` | none (delete the transition, persist the vote) |
| 2. **Lost writes**: `on overwrite: Committed -> Truncated` lets a leader rewrite a committed entry | **E0505** `` `never Committed ~> Truncated` is violated by the path Committed --overwrite--> Truncated `` | none |
| 3. **Nondeterminism**: `raft_election_due` calls `time.now()` inside the pure core | **E0601** (rule "consensus core never reads the clock") and **E0301** | E0301's fix is only `suggested`, because declaring `time` would just trade it for E0601; the right change is passing time in |
| 4. The shell's `trace` prints without declaring `io` | **E0301** | `safe`: adds `uses {io}` |
| 5. `InstallSnapshot` (§7) was added to `Msg`, `raft_kind` was not updated | **E0204** | `suggested`: inserts an arm with `todo()` |

The first lines of the JSON (NDJSON, one diagnostic per line; full snapshot in
`tests/golden/raft_broken_demo.json`):

```json
{"code":"E0505","severity":"error","slug":"never-violated","message":"`never Granted ~> Open` is violated by the path Granted --restart--> Open","file":"broken_demo.tater","span":{"start":{"line":15,"col":3,"byte":596},"end":{"line":15,"col":24,"byte":617}},"notes":[{"message":"the path starts with this transition","span":{"start":{"line":12,"col":3,"byte":511},"end":{"line":12,"col":30,"byte":538}}}],"fixes":[],"explain":"tater explain E0505"}
{"code":"E0505","severity":"error","slug":"never-violated","message":"`never Committed ~> Truncated` is violated by the path Committed --overwrite--> Truncated","file":"broken_demo.tater","span":{"start":{"line":28,"col":3,"byte":1041},"end":{"line":28,"col":31,"byte":1069}},"notes":[{"message":"the path starts with this transition","span":{"start":{"line":27,"col":3,"byte":1002},"end":{"line":27,"col":39,"byte":1038}}}],"fixes":[],"explain":"tater explain E0505"}
...
{"summary":{"errors":6,"warnings":0,"ok":false}}
```

`tater fix --dry-run` applies exactly one edit, the only one that is safe without review:

```
--- broken_demo.tater
+++ broken_demo.tater (fixed)
@@ line 41 @@
+fn trace(line: Text) -> Unit uses {io} {
@@ line 41 @@
-fn trace(line: Text) -> Unit {
1 safe edit(s) would be applied
5 diagnostic(s) remain; they need a `suggested` fix or a manual change (run `tater check`)
```

The other five need a human, as they should: there is no mechanical fix for a violated safety
invariant, and auto-declaring `time` in the consensus core would only move the error.

## Simplifications (honest list)

- **Static vs runtime.** The `never` properties are proven statically, but only over each machine's
  transition graph. Cross-server properties (Election Safety, Log Matching, Leader Completeness, State
  Machine Safety) are runtime contracts checked on every simulated step, not proofs. Tater v0.1 has no
  SMT/model checking, so this is testing with strong oracles, not verification.
- **Data flow is not checked.** A machine guarantees its transition graph, not that code always goes
  through it: a careless edit could still write `ballot: Ballot.Open` directly. The contracts
  (`votes_once`, `keeps_committed`) are the backstop for that.
- **Scope.** No persistence/crash-restart model, no membership changes beyond the `Removed` state, no log
  compaction/snapshots (`InstallSnapshot` exists only in the broken demo), no client sessions or
  linearizable reads, no PreVote. Timeouts are explicit events in the script instead of randomized timers.
- **The network** is an in-memory FIFO queue. Partitions drop messages; there is no reordering or
  duplication. A real transport would be the only `uses {net}` code, outside the `raft_*`/`sim_*` rules.
- Tater v0.1 has no record update syntax, maps or generics, so state changes rebuild records
  (`with_term`, `with_log`, ...) and per-peer leader state is a `List<Int>` indexed by id - 1.
