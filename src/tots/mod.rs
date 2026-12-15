//! A runtime for tots: very small actors on a work-stealing scheduler.
//!
//! A tot is a state machine that is resumed with a message and runs until it has nothing left to read. It owns its
//! state and an arena, and shares nothing, so it needs no locks. Parked, it is one allocation of 56 bytes plus its
//! state, with no stack, which is what makes a million of them unremarkable. The price is that a tot cannot stop in
//! the middle of a function: whatever it waits for has to arrive as a message.
//!
//! ```
//! use std::sync::mpsc::{channel, Sender};
//! use tato::tots::{Cx, Flow, Runtime, Tot};
//!
//! struct Doubler;
//!
//! impl Tot for Doubler {
//!     type Msg = (u32, Sender<u32>);
//!     fn receive(&mut self, _: &mut Cx<'_, Self>, (n, reply): Self::Msg) -> Flow {
//!         reply.send(2 * n).unwrap();
//!         Flow::Stop
//!     }
//! }
//!
//! let rt = Runtime::new();
//! let (tx, rx) = channel();
//! rt.spawn(Doubler).send((21, tx)).unwrap();
//! assert_eq!(rx.recv(), Ok(42));
//! ```
//!
//! This is a spike. `docs/jit-and-tots.md` says what is missing before tato programs can run on it.

mod inbox;
mod sched;

use bumpalo::Bump;
use inbox::{Chain, Inbox, Sent};
use sched::{Run, Shared, Worker};
use std::cell::{RefCell, UnsafeCell};
use std::sync::Arc;
use std::thread::JoinHandle;

/// Messages a tot may handle before it has to let others run.
const TURN: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// Ends the tot: its state and arena are freed now, and later sends fail.
    Stop,
}

pub trait Tot: Sized + Send + 'static {
    type Msg: Send + 'static;

    /// Runs once, as soon as a worker is free, before any message.
    fn start(&mut self, _cx: &mut Cx<'_, Self>) -> Flow {
        Flow::Continue
    }

    /// Handles one message. Messages from one sender arrive in the order they were sent.
    fn receive(&mut self, cx: &mut Cx<'_, Self>, msg: Self::Msg) -> Flow;
}

/// Where to send messages for a tot. A parked tot that nobody holds an address of can never run again and is freed.
pub struct Addr<M> {
    tot: Arc<dyn Deliver<M>>,
}

impl<M> Clone for Addr<M> {
    fn clone(&self) -> Self {
        Addr { tot: self.tot.clone() }
    }
}

impl<M: Send + 'static> Addr<M> {
    /// Moves `msg` to the tot, without copying what it points to. Gives it back if the tot has stopped.
    pub fn send(&self, msg: M) -> Result<(), M> {
        match self.tot.deliver(msg) {
            Sent::Queued => Ok(()),
            Sent::Wake => {
                self.tot.clone().resume();
                Ok(())
            }
            Sent::Closed(msg) => Err(msg),
        }
    }
}

/// What a tot can do while it runs.
pub struct Cx<'a, T: Tot> {
    me: &'a Arc<Cell<T>>,
    arena: &'a mut Option<Box<Bump>>,
}

impl<T: Tot> Cx<'_, T> {
    pub fn me(&self) -> Addr<T::Msg> {
        Addr { tot: self.me.clone() }
    }

    pub fn spawn<U: Tot>(&self, tot: U) -> Addr<U::Msg> {
        spawn(self.me.shared, tot)
    }

    /// Memory that lives exactly as long as this tot and is freed in one go. Allocated on first use.
    pub fn arena(&mut self) -> &Bump {
        self.arena.get_or_insert_with(Box::default)
    }
}

pub struct Runtime {
    shared: &'static Shared,
    threads: Vec<JoinHandle<()>>,
}

impl Runtime {
    /// One worker per core.
    pub fn new() -> Runtime {
        Runtime::with_workers(std::thread::available_parallelism().map_or(1, |n| n.get()))
    }

    pub fn with_workers(n: usize) -> Runtime {
        assert!(n > 0, "a runtime needs a worker");
        let (shared, queues) = Shared::new(n);
        // Leaked, so that a tot can refer to its scheduler without counting references on a line every core writes
        // to. A process has one runtime, and this is about 2 KB per worker.
        let shared: &'static Shared = Box::leak(Box::new(shared));
        let threads = queues.into_iter().enumerate().map(|(i, q)| {
            let w = std::thread::Builder::new().name(format!("tots-{}", i)).stack_size(crate::interp::STACK);
            w.spawn(move || Worker::new(shared, i, q).main()).expect("spawn worker thread")
        });
        Runtime { shared, threads: threads.collect() }
    }

    pub fn workers(&self) -> usize {
        self.threads.len()
    }

    /// Starts a tot. It begins to run as soon as a worker is free.
    pub fn spawn<T: Tot>(&self, tot: T) -> Addr<T::Msg> {
        spawn(self.shared, tot)
    }

    /// Blocks until every tot is parked or has ended. Do not call it while other threads are still sending.
    pub fn wait_quiet(&self) {
        self.shared.wait_quiet();
    }

    /// Tots that have not ended. Exact when the runtime is quiet.
    pub fn live(&self) -> u64 {
        self.shared.live()
    }

    /// Panics in tots, their destructors included. A panic ends the tot and goes no further.
    pub fn panics(&self) -> u64 {
        self.shared.panics()
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Runtime::new()
    }
}

/// Stops the workers after the turn they are on, without running what is still queued: for that, `wait_quiet` first.
/// Tots still parked are freed with their last address.
impl Drop for Runtime {
    fn drop(&mut self) {
        self.shared.stop();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        self.shared.drain();
    }
}

fn spawn<T: Tot>(shared: &'static Shared, tot: T) -> Addr<T::Msg> {
    let body = Body { state: State::New(tot), backlog: Chain::default(), arena: None };
    let cell = Arc::new(Cell { inbox: Inbox::new(), shared, body: UnsafeCell::new(body) });
    shared.count_spawn();
    shared.queue(cell.clone());
    Addr { tot: cell }
}

struct Cell<T: Tot> {
    inbox: Inbox<T::Msg>,
    shared: &'static Shared,
    /// Only for the worker that is running the tot.
    body: UnsafeCell<Body<T>>,
}

struct Body<T: Tot> {
    state: State<T>,
    /// Taken from the inbox and not handled yet.
    backlog: Chain<T::Msg>,
    arena: Option<Box<Bump>>,
}

enum State<T> {
    New(T),
    Running(T),
    Ended,
}

// SAFETY: `inbox` synchronises itself. `body` is touched only by whoever runs the tot, and by the inbox protocol that
// is one worker at a time, each ordered after the one before; so the parts only ever move, and need only be `Send`.
unsafe impl<T: Tot> Sync for Cell<T> {}
unsafe impl<T: Tot> Send for Cell<T> {}

trait Deliver<M>: Send + Sync {
    fn deliver(&self, msg: M) -> Sent<M>;
    /// Queues the tot. Only for the sender that was told to wake it.
    fn resume(self: Arc<Self>);
}

impl<T: Tot> Deliver<T::Msg> for Cell<T> {
    fn deliver(&self, msg: T::Msg) -> Sent<T::Msg> {
        self.inbox.send(msg)
    }
    fn resume(self: Arc<Self>) {
        self.shared.resume(self);
    }
}

/// Why a tot stopped handling messages.
enum Pause {
    Empty,
    TurnOver,
    Stop,
}

impl<T: Tot> Run for Cell<T> {
    fn run(self: Arc<Self>, w: &Worker) {
        let mut turn = TURN;
        loop {
            let pause = {
                // SAFETY: we were handed the tot by a queue, where it is at most once, and have not parked it since.
                let body = unsafe { &mut *self.body.get() };
                self.shared.catch(|| self.handle(body, &mut turn))
            };
            match pause {
                // Once parked, another worker may be running the tot already, so `body` must be out of scope.
                Some(Pause::Empty) if self.inbox.park() => return,
                Some(Pause::Empty) => {}
                Some(Pause::TurnOver) => return w.again(self),
                Some(Pause::Stop) | None => break,
            }
        }
        // SAFETY: we have it alone, as above, and will not touch it again.
        unsafe { self.end() }
    }
}

impl<T: Tot> Cell<T> {
    /// Closes the mailbox and frees what the tot owns.
    ///
    /// # Safety
    /// Only once, and only for whoever has the tot to itself: the worker running it, or the last address.
    unsafe fn end(&self) {
        let unread = self.inbox.close();
        // SAFETY: the caller has the tot to itself.
        let body = unsafe { &mut *self.body.get() };
        let state = std::mem::replace(&mut body.state, State::Ended);
        self.shared.count_end();
        bury(self.shared, (state, unread, std::mem::take(&mut body.backlog), body.arena.take()));
    }

    fn handle(self: &Arc<Self>, body: &mut Body<T>, turn: &mut usize) -> Pause {
        let Body { state, backlog, arena } = body;
        let mut cx = Cx { me: self, arena };
        if let State::New(_) = state {
            let State::New(mut tot) = std::mem::replace(state, State::Ended) else { unreachable!("just matched") };
            let flow = tot.start(&mut cx);
            *state = State::Running(tot);
            if flow == Flow::Stop {
                return Pause::Stop;
            }
        }
        let State::Running(tot) = state else { return Pause::Stop };
        loop {
            if backlog.is_empty() {
                *backlog = self.inbox.take();
                if backlog.is_empty() {
                    return Pause::Empty;
                }
            }
            if *turn == 0 {
                return Pause::TurnOver;
            }
            *turn -= 1;
            let Some(msg) = backlog.pop() else { return Pause::Empty };
            if tot.receive(&mut cx, msg) == Flow::Stop {
                return Pause::Stop;
            }
        }
    }
}

/// A tot nobody can reach any more ends here rather than in `run`.
impl<T: Tot> Drop for Cell<T> {
    fn drop(&mut self) {
        if !matches!(self.body.get_mut().state, State::Ended) {
            // SAFETY: nobody else can have a reference, and it has not ended before.
            unsafe { self.end() }
        }
    }
}

type Remains = (&'static Shared, Box<dyn Send>);

thread_local! {
    /// What is still to be dropped, while this thread is dropping what a tot owned.
    static BURIALS: RefCell<Option<Vec<Remains>>> = const { RefCell::new(None) };
}

/// Drops what a tot owned. It may have held the last address of another, and so on a million deep, so this does not
/// recurse: calls from inside only queue, and the outermost one works through them. Destructors are the tot's code
/// too: if they panic, that is counted and goes no further.
fn bury(shared: &'static Shared, remains: impl Send + 'static) {
    let mut remains = Some(remains);
    let queued = BURIALS.try_with(|b| match &mut *b.borrow_mut() {
        Some(waiting) => {
            waiting.push((shared, Box::new(remains.take())));
            true
        }
        idle => {
            *idle = Some(vec![]);
            false
        }
    });
    if queued == Ok(true) {
        return;
    }
    shared.catch(|| drop(remains));
    // An error means that this thread is exiting and has no queue any more, so nothing was put there.
    while let Ok(Some((shared, next))) = BURIALS.try_with(|b| {
        let mut b = b.borrow_mut();
        let next = b.as_mut().and_then(Vec::pop);
        if next.is_none() {
            *b = None;
        }
        next
    }) {
        shared.catch(|| drop(next));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Idle(u64);
    impl Tot for Idle {
        type Msg = u64;
        fn receive(&mut self, _: &mut Cx<'_, Self>, m: u64) -> Flow {
            self.0 += m;
            Flow::Continue
        }
    }

    #[test]
    fn a_parked_tot_is_small() {
        let arc_counts = 2 * size_of::<usize>();
        assert_eq!(arc_counts + size_of::<Cell<Idle>>(), 56 + size_of::<Idle>());
    }
}
