use alloc::vec::Vec;

/// Generational index: a stale id never resolves to a newer object.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct Id {
    pub idx: u32,
    pub generation: u32,
}

struct Slot<T> {
    generation: u32,
    val: Option<T>,
}

pub struct Slab<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
}

impl<T> Default for Slab<T> {
    fn default() -> Self {
        Slab { slots: Vec::new(), free: Vec::new() }
    }
}

impl<T> Slab<T> {
    pub fn insert(&mut self, val: T) -> Id {
        if let Some(idx) = self.free.pop() {
            let s = &mut self.slots[idx as usize];
            s.val = Some(val);
            return Id { idx, generation: s.generation };
        }
        self.slots.push(Slot { generation: 1, val: Some(val) });
        Id { idx: self.slots.len() as u32 - 1, generation: 1 }
    }
    pub fn get(&self, id: Id) -> Option<&T> {
        self.slots.get(id.idx as usize).filter(|s| s.generation == id.generation)?.val.as_ref()
    }
    pub fn get_mut(&mut self, id: Id) -> Option<&mut T> {
        self.slots.get_mut(id.idx as usize).filter(|s| s.generation == id.generation)?.val.as_mut()
    }
    pub fn remove(&mut self, id: Id) -> Option<T> {
        let s = self.slots.get_mut(id.idx as usize).filter(|s| s.generation == id.generation)?;
        let v = s.val.take()?;
        s.generation = s.generation.wrapping_add(1);
        self.free.push(id.idx);
        Some(v)
    }
    pub fn iter(&self) -> impl Iterator<Item = (Id, &T)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| {
            s.val.as_ref().map(|v| (Id { idx: i as u32, generation: s.generation }, v))
        })
    }
    pub fn ids(&self) -> Vec<Id> {
        self.iter().map(|(i, _)| i).collect()
    }
    pub fn len(&self) -> usize {
        self.slots.len() - self.free.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
