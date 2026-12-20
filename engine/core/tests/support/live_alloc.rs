use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct ThreadAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static LIVE_ALLOCS: Cell<isize> = const { Cell::new(0) };
}

// SAFETY: forwards every call unchanged to the system allocator while updating thread-local counters.
unsafe impl GlobalAlloc for ThreadAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() + layout.size() as isize));
            let _ = LIVE_ALLOCS.try_with(|a| a.set(a.get() + 1));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let _ = LIVE_BYTES.try_with(|b| b.set(b.get() - layout.size() as isize));
        let _ = LIVE_ALLOCS.try_with(|a| a.set(a.get() - 1));
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            let delta = new_size as isize - layout.size() as isize;
            let _ = LIVE_BYTES.try_with(|b| b.set(b.get() + delta));
        }
        next
    }
}

#[global_allocator]
static ALLOC: ThreadAlloc = ThreadAlloc;

pub fn live_stats() -> (isize, isize) {
    (LIVE_BYTES.with(Cell::get), LIVE_ALLOCS.with(Cell::get))
}
