//! Bộ cấp phát lai: đối tượng nhỏ/vừa đi qua `mimalloc` (nhanh), khối LỚN (≥ [`BIG_BLOCK_BYTES`]) đi
//! thẳng vào heap hệ thống của Windows.
//!
//! Lý do (số đo thực tế): bộ đệm giải mã ảnh 5–60 MiB, chuỗi JSON lớn… được cấp rồi giải phóng liên
//! tục (tổng ~660 MiB chỉ trong 5 phút dùng). Với `mimalloc`, các khối này nằm trong "page lớn" của
//! segment 32 MiB và được **giữ lại** (chờ purge theo từng luồng), nên `private` không giảm dù đã
//! `mi_collect`. Heap hệ thống cấp khối lớn bằng `VirtualAlloc` riêng và trả về hệ điều hành ngay khi
//! `free`, trong khi đối tượng nhỏ vẫn hưởng tốc độ của `mimalloc`.
//!
//! Tính nhất quán: nhánh được chọn chỉ phụ thuộc `layout.size()`; theo hợp đồng của `GlobalAlloc`,
//! `dealloc` luôn nhận đúng layout lúc cấp phát (và `realloc` coi khối có layout mới sau khi đổi cỡ),
//! nên khối nào cấp ở đâu thì trả đúng đó. `realloc` vượt ngưỡng được xử lý bằng cấp-sao chép-giải phóng.
//!
//! Bật bằng `--features hybrid-alloc` (mặc định tắt).

use std::alloc::{GlobalAlloc, Layout, System};

/// Ngưỡng (byte) từ đó khối được cấp từ heap hệ thống.
pub const BIG_BLOCK_BYTES: usize = 1024 * 1024;

pub struct HybridAlloc;

#[inline(always)]
fn is_big(size: usize) -> bool {
    size >= BIG_BLOCK_BYTES
}

unsafe impl GlobalAlloc for HybridAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_big(layout.size()) {
            System.alloc(layout)
        } else {
            mimalloc::MiMalloc.alloc(layout)
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_big(layout.size()) {
            System.alloc_zeroed(layout)
        } else {
            mimalloc::MiMalloc.alloc_zeroed(layout)
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if is_big(layout.size()) {
            System.dealloc(ptr, layout)
        } else {
            mimalloc::MiMalloc.dealloc(ptr, layout)
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let old_big = is_big(layout.size());
        let new_big = is_big(new_size);
        if old_big == new_big {
            return if old_big {
                System.realloc(ptr, layout, new_size)
            } else {
                mimalloc::MiMalloc.realloc(ptr, layout, new_size)
            };
        }
        // Đổi bộ cấp phát khi vượt ngưỡng: cấp khối mới ở nhánh đúng, chép, rồi giải phóng khối cũ.
        let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
        let new_ptr = self.alloc(new_layout);
        if !new_ptr.is_null() {
            std::ptr::copy_nonoverlapping(ptr, new_ptr, layout.size().min(new_size));
            self.dealloc(ptr, layout);
        }
        new_ptr
    }
}
