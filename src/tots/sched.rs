//! Work-stealing workers.
//!
//! Each worker has a queue of its own, takes from the shared one now and then, and steals when it runs dry. A worker
//! that finds nothing parks; whoever makes work available wakes one, unless another is already looking.

use crossbeam_deque::{Injector, Steal, Stealer, Worker as Queue};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{fence, AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::Thread;

/// A tot that is ready to run. Whoever holds it runs it or drops it.
pub type Task = Arc<dyn Run>;

pub trait Run: Send + Sync {
    /// Runs until the tot parks, stops or has used up its turn.
    fn run(self: Arc<Self>, w: &Worker);
}

/// Every this many turns a worker looks at the shared queue first, so that it cannot starve.
const SHARED_EVERY: u32 = 61;

/// How often in a row a tot woken by the one before it may jump the queue.
const JUMPS: u32 = 16;

/// One cache line per worker, so that counting does not make them contend.
#[repr(align(128))]
#[derive(Default)]
struct Counters {
    spawned: AtomicU64,
    ended: AtomicU64,
}

#[derive(Default)]
struct Sleeper {
    thread: OnceLock<Thread>,
    woken: AtomicBool,
}

pub struct Shared {
    queue: Injector<Task>,
    stealers: Vec<Stealer<Task>>,
    /// Workers asleep in the low half, workers looking for work in the high half.
    idle: AtomicU64,
    asleep: Mutex<Vec<usize>>,
    sleepers: Vec<Sleeper>,
    /// Signalled when the last worker falls asleep.
    quiet: Condvar,
    quiet_lock: Mutex<()>,
    stop: AtomicBool,
    panics: AtomicU64,
    /// One per worker, and one for every other thread.
    counters: Vec<Counters>,
}

const LOOKING: u64 = 1 << 32;

thread_local! {
    static CURRENT: Cell<*const Worker> = const { Cell::new(ptr::null()) };
}

pub struct Worker {
    shared: &'static Shared,
    index: usize,
    queue: Queue<Task>,
    /// Woken by the tot that is running now, and next in line: its message is still in cache.
    next: Cell<Option<Task>>,
    looking: Cell<bool>,
    rng: Cell<u32>,
}

impl Shared {
    pub fn new(workers: usize) -> (Shared, Vec<Queue<Task>>) {
        let queues: Vec<Queue<Task>> = (0..workers).map(|_| Queue::new_fifo()).collect();
        let shared = Shared {
            queue: Injector::new(),
            stealers: queues.iter().map(|q| q.stealer()).collect(),
            idle: AtomicU64::new(0),
            asleep: Mutex::new(Vec::with_capacity(workers)),
            sleepers: (0..workers).map(|_| Sleeper::default()).collect(),
            quiet: Condvar::new(),
            quiet_lock: Mutex::new(()),
            stop: AtomicBool::new(false),
            panics: AtomicU64::new(0),
            counters: (0..=workers).map(|_| Counters::default()).collect(),
        };
        (shared, queues)
    }

    /// The worker this thread is, if it belongs to this runtime.
    fn here(&self) -> Option<&Worker> {
        let w = CURRENT.get();
        // SAFETY: `CURRENT` is set only while `Worker::main` runs on this thread, which borrows the worker throughout.
        // The reference cannot leave this thread, because `Worker` is not `Sync`.
        let w = unsafe { w.as_ref() }?;
        ptr::eq(w.shared, self).then_some(w)
    }

    fn counters(&self) -> &Counters {
        &self.counters[self.here().map_or(self.counters.len() - 1, |w| w.index)]
    }

    pub fn count_spawn(&self) {
        self.counters().spawned.fetch_add(1, Ordering::Relaxed);
    }

    pub fn count_end(&self) {
        self.counters().ended.fetch_add(1, Ordering::Relaxed);
    }

    /// Tots spawned and not yet ended. Exact once the runtime is quiet.
    pub fn live(&self) -> u64 {
        // Ends first: a tot that ends between the two sums then counts as live, never as minus one.
        let ended: u64 = self.counters.iter().map(|c| c.ended.load(Ordering::Acquire)).sum();
        let spawned: u64 = self.counters.iter().map(|c| c.spawned.load(Ordering::Acquire)).sum();
        spawned.saturating_sub(ended)
    }

    /// Runs a tot's code. A panic in it is counted and goes no further.
    pub fn catch<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        let r = catch_unwind(AssertUnwindSafe(f));
        if r.is_err() {
            self.panics.fetch_add(1, Ordering::Relaxed);
        }
        r.ok()
    }

    pub fn panics(&self) -> u64 {
        self.panics.load(Ordering::Relaxed)
    }

    /// Queues a new tot behind the ones already waiting.
    pub fn queue(&self, t: Task) {
        match self.here() {
            Some(w) => w.queue.push(t),
            None => {
                self.queue.push(t);
                // Checked after the push, so that a tot pushed while the runtime stops is found here or by its last
                // `drain`.
                if self.stop.load(Ordering::SeqCst) {
                    return self.drain();
                }
            }
        }
        self.wake_one();
    }

    /// Queues a parked tot that has just been sent a message, ahead of the others if a tot on this worker sent it.
    pub fn resume(&self, t: Task) {
        let Some(w) = self.here() else { return self.queue(t) };
        if let Some(jumped) = w.next.replace(Some(t)) {
            w.queue.push(jumped);
            self.wake_one();
        }
    }

    /// Call after making work visible. Wakes a worker unless one is already looking: that one will find it.
    fn wake_one(&self) {
        // Pairs with the fence in `has_work`.
        fence(Ordering::SeqCst);
        let idle = self.idle.load(Ordering::Relaxed);
        if idle >= LOOKING || idle == 0 {
            return;
        }
        let mut asleep = self.asleep.lock().unwrap();
        if let Some(i) = asleep.pop() {
            // On the sleeper's behalf, so that the next caller already sees someone looking.
            self.idle.fetch_add(LOOKING - 1, Ordering::SeqCst);
            drop(asleep);
            self.wake(i);
        }
    }

    fn wake(&self, i: usize) {
        self.sleepers[i].woken.store(true, Ordering::Release);
        if let Some(t) = self.sleepers[i].thread.get() {
            t.unpark();
        }
    }

    /// Call after changing `idle`: the fence pairs with the one in `wake_one`, so that either we see the work here or
    /// whoever queued it sees the change.
    fn has_work(&self) -> bool {
        fence(Ordering::SeqCst);
        !self.queue.is_empty() || self.stealers.iter().any(|s| !s.is_empty())
    }

    /// Blocks until nothing is running or queued. The caller must not be racing its own sends from other threads.
    pub fn wait_quiet(&self) {
        assert!(self.here().is_none(), "a tot that waits for every tot waits for itself");
        let mut g = self.quiet_lock.lock().unwrap();
        // The queue first: if it is empty and everyone is asleep after that, nobody took work from it in between.
        while !(self.queue.is_empty() && self.idle.load(Ordering::SeqCst) == self.sleepers.len() as u64) {
            g = self.quiet.wait(g).unwrap();
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        for i in 0..self.sleepers.len() {
            self.wake(i);
        }
    }

    /// Drops whatever is in the shared queue. Only for a runtime that has been stopped.
    pub fn drain(&self) {
        loop {
            match self.queue.steal() {
                Steal::Success(t) => drop(t),
                Steal::Retry => {}
                Steal::Empty => return,
            }
        }
    }
}

impl Worker {
    pub fn new(shared: &'static Shared, index: usize, queue: Queue<Task>) -> Worker {
        Worker { shared, index, queue, next: Cell::new(None), looking: Cell::new(false), rng: Cell::new(index as u32 * 2 + 1) }
    }

    pub fn main(self) {
        self.shared.sleepers[self.index].thread.get_or_init(std::thread::current);
        CURRENT.set(&self);
        let mut turn = 0u32;
        let mut jumps = 0;
        while !self.shared.stop.load(Ordering::Acquire) {
            turn = turn.wrapping_add(1);
            let shared_first = if turn.is_multiple_of(SHARED_EVERY) { self.shared.queue.steal().success() } else { None };
            let t = shared_first.or_else(|| self.own(&mut jumps)).or_else(|| self.look());
            match t {
                Some(t) => {
                    self.found();
                    t.run(&self);
                }
                None => self.sleep(),
            }
        }
        // Dropping a tot can send messages, and so queue more of them here.
        while self.own(&mut jumps).is_some() {}
        CURRENT.set(ptr::null());
    }

    /// Gives up the turn: back of this worker's queue.
    pub fn again(&self, t: Task) {
        self.queue.push(t);
        self.shared.wake_one();
    }

    fn own(&self, jumps: &mut u32) -> Option<Task> {
        match self.next.take() {
            Some(t) if *jumps < JUMPS => {
                *jumps += 1;
                return Some(t);
            }
            Some(t) => self.queue.push(t),
            None => {}
        }
        *jumps = 0;
        self.queue.pop()
    }

    /// Steals from the shared queue or another worker.
    fn look(&self) -> Option<Task> {
        if !self.looking.replace(true) {
            self.shared.idle.fetch_add(LOOKING, Ordering::SeqCst);
        }
        for round in 0..4 {
            if let Some(t) = self.steal() {
                return Some(t);
            }
            (0..1 << (4 + round)).for_each(|_| std::hint::spin_loop());
        }
        None
    }

    /// Has work, so is not looking any more. If everybody relied on this worker to look and there is more, somebody
    /// else has to take over.
    fn found(&self) {
        if self.looking.replace(false) {
            let last = self.shared.idle.fetch_sub(LOOKING, Ordering::SeqCst) < 2 * LOOKING;
            if last && self.shared.has_work() {
                self.shared.wake_one();
            }
        }
    }

    fn steal(&self) -> Option<Task> {
        let n = self.shared.stealers.len();
        let from = self.random() as usize % n;
        loop {
            let mut retry = false;
            let mut attempt = |s: Steal<Task>| match s {
                Steal::Success(t) => Some(t),
                Steal::Retry => {
                    retry = true;
                    None
                }
                Steal::Empty => None,
            };
            if let Some(t) = attempt(self.shared.queue.steal_batch_and_pop(&self.queue)) {
                return Some(t);
            }
            for i in (from..n).chain(0..from).filter(|i| *i != self.index) {
                if let Some(t) = attempt(self.shared.stealers[i].steal_batch_and_pop(&self.queue)) {
                    return Some(t);
                }
            }
            if !retry {
                return None;
            }
        }
    }

    /// Parks until woken. Entered while looking, and left the same way.
    fn sleep(&self) {
        let s = self.shared;
        let me = &s.sleepers[self.index];
        {
            let mut asleep = s.asleep.lock().unwrap();
            asleep.push(self.index);
            s.idle.fetch_sub(LOOKING - 1, Ordering::SeqCst);
        }
        if s.has_work() || s.stop.load(Ordering::SeqCst) {
            let mut asleep = s.asleep.lock().unwrap();
            if let Some(at) = asleep.iter().position(|i| *i == self.index) {
                asleep.swap_remove(at);
                s.idle.fetch_add(LOOKING - 1, Ordering::SeqCst);
                return;
            }
            // Somebody has picked us to wake already, so the wake-up is on its way and has to be consumed.
        } else if s.idle.load(Ordering::SeqCst) == s.sleepers.len() as u64 {
            let _g = s.quiet_lock.lock().unwrap();
            s.quiet.notify_all();
        }
        while !me.woken.swap(false, Ordering::Acquire) {
            std::thread::park();
        }
    }

    fn random(&self) -> u32 {
        let mut x = self.rng.get();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng.set(x);
        x
    }
}
