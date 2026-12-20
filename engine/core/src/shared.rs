//! A session creates each pool before opening its first turn. New shared values
//! use fallible page allocation; cloning an existing handle only retains it.
use crate::{slot::Pages, CoreFault};
use alloc::{rc::Rc, vec::Vec};
use core::cell::{Cell, RefCell};

const WIDTH: usize = 16;
// The deferred release list ends one past the highest slot.
const END: u32 = crate::slot::SLOT_LIMIT;
const INACTIVE: u32 = u32::MAX;

#[derive(Default)]
enum Entry<T> {
    #[default]
    Free,
    Live(Cell<u32>, T),
}
pub(crate) struct Storage<T> {
    #[cfg(debug_assertions)]
    reclaims: u64,
    pages: Pages<Entry<T>, WIDTH>,
    /// A full or absent page has every bit set.
    used: Vec<u16>,
    /// Next unissued slot, starting at the first missing page after reclamation.
    next: u32,
    first_free: usize,
    empty_pages: u32,
    deferred: Cell<u32>,
    /// The entries that hold a value.
    live: u32,
}
impl<T> Storage<T> {
    fn remove(&mut self, slot: u32) -> T {
        let (p, i) = (slot as usize / WIDTH, slot as usize % WIDTH);
        let entry = self.pages.get_mut(slot).expect("owned pool entry");
        let Entry::Live(_, value) = core::mem::replace(entry, Entry::Free) else {
            unreachable!("live pool entry")
        };
        self.used[p] &= !(1u16 << i);
        self.empty_pages += u32::from(self.used[p] == 0);
        self.first_free = self.first_free.min(p);
        self.live -= 1;
        #[cfg(debug_assertions)]
        {
            self.reclaims += 1;
        }
        value
    }
    #[inline(always)]
    fn held(&self, slot: u32) -> (&Cell<u32>, &T) {
        let Some(Entry::Live(count, value)) = self.pages.get(slot) else {
            unreachable!("owned pool entry")
        };
        (count, value)
    }
    #[inline(always)]
    pub(crate) fn value(&self, handle: &Handle<T>) -> &T {
        self.held(handle.slot).1
    }
}
/// Leave small pools intact for the next turn.
const RETAINED: usize = 16 * 1024;
pub(crate) struct Pool<T>(Rc<RefCell<Storage<T>>>);
impl<T> Clone for Pool<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Storage {
            #[cfg(debug_assertions)]
            reclaims: 0,
            pages: Pages::default(),
            used: Vec::new(),
            next: 0,
            first_free: 0,
            empty_pages: 0,
            deferred: Cell::new(INACTIVE),
            live: 0,
        })))
    }
}
pub(crate) struct Visit<'a, T>(&'a RefCell<Storage<T>>);
impl<T> Drop for Visit<'_, T> {
    fn drop(&mut self) {
        let mut slot = self.0.borrow().deferred.replace(INACTIVE);
        while slot != END {
            let mut storage = self.0.borrow_mut();
            let next = storage.held(slot).0.get();
            let value = storage.remove(slot);
            drop(storage);
            drop(value);
            slot = next;
        }
    }
}
impl<T> Pool<T> {
    /// Only the outermost visitor drains the slots, after it releases its borrow.
    pub(crate) fn defer_releases(&self) -> Option<Visit<'_, T>> {
        let storage = self.0.borrow();
        (storage.deferred.get() == INACTIVE).then(|| {
            storage.deferred.set(END);
            Visit(&self.0)
        })
    }
    #[cfg(debug_assertions)]
    pub(crate) fn reclaims(&self) -> u64 {
        self.0.borrow().reclaims
    }
    #[cfg(test)]
    pub(crate) fn allocated_slots(&self) -> u32 {
        self.0.borrow().next
    }
    /// Refuse the next page this pool asks for.
    #[cfg(test)]
    pub(crate) fn refuse_page(&self) {
        self.0.borrow_mut().pages.refuse_page = true;
    }
    /// A borrowed pool can be inside a text read. Retry on the next release.
    pub fn give_back(&self) -> bool {
        let Ok(mut pool) = self.0.try_borrow_mut() else {
            return false;
        };
        let s = &mut *pool;
        if s.empty_pages == 0 {
            return false;
        }
        let bytes =
            (s.live as usize + s.empty_pages as usize * WIDTH) * core::mem::size_of::<Entry<T>>();
        if s.empty_pages == 1 && bytes <= RETAINED {
            return false;
        }
        for (p, mask) in s.used.iter_mut().enumerate() {
            if *mask == 0 {
                s.pages.pages[p] = None;
                *mask = u16::MAX;
            }
        }
        let shrank = s.pages.trim();
        let len = s.pages.pages.len();
        s.used.truncate(len);
        if shrank {
            s.used.shrink_to_fit();
        }
        let hole = s.pages.pages.iter().position(Option::is_none);
        s.next = (hole.unwrap_or(len) * WIDTH) as u32;
        s.empty_pages = 0;
        s.first_free = s.used.iter().position(|&m| m != u16::MAX).unwrap_or(len);
        true
    }
    #[inline(always)]
    pub(crate) fn with_storage<R>(&self, f: impl FnOnce(&Storage<T>) -> R) -> R {
        f(&self.0.borrow())
    }
    pub fn put(&self, value: T) -> Result<Handle<T>, CoreFault> {
        let mut s = self.0.borrow_mut();
        let p = match s.used[s.first_free..].iter().position(|&m| m != u16::MAX) {
            Some(off) => {
                let p = s.first_free + off;
                s.empty_pages -= u32::from(s.used[p] == 0);
                p
            }
            None => {
                let (slot, len) = (s.next, s.used.len());
                let p = slot as usize / WIDTH;
                if p >= len && slot < END {
                    s.used.try_reserve(p + 1 - len)?;
                }
                s.pages.ensure(slot)?;
                s.used.resize(len.max(p + 1), u16::MAX);
                s.used[p] = 0;
                p
            }
        };
        let i = (!s.used[p]).trailing_zeros() as usize;
        let slot = (p * WIDTH + i) as u32;
        *s.pages.get_mut(slot).expect("reserved pool entry") = Entry::Live(Cell::new(1), value);
        s.used[p] |= 1u16 << i;
        s.first_free = p + usize::from(s.used[p] == u16::MAX);
        if slot == s.next {
            s.next += 1;
            while s.next % WIDTH as u32 == 0 && s.pages.get(s.next).is_some() {
                s.next += WIDTH as u32;
            }
        }
        s.live += 1;
        Ok(Handle {
            pool: self.clone(),
            slot,
        })
    }
    /// Scan up to `window` recent handles (plus `handles[0]` when `check_first`) under
    /// one pool borrow, returning a retained handle to the first matching entry.
    pub fn find_recent(
        &self,
        handles: &[Handle<T>],
        window: usize,
        check_first: bool,
        mut matches: impl FnMut(&T) -> bool,
    ) -> Option<Handle<T>> {
        let storage = self.0.borrow();
        let start = handles.len().saturating_sub(window);
        let first = handles[..start].first().filter(|_| check_first);
        first
            .into_iter()
            .chain(handles[start..].iter().rev())
            .find(|h| Rc::ptr_eq(&h.pool.0, &self.0) && matches(storage.value(h)))
            .cloned()
    }
}
pub(crate) struct Handle<T> {
    pool: Pool<T>,
    slot: u32,
}
impl<T> Handle<T> {
    #[inline(always)]
    fn held<R>(&self, f: impl FnOnce(&Cell<u32>, &T) -> R) -> R {
        let storage = self.pool.0.borrow();
        let (count, value) = storage.held(self.slot);
        f(count, value)
    }
    pub(crate) fn shared_pool(&self) -> Option<Pool<T>> {
        (Rc::strong_count(&self.pool.0) > 1).then(|| self.pool.clone())
    }
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.held(|_, value| f(value))
    }
    /// Keep the pool read-only until the borrow ends or guard releases with `defer_releases`.
    pub fn get(&self) -> core::cell::Ref<'_, T> {
        core::cell::Ref::map(self.pool.0.borrow(), |storage| storage.held(self.slot).1)
    }
    pub fn identical(&self, other: &Self) -> bool {
        self.slot == other.slot && Rc::ptr_eq(&self.pool.0, &other.pool.0)
    }
    /// Whether this is the value's only handle.
    pub fn sole(&self) -> bool {
        self.held(|count, _| count.get() == 1)
    }
    /// Take the value out of the pool if this is its only handle; otherwise drop this handle.
    pub(crate) fn take_sole(self) -> Option<T> {
        let mut storage = self.pool.0.try_borrow_mut().ok()?;
        (storage.held(self.slot).0.get() == 1).then(|| storage.remove(self.slot))
    }
    /// Hold an exclusive borrow of the pool. Shared arenas use this to edit
    /// their private paths while snapshots still hold other paths.
    pub(crate) fn borrow_mut(&self) -> core::cell::RefMut<'_, T> {
        core::cell::RefMut::map(self.pool.0.borrow_mut(), |storage| {
            let Some(Entry::Live(_, value)) = storage.pages.get_mut(self.slot) else {
                unreachable!("owned pool entry")
            };
            value
        })
    }
    /// Change a private value in place. The closure cannot borrow this pool.
    pub fn write<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.borrow_mut())
    }
}
impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        self.held(|count, _| count.set(count.get().saturating_add(1)));
        Self {
            pool: self.pool.clone(),
            slot: self.slot,
        }
    }
}
impl<T> Drop for Handle<T> {
    fn drop(&mut self) {
        let storage = self.pool.0.borrow();
        // A successful take already freed the consumed handle's slot.
        let Entry::Live(count, _) = storage.pages.get(self.slot).expect("owned pool entry") else {
            return;
        };
        match count.get() {
            u32::MAX => (),
            1 if storage.deferred.get() != INACTIVE => {
                count.set(storage.deferred.replace(self.slot))
            }
            1 => {
                drop(storage);
                // Dropping a branch can release children from this same pool.
                let value = self.pool.0.borrow_mut().remove(self.slot);
                drop(value);
            }
            owners => count.set(owners - 1),
        }
    }
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
