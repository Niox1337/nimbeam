/// Returns freed memory to the system that the allocator would keep for later.
pub fn give_back_memory() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: usize) -> usize;
        }
        // SAFETY: A null zone stands for all zones and a goal of zero for as much as possible.
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: The call only touches free memory.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Takes large blocks from the system itself, because the allocator of macOS keeps them when
/// they are freed.
#[cfg(target_os = "macos")]
mod blocks {
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        ptr,
    };
    const LARGE: usize = 1 << 20;
    struct Blocks;
    #[global_allocator]
    static BLOCKS: Blocks = Blocks;

    fn large(layout: Layout) -> bool {
        layout.size() >= LARGE && layout.align() <= 4096
    }
    // SAFETY: The size and the alignment of a block decide in every call who owns it.
    unsafe impl GlobalAlloc for Blocks {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if !large(layout) {
                return unsafe { System.alloc(layout) };
            }
            let access = libc::PROT_READ | libc::PROT_WRITE;
            let kind = libc::MAP_PRIVATE | libc::MAP_ANON;
            let block = unsafe { libc::mmap(ptr::null_mut(), layout.size(), access, kind, -1, 0) };
            if block == libc::MAP_FAILED {
                return ptr::null_mut();
            }
            block.cast()
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if large(layout) {
                unsafe { self.alloc(layout) }
            } else {
                unsafe { System.alloc_zeroed(layout) }
            }
        }
        unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
            if large(layout) {
                unsafe { libc::munmap(block.cast(), layout.size()) };
            } else {
                unsafe { System.dealloc(block, layout) }
            }
        }
        unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            let wanted = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
            if !large(layout) && !large(wanted) {
                return unsafe { System.realloc(block, layout, size) };
            }
            let new = unsafe { self.alloc(wanted) };
            if !new.is_null() {
                unsafe {
                    ptr::copy_nonoverlapping(block, new, layout.size().min(size));
                    self.dealloc(block, layout)
                }
            }
            new
        }
    }
}
