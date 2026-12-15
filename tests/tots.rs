//! The tots runtime: delivery, ordering, lifetimes, panics, and nothing lost under contention.
#![cfg(feature = "tots")]

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};
use tato::tots::{Addr, Cx, Flow, Runtime, Tot};

/// Miri runs the same tests with the numbers turned down.
const fn scaled(n: usize) -> usize {
    if cfg!(miri) {
        if n / 500 > 4 {
            n / 500
        } else {
            4
        }
    } else {
        n
    }
}

/// A lost wake-up shows up as a hang, which is worth failing on. Miri takes most of a minute over some of these.
const PATIENCE: Duration = Duration::from_secs(if cfg!(miri) { 900 } else { 60 });

fn next<T>(r: &Receiver<T>) -> T {
    r.recv_timeout(PATIENCE).expect("nothing arrived")
}

/// Adds up what it is sent and reports the sum when asked.
struct Sum(i64);

enum Add {
    Num(i64),
    Report(Sender<i64>),
}

impl Tot for Sum {
    type Msg = Add;
    fn receive(&mut self, _: &mut Cx<'_, Self>, m: Add) -> Flow {
        match m {
            Add::Num(n) => {
                self.0 += n;
                Flow::Continue
            }
            Add::Report(to) => {
                let _ = to.send(self.0);
                Flow::Stop
            }
        }
    }
}

#[test]
fn a_tot_keeps_state_between_messages() {
    let rt = Runtime::with_workers(2);
    let a = rt.spawn(Sum(100));
    for n in 1..=10 {
        a.send(Add::Num(n)).ok().unwrap();
    }
    let (tx, rx) = channel();
    a.send(Add::Report(tx)).ok().unwrap();
    assert_eq!(next(&rx), 155);
    rt.wait_quiet();
    assert_eq!(rt.live(), 0);
    assert!(matches!(a.send(Add::Num(7)), Err(Add::Num(7))), "a stopped tot gives the message back");
}

/// Forwards to the next in line, and starts that one itself.
struct Link {
    left: usize,
    next: Option<Addr<Vec<usize>>>,
    done: Sender<Vec<usize>>,
}

impl Tot for Link {
    type Msg = Vec<usize>;
    fn start(&mut self, cx: &mut Cx<'_, Self>) -> Flow {
        if self.left > 0 {
            self.next = Some(cx.spawn(Link { left: self.left - 1, next: None, done: self.done.clone() }));
        }
        Flow::Continue
    }
    fn receive(&mut self, _: &mut Cx<'_, Self>, mut m: Vec<usize>) -> Flow {
        m.push(self.left);
        match &self.next {
            Some(n) => n.send(m).ok().unwrap(),
            None => self.done.send(m).unwrap(),
        }
        Flow::Stop
    }
}

#[test]
fn messages_move_without_copying() {
    let rt = Runtime::with_workers(3);
    let (done, rx) = channel();
    let n = scaled(2_000);
    let first = rt.spawn(Link { left: n, next: None, done });
    let m = Vec::with_capacity(n + 1);
    let at = m.as_ptr();
    first.send(m).unwrap();
    let m = next(&rx);
    assert_eq!(m, (0..=n).rev().collect::<Vec<_>>());
    assert_eq!(m.as_ptr(), at, "the same buffer went all the way down the line");
    rt.wait_quiet();
    assert_eq!(rt.live(), 0);
}

struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_add(1, SeqCst);
    }
}

struct Holder {
    _state: Counted,
    stop: bool,
}

impl Tot for Holder {
    type Msg = Counted;
    fn receive(&mut self, cx: &mut Cx<'_, Self>, _: Counted) -> Flow {
        cx.arena().alloc_slice_fill_copy(1000, 7u8);
        if self.stop {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }
}

#[test]
fn everything_is_dropped_exactly_once() {
    let (states, msgs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let rt = Runtime::with_workers(4);
    let n = scaled(1_000);
    let addrs: Vec<Addr<Counted>> = (0..n).map(|i| rt.spawn(Holder { _state: Counted(states.clone()), stop: i % 2 == 0 })).collect();
    for a in &addrs {
        for _ in 0..3 {
            // Half of them stop at the first; the rest of their messages come back or are dropped unread.
            let _ = a.send(Counted(msgs.clone()));
        }
    }
    rt.wait_quiet();
    assert_eq!(msgs.load(SeqCst), 3 * n);
    assert_eq!((states.load(SeqCst), rt.live()), (n / 2, (n - n / 2) as u64), "stopping frees the state at once, parking keeps it");
    drop(addrs);
    assert_eq!((states.load(SeqCst), rt.live()), (n, 0), "a parked tot goes with its last address");
}

#[test]
fn dropping_the_runtime_frees_what_is_queued() {
    let (states, msgs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let n = scaled(5_000);
    let rt = Runtime::with_workers(2);
    for _ in 0..n {
        let a = rt.spawn(Holder { _state: Counted(states.clone()), stop: false });
        a.send(Counted(msgs.clone())).ok().unwrap();
    }
    drop(rt);
    assert_eq!((states.load(SeqCst), msgs.load(SeqCst)), (n, n));
}

/// Answers, or panics when told to.
struct Fragile;

impl Tot for Fragile {
    type Msg = Option<Sender<&'static str>>;
    fn receive(&mut self, _: &mut Cx<'_, Self>, m: Self::Msg) -> Flow {
        match m {
            Some(to) => to.send("alive").unwrap(),
            None => panic!("told to"),
        }
        Flow::Continue
    }
}

#[test]
fn a_panic_ends_only_that_tot() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let rt = Runtime::with_workers(1);
    let (bad, good) = (rt.spawn(Fragile), rt.spawn(Fragile));
    bad.send(None).unwrap();
    rt.wait_quiet();
    std::panic::set_hook(hook);
    let (tx, rx) = channel();
    assert!(bad.send(Some(tx.clone())).is_err());
    good.send(Some(tx)).unwrap();
    assert_eq!(next(&rx), "alive");
    assert_eq!((rt.panics(), rt.live()), (1, 1));
}

/// Holds the only address of the next one.
struct Chained {
    _next: Option<Addr<()>>,
}

impl Tot for Chained {
    type Msg = ();
    fn receive(&mut self, _: &mut Cx<'_, Self>, _: ()) -> Flow {
        Flow::Stop
    }
}

/// Letting go of one tot can end a million, and this thread has only 2 MB of stack to do it on.
#[test]
fn a_long_chain_goes_without_recursion() {
    let rt = Runtime::with_workers(2);
    let n = scaled(200_000);
    let chain = |n: usize| (0..n).fold(None, |next, _| Some(rt.spawn(Chained { _next: next }))).unwrap();
    let here = chain(n);
    rt.wait_quiet();
    assert_eq!(rt.live(), n as u64);
    drop(here);
    assert_eq!(rt.live(), 0);
    chain(n).send(()).unwrap();
    rt.wait_quiet();
    assert_eq!(rt.live(), 0);
}

struct Grenade;

impl Drop for Grenade {
    fn drop(&mut self) {
        panic!("in a destructor");
    }
}

struct Armed {
    _state: Grenade,
    _also: Counted,
}

impl Tot for Armed {
    type Msg = ();
    fn receive(&mut self, _: &mut Cx<'_, Self>, _: ()) -> Flow {
        Flow::Stop
    }
}

/// Neither the worker nor whoever happens to drop the last address has to pay for a tot's destructor.
#[test]
fn a_panicking_destructor_harms_nobody() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let rt = Runtime::with_workers(1);
    let others = Arc::new(AtomicUsize::new(0));
    let new = || rt.spawn(Armed { _state: Grenade, _also: Counted(others.clone()) });
    let (stopped, let_go) = (new(), new());
    stopped.send(()).unwrap();
    rt.wait_quiet();
    assert_eq!((rt.panics(), rt.live()), (1, 1));
    drop(let_go);
    std::panic::set_hook(hook);
    assert_eq!((rt.panics(), rt.live(), others.load(SeqCst)), (2, 0, 2));
}

/// Whoever sends while the runtime is being dropped must not leave a tot in a queue that nobody reads any more.
#[test]
fn sending_during_shutdown_leaks_nothing() {
    let (states, msgs) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let rounds = scaled(500);
    for _ in 0..rounds {
        let rt = Runtime::with_workers(1);
        let a = rt.spawn(Holder { _state: Counted(states.clone()), stop: false });
        rt.wait_quiet();
        let start = Barrier::new(2);
        std::thread::scope(|s| {
            s.spawn(|| {
                let (a, msg) = (a, Counted(msgs.clone()));
                start.wait();
                a.send(msg).ok().unwrap();
            });
            start.wait();
            drop(rt);
        });
    }
    assert_eq!((states.load(SeqCst), msgs.load(SeqCst)), (rounds, rounds));
}

/// Keeps itself busy for ever by sending itself messages.
struct Hog(usize);

impl Tot for Hog {
    type Msg = ();
    fn receive(&mut self, cx: &mut Cx<'_, Self>, _: ()) -> Flow {
        self.0 -= 1;
        if self.0 == 0 {
            return Flow::Stop;
        }
        let _ = cx.me().send(());
        Flow::Continue
    }
}

#[test]
fn a_busy_tot_takes_turns() {
    let rt = Runtime::with_workers(1);
    let hog = rt.spawn(Hog(usize::MAX));
    hog.send(()).unwrap();
    let (tx, rx) = channel();
    let polite = rt.spawn(Fragile);
    polite.send(Some(tx)).unwrap();
    assert_eq!(next(&rx), "alive");
}

/// Hits every ball straight back, for ever.
struct Player(Option<Addr<Ball>>);

enum Ball {
    Meet(Addr<Ball>),
    Play,
}

impl Tot for Player {
    type Msg = Ball;
    fn receive(&mut self, _: &mut Cx<'_, Self>, m: Ball) -> Flow {
        match m {
            Ball::Meet(other) => self.0 = Some(other),
            Ball::Play => drop(self.0.as_ref().unwrap().send(Ball::Play)),
        }
        Flow::Continue
    }
}

/// Starts a rally and then spawns somebody who is not part of it.
struct Umpire(Sender<&'static str>);

impl Tot for Umpire {
    type Msg = ();
    fn start(&mut self, cx: &mut Cx<'_, Self>) -> Flow {
        let (a, b) = (cx.spawn(Player(None)), cx.spawn(Player(None)));
        a.send(Ball::Meet(b.clone())).ok().unwrap();
        b.send(Ball::Meet(a.clone())).ok().unwrap();
        a.send(Ball::Play).ok().unwrap();
        cx.spawn(Fragile).send(Some(self.0.clone())).unwrap();
        Flow::Stop
    }
    fn receive(&mut self, _: &mut Cx<'_, Self>, _: ()) -> Flow {
        Flow::Stop
    }
}

/// Two tots that only ever wake each other would otherwise keep jumping the queue.
#[test]
fn a_rally_does_not_starve_the_queue() {
    let rt = Runtime::with_workers(1);
    let (tx, rx) = channel();
    rt.spawn(Umpire(tx));
    assert_eq!(next(&rx), "alive");
}

/// Passes a countdown around a ring.
struct Ring {
    next: Option<Addr<Pass>>,
    seen: usize,
    done: Sender<usize>,
}

enum Pass {
    Join(Addr<Pass>),
    Token(usize),
    Quit,
}

impl Tot for Ring {
    type Msg = Pass;
    fn receive(&mut self, _: &mut Cx<'_, Self>, m: Pass) -> Flow {
        match m {
            Pass::Join(a) => self.next = Some(a),
            Pass::Token(n) => {
                self.seen += 1;
                if n == 0 {
                    self.done.send(self.seen).unwrap();
                } else {
                    self.next.as_ref().unwrap().send(Pass::Token(n - 1)).ok().unwrap();
                }
            }
            Pass::Quit => return Flow::Stop,
        }
        Flow::Continue
    }
}

#[test]
fn rings_under_contention() {
    for workers in [1, 2, 8] {
        let rt = Runtime::with_workers(workers);
        let (done, rx) = channel();
        let (size, tokens, hops) = (scaled(500).max(5), 16, scaled(20_000));
        let ring: Vec<Addr<Pass>> = (0..size).map(|_| rt.spawn(Ring { next: None, seen: 0, done: done.clone() })).collect();
        for (i, a) in ring.iter().enumerate() {
            a.send(Pass::Join(ring[(i + 1) % size].clone())).ok().unwrap();
        }
        for t in 0..tokens {
            ring[t * size / tokens].send(Pass::Token(hops)).ok().unwrap();
        }
        for _ in 0..tokens {
            assert!(next(&rx) > 0);
        }
        rt.wait_quiet();
        assert_eq!(rt.live(), size as u64, "a ring refers to itself, so it stays until told to quit");
        ring.iter().for_each(|a| a.send(Pass::Quit).ok().unwrap());
        rt.wait_quiet();
        assert_eq!(rt.live(), 0);
    }
}

/// Splits a range between two children until it is small, and adds the answers up.
struct Split {
    lo: u64,
    hi: u64,
    to: Parent,
    got: Vec<u64>,
}

enum Parent {
    Tot(Addr<u64>),
    Main(Sender<u64>),
}

impl Parent {
    fn tell(&self, n: u64) {
        match self {
            Parent::Tot(a) => a.send(n).unwrap(),
            Parent::Main(s) => s.send(n).unwrap(),
        }
    }
}

impl Tot for Split {
    type Msg = u64;
    fn start(&mut self, cx: &mut Cx<'_, Self>) -> Flow {
        if self.hi - self.lo <= 8 {
            self.to.tell((self.lo..self.hi).sum());
            return Flow::Stop;
        }
        let mid = self.lo + (self.hi - self.lo) / 2;
        for (lo, hi) in [(self.lo, mid), (mid, self.hi)] {
            cx.spawn(Split { lo, hi, to: Parent::Tot(cx.me()), got: vec![] });
        }
        Flow::Continue
    }
    fn receive(&mut self, _: &mut Cx<'_, Self>, n: u64) -> Flow {
        self.got.push(n);
        if self.got.len() < 2 {
            return Flow::Continue;
        }
        self.to.tell(self.got.iter().sum());
        Flow::Stop
    }
}

/// The result depends on the program, not on how many workers ran it or in what order.
#[test]
fn fork_and_join_is_the_same_on_any_number_of_workers() {
    let n = scaled(1 << 18) as u64;
    for workers in [1, 2, 3, 8, 32] {
        let rt = Runtime::with_workers(workers);
        for _ in 0..3 {
            let (tx, rx) = channel();
            rt.spawn(Split { lo: 0, hi: n, to: Parent::Main(tx), got: vec![] });
            assert_eq!(next(&rx), n * (n - 1) / 2);
        }
        rt.wait_quiet();
        assert_eq!(rt.live(), 0);
    }
}

/// Going to sleep and being woken is where a scheduler loses things, so do nothing else.
#[test]
fn no_wake_up_is_lost() {
    let rt = Runtime::with_workers(4);
    let (tx, rx) = channel();
    let a = rt.spawn(Fragile);
    for i in 0..scaled(20_000) {
        if i % 3 == 0 {
            rt.wait_quiet();
        }
        a.send(Some(tx.clone())).unwrap();
        assert_eq!(next(&rx), "alive");
    }
}

/// `Wait` keeps its worker until `Raise` has run.
enum Flag {
    Wait(Arc<AtomicUsize>, Sender<()>),
    Raise(Arc<AtomicUsize>),
}

impl Tot for Flag {
    type Msg = ();
    fn start(&mut self, _: &mut Cx<'_, Self>) -> Flow {
        match self {
            Flag::Raise(up) => up.store(1, SeqCst),
            Flag::Wait(up, done) => {
                let t = Instant::now();
                while up.load(SeqCst) == 0 && t.elapsed() < PATIENCE / 2 {
                    std::thread::yield_now();
                }
                if up.load(SeqCst) == 1 {
                    done.send(()).unwrap();
                }
            }
        }
        Flow::Stop
    }
    fn receive(&mut self, _: &mut Cx<'_, Self>, _: ()) -> Flow {
        Flow::Stop
    }
}

/// The worker that was woken for both of them cannot get to the second.
#[test]
fn work_behind_a_busy_tot_goes_to_another_worker() {
    let rt = Runtime::with_workers(2);
    for i in 0..scaled(5_000) {
        let up = Arc::new(AtomicUsize::new(0));
        let (done, rx) = channel();
        rt.spawn(Flag::Wait(up.clone(), done));
        rt.spawn(Flag::Raise(up));
        next(&rx);
        // Otherwise the workers are still up when the next two arrive.
        if i % 2 == 0 {
            rt.wait_quiet();
        }
    }
}

/// Dawdles, then counts itself.
struct Slow(bool, Arc<AtomicUsize>);

impl Tot for Slow {
    type Msg = ();
    fn start(&mut self, _: &mut Cx<'_, Self>) -> Flow {
        if self.0 {
            std::thread::sleep(Duration::from_micros(100));
        }
        self.1.fetch_add(1, SeqCst);
        Flow::Stop
    }
    fn receive(&mut self, _: &mut Cx<'_, Self>, _: ()) -> Flow {
        Flow::Stop
    }
}

#[test]
fn quiet_means_that_everything_has_run() {
    for workers in [1, 3] {
        let rt = Runtime::with_workers(workers);
        let ran = Arc::new(AtomicUsize::new(0));
        let mut spawned = 0;
        for i in 0..scaled(2_000) {
            for _ in 0..=i % 4 {
                rt.spawn(Slow(i % 8 == 0, ran.clone()));
                spawned += 1;
            }
            rt.wait_quiet();
            assert_eq!(ran.load(SeqCst), spawned, "{} workers, round {}", workers, i);
        }
    }
}

#[test]
fn many_threads_send_to_many_tots() {
    let rt = Runtime::with_workers(4);
    let sums: Vec<Addr<Add>> = (0..50).map(|_| rt.spawn(Sum(0))).collect();
    let (threads, each) = (4, scaled(50_000));
    std::thread::scope(|s| {
        for t in 0..threads {
            let sums = &sums;
            s.spawn(move || (0..each).for_each(|i| sums[(i * 7 + t) % sums.len()].send(Add::Num(1)).ok().unwrap()));
        }
    });
    let total: i64 = sums
        .iter()
        .map(|a| {
            let (tx, rx) = channel();
            a.send(Add::Report(tx)).ok().unwrap();
            next(&rx)
        })
        .sum();
    assert_eq!(total, (threads * each) as i64);
}
