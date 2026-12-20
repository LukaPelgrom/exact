use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

struct CountingAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static LIVE_ALLOCS: Cell<isize> = const { Cell::new(0) };
    static PEAK_BYTES: Cell<isize> = const { Cell::new(0) };
    static TOTAL_ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// Each operation forwards the caller’s arguments to System unchanged.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            LIVE_BYTES.with(|c| {
                let next = c.get() + layout.size() as isize;
                c.set(next);
                PEAK_BYTES.with(|p| {
                    if next > p.get() {
                        p.set(next);
                    }
                });
            });
            LIVE_ALLOCS.with(|c| c.set(c.get() + 1));
            TOTAL_ALLOCS.with(|c| c.set(c.get() + 1));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.with(|c| c.set(c.get() - layout.size() as isize));
        LIVE_ALLOCS.with(|c| c.set(c.get() - 1));
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            LIVE_BYTES.with(|c| {
                let cur = c.get() + new_size as isize - layout.size() as isize;
                c.set(cur);
                PEAK_BYTES.with(|p| {
                    if cur > p.get() {
                        p.set(cur);
                    }
                });
            });
            TOTAL_ALLOCS.with(|c| c.set(c.get() + 1));
        }
        next
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub retained_bytes: isize,
    pub retained_allocs: isize,
    pub peak_bytes: isize,
    pub total_allocs: usize,
    elapsed_ns: u128,
}

pub fn measure<T>(f: impl FnOnce() -> T) -> (T, Stats) {
    let b0 = LIVE_BYTES.with(Cell::get);
    let a0 = LIVE_ALLOCS.with(Cell::get);
    let t0 = TOTAL_ALLOCS.with(Cell::get);
    PEAK_BYTES.with(|p| p.set(b0));
    let start = Instant::now();
    let out = f();
    let elapsed_ns = start.elapsed().as_nanos();
    let b1 = LIVE_BYTES.with(Cell::get);
    let a1 = LIVE_ALLOCS.with(Cell::get);
    let p1 = PEAK_BYTES.with(Cell::get);
    let t1 = TOTAL_ALLOCS.with(Cell::get);
    (
        out,
        Stats {
            retained_bytes: b1 - b0,
            retained_allocs: a1 - a0,
            peak_bytes: p1 - b0,
            total_allocs: t1 - t0,
            elapsed_ns,
        },
    )
}

pub fn report(name: &str, mut samples: Vec<Stats>) {
    samples.sort_by_key(|s| s.elapsed_ns);
    let m = samples[samples.len() / 2];
    println!(
        "BENCH {name}: retained_bytes={} retained_allocs={} peak_bytes={} total_allocs={} median_us={:.2}",
        m.retained_bytes,
        m.retained_allocs,
        m.peak_bytes,
        m.total_allocs,
        m.elapsed_ns as f64 / 1000.0
    );
}
