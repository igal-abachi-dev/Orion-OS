//! Bounded IPC. Authority is checked again on delivery, including queued work.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Task {
    Supervisor,
    Desktop,
    Files,
    Agent,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Read,
    Write,
    Ask,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Handle(u8, u64);
#[derive(Clone, Copy)]
struct Grant {
    owner: Task,
    op: Op,
    parent: Option<Handle>,
}
#[derive(Clone, Copy)]
struct Message<T> {
    sender: Task,
    h: Handle,
    op: Op,
    body: T,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Denied,
    Full,
}

pub struct Kernel<T: Copy> {
    slots: [(u64, Option<Grant>); 16],
    queue: [Option<Message<T>>; 8],
    len: usize,
}
impl<T: Copy> Default for Kernel<T> {
    fn default() -> Self {
        Self {
            slots: [(0, None); 16],
            queue: [None; 8],
            len: 0,
        }
    }
}
impl<T: Copy> Kernel<T> {
    fn insert(&mut self, g: Grant) -> Result<Handle, Error> {
        let (i, (generation, slot)) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, (n, s))| s.is_none() && *n < u64::MAX)
            .ok_or(Error::Full)?;
        *generation += 1;
        *slot = Some(g);
        Ok(Handle(i as u8, *generation))
    }
    pub fn mint(&mut self, op: Op) -> Result<Handle, Error> {
        self.insert(Grant {
            owner: Task::Supervisor,
            op,
            parent: None,
        })
    }
    fn lookup(&self, h: Handle) -> Option<Grant> {
        let (n, s) = self.slots.get(h.0 as usize)?;
        s.filter(|_| *n == h.1)
    }
    pub fn delegate(&mut self, from: Task, h: Handle, to: Task) -> Result<Handle, Error> {
        let g = self
            .lookup(h)
            .filter(|g| g.owner == from)
            .ok_or(Error::Denied)?;
        self.insert(Grant {
            owner: to,
            op: g.op,
            parent: Some(h),
        })
    }
    pub fn revoke(&mut self, h: Handle) {
        if self.lookup(h).is_none() {
            return;
        }
        self.slots[h.0 as usize].1 = None;
        // A child can only derive from a live parent, so depth is at most 16.
        for i in 0..self.slots.len() {
            let (n, s) = self.slots[i];
            if s.is_some_and(|g| g.parent == Some(h)) {
                self.revoke(Handle(i as u8, n))
            }
        }
    }
    fn allows(&self, who: Task, h: Handle, op: Op) -> bool {
        self.lookup(h).is_some_and(|g| g.owner == who && g.op == op)
    }
    pub fn send(&mut self, who: Task, h: Handle, op: Op, body: T) -> Result<(), Error> {
        if !self.allows(who, h, op) {
            return Err(Error::Denied);
        }
        if self.len == self.queue.len() {
            return Err(Error::Full);
        }
        self.queue[self.len] = Some(Message {
            sender: who,
            h,
            op,
            body,
        });
        self.len += 1;
        Ok(())
    }
    pub fn dispatch(&mut self) -> Option<(Task, Op, T)> {
        while self.len != 0 {
            let m = self.queue[0].take()?;
            self.len -= 1;
            self.queue.rotate_left(1);
            if self.allows(m.sender, m.h, m.op) {
                return Some((
                    match m.op {
                        Op::Ask => Task::Agent,
                        _ => Task::Files,
                    },
                    m.op,
                    m.body,
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rights_and_revocation() {
        let mut k = Kernel::default();
        let root = k.mint(Op::Read).unwrap();
        let h = k.delegate(Task::Supervisor, root, Task::Desktop).unwrap();
        let leaf = k.delegate(Task::Desktop, h, Task::Agent).unwrap();
        assert_eq!(k.send(Task::Agent, h, Op::Read, 1), Err(Error::Denied));
        assert_eq!(k.send(Task::Desktop, h, Op::Write, 1), Err(Error::Denied));
        k.send(Task::Agent, leaf, Op::Read, 1).unwrap();
        k.revoke(root);
        assert_eq!(k.dispatch(), None);
        assert_ne!(k.mint(Op::Read).unwrap(), root);
        assert_eq!(k.send(Task::Desktop, h, Op::Read, 1), Err(Error::Denied));
    }
    #[test]
    fn bounded_fifo() {
        let mut k = Kernel::default();
        let h = k.mint(Op::Ask).unwrap();
        for i in 0..8 {
            k.send(Task::Supervisor, h, Op::Ask, i).unwrap()
        }
        assert_eq!(k.send(Task::Supervisor, h, Op::Ask, 8), Err(Error::Full));
        for i in 0..8 {
            assert_eq!(k.dispatch(), Some((Task::Agent, Op::Ask, i)))
        }
    }
}
