//! Count the calling test's Rust allocations, including buffer growth.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

thread_local! {
    static TOTALS: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;
struct CountingAlloc;

fn record(bytes: usize) {
    if let Some((count, total)) = TOTALS.get() {
        TOTALS.set(Some((count + 1, total + bytes)));
    }
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            record(new_size);
        }
        next
    }
}

pub fn measure<T>(f: impl FnOnce() -> T) -> (T, usize, usize, u128) {
    TOTALS.set(Some((0, 0)));
    let start = Instant::now();
    let out = std::hint::black_box(f());
    let ns = start.elapsed().as_nanos();
    let (count, bytes) = TOTALS.take().unwrap();
    (out, count, bytes, ns)
}
