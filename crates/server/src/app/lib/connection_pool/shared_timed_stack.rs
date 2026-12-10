use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

pub trait Pooled: Send + 'static {
    fn site(&self) -> &str;
    fn in_use(&self) -> bool;
    fn dead(&self) -> bool;
    fn seconds_idle(&self) -> f64;
    fn close(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolError {
    Timeout,
}

struct Inner<C> {
    created: usize,
    queue: Vec<C>,
}

pub struct SharedTimedStack<C: Pooled> {
    max: usize,
    max_idle_time: f64,
    create: Box<dyn Fn(&str) -> C + Send + Sync>,
    inner: Mutex<Inner<C>>,
    resource: Condvar,
}

impl<C: Pooled> SharedTimedStack<C> {
    pub fn new(
        max: usize,
        max_idle_time: f64,
        create: impl Fn(&str) -> C + Send + Sync + 'static,
    ) -> Self {
        Self {
            max,
            max_idle_time,
            create: Box::new(create),
            inner: Mutex::new(Inner {
                created: 0,
                queue: Vec::new(),
            }),
            resource: Condvar::new(),
        }
    }

    pub fn push(&self, connection: C) {
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        inner.queue.push(connection);
        drop(inner);
        self.resource.notify_all();
    }

    pub fn pop(&self, preferred_tag: &str, timeout: Duration) -> Result<C, PoolError> {
        let deadline = Instant::now() + timeout;
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());

        loop {
            if let Some(index) = inner
                .queue
                .iter()
                .rposition(|connection| connection.site() == preferred_tag)
            {
                return Ok(inner.queue.remove(index));
            }

            if let Some(connection) = self.try_create(&mut inner, preferred_tag) {
                return Ok(connection);
            }

            let now = Instant::now();
            if now >= deadline {
                return Err(PoolError::Timeout);
            }
            let (guard, _) = self
                .resource
                .wait_timeout(inner, deadline - now)
                .unwrap_or_else(|error| error.into_inner());
            inner = guard;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }

    pub fn size(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .queue
            .len()
    }

    pub fn created(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .created
    }

    pub fn flush(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        let mut queue = std::mem::take(&mut inner.queue);
        let mut removed = 0;
        queue.retain_mut(|connection| {
            let delete = !connection.in_use()
                && (connection.dead() || connection.seconds_idle() >= self.max_idle_time);
            if delete {
                connection.close();
                removed += 1;
            }
            !delete
        });
        inner.queue = queue;
        inner.created -= removed;
    }

    fn try_create(&self, inner: &mut Inner<C>, preferred_tag: &str) -> Option<C> {
        if inner.created == self.max && !inner.queue.is_empty() {
            let mut thrown_away = inner.queue.pop()?;
            thrown_away.close();
            Some((self.create)(preferred_tag))
        } else if inner.created != self.max {
            let connection = (self.create)(preferred_tag);
            inner.created += 1;
            Some(connection)
        } else {
            None
        }
    }
}
