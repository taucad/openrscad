//! A host that evaluates on every edit must get all of its memory back.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

// One test, because another running beside it would be counted too.
#[test]
fn evaluation_gives_back_all_memory() {
    let sources = [
        "function f(x) = x < 1 ? 0 : f(x - 1); module m(n) { function g() = n; cube(g()); children(); } m(f(3) + 2) m(4);",
        // A closure held by a scope further out than its own.
        "module m() { h = [for (i = [0:3]) let (k = i) function(x) x + k]; cube(h[1](2)); } m(); m();",
        "make = function(n) n < 1 ? function(x) x : make(n - 1); cube(make(3)(4));",
        // Evaluation that stops with an error.
        "module m() { function g() = 1; assert(false); } m();",
    ];
    for source in sources {
        let program = openrscad_syntax::parse(source).expect("parses");
        // Once first, to fill anything made only once.
        drop(openrscad_eval::eval_program(&program));
        let before = LIVE.load(Ordering::Relaxed);
        for _ in 0..10 {
            drop(openrscad_eval::eval_program(&program));
        }
        assert_eq!(LIVE.load(Ordering::Relaxed) - before, 0, "{source}");
    }
}
