use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::shared_timed_stack::{PoolError, Pooled, SharedTimedStack};

type CheckedOut = HashMap<(usize, String), (Box<dyn Any>, usize)>;

thread_local! {
    static CHECKED_OUT: RefCell<CheckedOut> = RefCell::new(HashMap::new());
}

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

pub struct SharedConnectionPool<C: Pooled> {
    id: usize,
    timeout: Duration,
    available: SharedTimedStack<C>,
}

impl<C: Pooled> SharedConnectionPool<C> {
    pub fn new(
        size: usize,
        timeout: Duration,
        max_idle_time: f64,
        create: impl Fn(&str) -> C + Send + Sync + 'static,
    ) -> Self {
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            timeout,
            available: SharedTimedStack::new(size, max_idle_time, create),
        }
    }

    pub fn size(&self) -> usize {
        self.available.size()
    }

    pub fn created(&self) -> usize {
        self.available.created()
    }

    pub fn flush(&self) {
        self.available.flush();
    }

    pub fn with<R>(
        &self,
        preferred_tag: &str,
        block: impl FnOnce(&RefCell<C>) -> R,
    ) -> Result<R, PoolError> {
        self.checkout(preferred_tag)?;
        let guard = CheckinGuard {
            pool: self,
            tag: preferred_tag,
        };
        let cell = self.current(preferred_tag).expect("checked out connection");
        let value = block(&cell);
        drop(cell);
        drop(guard);
        Ok(value)
    }

    fn checkout(&self, preferred_tag: &str) -> Result<(), PoolError> {
        let key = (self.id, preferred_tag.to_owned());
        let reentered = CHECKED_OUT.with(|checked_out| {
            let mut checked_out = checked_out.borrow_mut();
            match checked_out.get_mut(&key) {
                Some(entry) => {
                    entry.1 += 1;
                    true
                }
                None => false,
            }
        });
        if reentered {
            return Ok(());
        }

        let connection = self.available.pop(preferred_tag, self.timeout)?;
        let boxed: Box<dyn Any> = Box::new(Rc::new(RefCell::new(connection)));
        CHECKED_OUT.with(|checked_out| {
            checked_out.borrow_mut().insert(key, (boxed, 1));
        });
        Ok(())
    }

    fn current(&self, preferred_tag: &str) -> Option<Rc<RefCell<C>>> {
        let key = (self.id, preferred_tag.to_owned());
        CHECKED_OUT.with(|checked_out| {
            checked_out
                .borrow()
                .get(&key)?
                .0
                .downcast_ref::<Rc<RefCell<C>>>()
                .cloned()
        })
    }

    fn checkin(&self, preferred_tag: &str) {
        let key = (self.id, preferred_tag.to_owned());
        let released = CHECKED_OUT.with(|checked_out| {
            let mut checked_out = checked_out.borrow_mut();
            match checked_out.get_mut(&key) {
                None => None,
                Some(entry) if entry.1 == 1 => checked_out.remove(&key).map(|(boxed, _)| boxed),
                Some(entry) => {
                    entry.1 -= 1;
                    None
                }
            }
        });

        let Some(boxed) = released else {
            return;
        };
        let Ok(cell) = boxed.downcast::<Rc<RefCell<C>>>() else {
            return;
        };
        match Rc::try_unwrap(*cell) {
            Ok(connection) => self.available.push(connection.into_inner()),
            Err(_) => unreachable!("connection outlives its checkout"),
        }
    }
}

struct CheckinGuard<'a, C: Pooled> {
    pool: &'a SharedConnectionPool<C>,
    tag: &'a str,
}

impl<C: Pooled> Drop for CheckinGuard<'_, C> {
    fn drop(&mut self) {
        self.pool.checkin(self.tag);
    }
}
