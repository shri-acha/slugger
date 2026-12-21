//! A proven-unchanged `sync_tracked` allocates nothing. Its own test binary,
//! with one test, so the counting allocator sees no other test's work.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{key, shapes};
use slugger_core::GlyphCache;
use slugger_slug::{PackUpdate, Packer, TrackedAtlas};

struct Counting;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn proven_hit_does_not_allocate() {
    let mut atlas = TrackedAtlas::new();
    for g in 0..10_000 {
        atlas.insert(key(g % 10, g), shapes::wobbly(24, g));
    }
    let mut packer = Packer::new();
    packer.sync_tracked(&atlas).unwrap();

    let before = ALLOCS.load(Ordering::Relaxed);
    for _ in 0..100 {
        let u = packer.sync_tracked(std::hint::black_box(&atlas)).unwrap();
        assert_eq!(u, PackUpdate::default());
    }
    assert_eq!(ALLOCS.load(Ordering::Relaxed) - before, 0, "a proven hit allocated");

    // a missing eviction is no mutation, so the next sync is still a hit
    let before = ALLOCS.load(Ordering::Relaxed);
    assert!(!atlas.evict(key(99, 99)));
    assert_eq!(packer.sync_tracked(&atlas).unwrap(), PackUpdate::default());
    assert_eq!(ALLOCS.load(Ordering::Relaxed) - before, 0, "missing evict or hit allocated");
}
