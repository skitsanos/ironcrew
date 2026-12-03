use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::tools::template_render::{ALLOCATION_LIMIT, BUDGET_BYTES};

const INACTIVE: usize = usize::MAX;
static REMAINING: AtomicUsize = AtomicUsize::new(INACTIVE);

struct TemplateWorkerAllocator;

#[global_allocator]
static ALLOCATOR: TemplateWorkerAllocator = TemplateWorkerAllocator;

pub(super) fn enable() {
    REMAINING.store(BUDGET_BYTES, Ordering::Relaxed);
}

fn reserve(remaining: &AtomicUsize, bytes: usize) -> bool {
    if remaining.load(Ordering::Relaxed) == INACTIVE {
        return true;
    }
    remaining
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            value.checked_sub(bytes)
        })
        .is_ok()
}

fn charge(bytes: usize) {
    if !reserve(&REMAINING, bytes) {
        stop_worker();
    }
}

fn release(remaining: &AtomicUsize, bytes: usize) {
    if remaining.load(Ordering::Relaxed) != INACTIVE {
        let _ = remaining.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
            Some(value.saturating_add(bytes).min(BUDGET_BYTES))
        });
    }
}

fn check(pointer: *mut u8) -> *mut u8 {
    if pointer.is_null() && REMAINING.load(Ordering::Relaxed) != INACTIVE {
        stop_worker();
    }
    pointer
}

fn stop_worker() -> ! {
    // Terminate immediately without allocating, invoking hooks, or unwinding.
    #[cfg(unix)]
    unsafe {
        nix::libc::_exit(ALLOCATION_LIMIT);
    }
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Threading::ExitProcess(ALLOCATION_LIMIT as u32);
    }
    #[cfg(not(any(unix, windows)))]
    std::process::abort()
}

// SAFETY: Allocation and deallocation forward the caller's unchanged layout
// to the same System allocator. The worker-only budget can terminate the
// disposable worker, but does not transfer or change allocation ownership.
unsafe impl GlobalAlloc for TemplateWorkerAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        charge(layout.size());
        check(unsafe { System.alloc(layout) })
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        charge(layout.size());
        check(unsafe { System.alloc_zeroed(layout) })
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // The allocator may need both blocks while moving a live allocation.
        charge(size);
        let pointer = check(unsafe { System.realloc(ptr, layout, size) });
        release(&REMAINING, layout.size());
        pointer
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        release(&REMAINING, layout.size());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocation_budget_is_inactive_outside_workers_and_never_overspends() {
        let normal = AtomicUsize::new(INACTIVE);
        assert!(reserve(&normal, BUDGET_BYTES + 1));
        assert_eq!(normal.load(Ordering::Relaxed), INACTIVE);

        let worker = AtomicUsize::new(BUDGET_BYTES);
        assert!(reserve(&worker, BUDGET_BYTES - 64));
        assert!(!reserve(&worker, 65));
        assert!(reserve(&worker, 64));
        assert!(!reserve(&worker, 1));
        release(&worker, 64);
        assert!(reserve(&worker, 64));
    }

    #[test]
    #[cfg(any(unix, windows))]
    fn allocation_limit_exits_the_worker_with_the_reserved_status() {
        const CHILD: &str = "IRONCREW_TEMPLATE_ALLOCATOR_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            // Exercise the real allocator with a small test budget.
            REMAINING.store(96 * 1024, Ordering::Relaxed);
            let first = std::hint::black_box(vec![0u8; 64 * 1024]);
            let second = std::hint::black_box(vec![0u8; 64 * 1024]);
            std::hint::black_box((first, second));
            panic!("the allocation must have exited the worker");
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "template_allocator::tests::allocation_limit_exits_the_worker_with_the_reserved_status",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(ALLOCATION_LIMIT));
    }
}
