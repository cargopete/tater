//! A mailbox that is also the tot's scheduling state, in one word.
//!
//! The word is `EMPTY` (the tot is queued or running and nothing has arrived), a chain of messages with the newest
//! first (queued or running), `IDLE` (parked, and whoever sends next must queue it) or `CLOSED`. Because only the
//! sender that replaces `IDLE` queues the tot, it is never queued twice, and whoever is running it has it alone.

use std::marker::PhantomData;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

const EMPTY: usize = 0;
const IDLE: usize = 1;
const CLOSED: usize = 2;

/// Links are addresses rather than pointers. Between a sender's load and its exchange, the newest node can be freed
/// and another allocated in its place; the link must then mean the new one, which a pointer would not.
struct Node<M> {
    next: usize,
    msg: M,
}

fn node<M>(addr: usize) -> *mut Node<M> {
    ptr::with_exposed_provenance_mut(addr)
}

pub enum Sent<M> {
    /// The tot is already queued or running and will get to it.
    Queued,
    /// The tot was parked: the caller now has to queue it.
    Wake,
    /// The tot has stopped. Here is the message back.
    Closed(M),
}

pub struct Inbox<M> {
    head: AtomicUsize,
    owns: PhantomData<Node<M>>,
}

// SAFETY: messages move through an inbox and are never shared, so `M: Send` is all it takes.
unsafe impl<M: Send> Sync for Inbox<M> {}

impl<M> Inbox<M> {
    /// For a tot that is about to be queued.
    pub fn new() -> Inbox<M> {
        Inbox { head: AtomicUsize::new(EMPTY), owns: PhantomData }
    }

    pub fn send(&self, msg: M) -> Sent<M> {
        let new = Box::into_raw(Box::new(Node { next: EMPTY, msg }));
        let mut cur = self.head.load(Ordering::Relaxed);
        loop {
            if cur == CLOSED {
                // SAFETY: `new` was never published, so it is still ours.
                return Sent::Closed(unsafe { Box::from_raw(new) }.msg);
            }
            // SAFETY: as above, until the exchange below succeeds.
            unsafe { (*new).next = if cur == IDLE { EMPTY } else { cur } };
            // Release publishes the message. Acquire matters when waking: it orders the last run of the tot, which
            // ended by releasing `IDLE`, before the next one.
            match self.head.compare_exchange_weak(cur, new.expose_provenance(), Ordering::AcqRel, Ordering::Relaxed) {
                Ok(IDLE) => return Sent::Wake,
                Ok(_) => return Sent::Queued,
                Err(now) => cur = now,
            }
        }
    }

    /// Everything sent so far, oldest first. Only for whoever is running the tot.
    pub fn take(&self) -> Chain<M> {
        if self.head.load(Ordering::Relaxed) == EMPTY {
            return Chain::default();
        }
        Chain::reversed(self.head.swap(EMPTY, Ordering::Acquire))
    }

    /// Parks the tot unless a message has arrived. After `true`, another worker may already be running it.
    pub fn park(&self) -> bool {
        self.head.compare_exchange(EMPTY, IDLE, Ordering::Release, Ordering::Relaxed).is_ok()
    }

    /// Refuses messages from now on and returns the ones nobody read.
    pub fn close(&self) -> Chain<M> {
        match self.head.swap(CLOSED, Ordering::AcqRel) {
            IDLE | CLOSED => Chain::default(),
            newest => Chain::reversed(newest),
        }
    }
}

impl<M> Drop for Inbox<M> {
    fn drop(&mut self) {
        self.close();
    }
}

/// Messages owned by whoever holds the chain, oldest first.
pub struct Chain<M> {
    head: usize,
    owns: PhantomData<Node<M>>,
}

impl<M> Default for Chain<M> {
    fn default() -> Self {
        Chain { head: EMPTY, owns: PhantomData }
    }
}

impl<M> Chain<M> {
    fn reversed(mut newest: usize) -> Chain<M> {
        let mut head = EMPTY;
        while newest != EMPTY {
            // SAFETY: the swap that produced `newest` made every node in it ours.
            let next = unsafe { std::mem::replace(&mut (*node::<M>(newest)).next, head) };
            head = newest;
            newest = next;
        }
        Chain { head, owns: PhantomData }
    }

    pub fn is_empty(&self) -> bool {
        self.head == EMPTY
    }

    pub fn pop(&mut self) -> Option<M> {
        if self.is_empty() {
            return None;
        }
        // SAFETY: the chain owns its nodes, and this one leaves it here.
        let first = unsafe { Box::from_raw(node::<M>(self.head)) };
        self.head = first.next;
        Some(first.msg)
    }
}

impl<M> Drop for Chain<M> {
    fn drop(&mut self) {
        while self.pop().is_some() {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn keeps_order_and_reports_state() {
        let b = Inbox::new();
        assert!(b.take().is_empty());
        assert!(matches!(b.send(1), Sent::Queued));
        assert!(matches!(b.send(2), Sent::Queued));
        assert!(!b.park(), "there is mail");
        let mut c = b.take();
        assert_eq!((c.pop(), c.pop(), c.pop()), (Some(1), Some(2), None));
        assert!(b.park());
        assert!(matches!(b.send(3), Sent::Wake));
        assert!(matches!(b.send(4), Sent::Queued));
        let mut left = b.close();
        assert_eq!((left.pop(), left.pop(), left.pop()), (Some(3), Some(4), None));
        assert!(matches!(b.send(5), Sent::Closed(5)));
        assert!(b.close().is_empty());
    }

    #[test]
    fn drops_what_nobody_read() {
        let m = Arc::new(());
        let b = Inbox::new();
        b.send(m.clone());
        b.send(m.clone());
        let mut c = b.take();
        b.send(m.clone());
        c.pop();
        drop(c);
        drop(b);
        assert_eq!(Arc::strong_count(&m), 1);
    }

    /// One reader that parks whenever it can, many writers. Exactly one of them is told to wake it each time.
    #[test]
    fn concurrent_senders_never_lose_or_reorder() {
        const SENDERS: usize = 4;
        const EACH: usize = if cfg!(miri) { 60 } else { 20_000 };
        let inbox = Arc::new(Inbox::new());
        let (wake, woken) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|s| {
            for t in 0..SENDERS {
                let (inbox, wake) = (inbox.clone(), wake.clone());
                s.spawn(move || {
                    for i in 0..EACH {
                        if let Sent::Wake = inbox.send((t, i)) {
                            wake.send(()).unwrap();
                        }
                    }
                });
            }
            let mut next = [0; SENDERS];
            let mut got = 0;
            while got < SENDERS * EACH {
                let mut c = inbox.take();
                while let Some((t, i)) = c.pop() {
                    assert_eq!(i, next[t], "messages from one sender arrive in order");
                    next[t] += 1;
                    got += 1;
                }
                if got < SENDERS * EACH && inbox.park() {
                    woken.recv().unwrap();
                }
            }
        });
        assert!(woken.try_recv().is_err(), "a wake-up nobody needed");
    }
}
