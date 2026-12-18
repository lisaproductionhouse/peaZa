//! Trả bộ nhớ vật lý của tiến trình về cho hệ điều hành khi ứng dụng nằm ẩn dưới khay hệ thống.
//!
//! Khi còn cửa sổ bị thu nhỏ, Windows thường tự thu working set của tiến trình. Nhưng khi đóng xuống
//! khay thì không còn cửa sổ nào, hệ điều hành không tự thu nữa, nên working set cứ giữ nguyên
//! (đo thực tế: ~200 MB trước và sau `tray-trim`). Gọi [`trim_working_set`] sau khi đã giải phóng cache.
//!
//! Lưu ý: chỉ giảm *working set* (RAM vật lý đang tính cho tiến trình); *commit/private bytes* không đổi.
//! Trang bị thu được đưa sang danh sách standby, nạp lại tức thì (soft fault) khi cần, nên mở lại cửa
//! sổ chỉ chậm thêm vài chục mili-giây.

#[cfg(target_os = "windows")]
mod win {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32EmptyWorkingSet(process: *mut c_void) -> i32;
        fn GetProcessHeap() -> *mut c_void;
        fn HeapCompact(heap: *mut c_void, flags: u32) -> usize;
    }

    pub fn compact_default_heap() {
        // SAFETY: `GetProcessHeap` trả handle heap mặc định của tiến trình (luôn hợp lệ); `HeapCompact`
        // tự khoá heap trong lúc gom và an toàn khi gọi từ mọi luồng.
        unsafe {
            let _ = HeapCompact(GetProcessHeap(), 0);
        }
    }

    pub fn empty_working_set() -> bool {
        // SAFETY: `GetCurrentProcess` trả handle giả của tiến trình hiện tại, luôn hợp lệ.
        unsafe { K32EmptyWorkingSet(GetCurrentProcess()) != 0 }
    }
}

/// Thu working set của tiến trình hiện tại. Trả `true` nếu hệ điều hành chấp nhận.
#[cfg(target_os = "windows")]
pub fn trim_working_set() -> bool {
    win::empty_working_set()
}

/// Nền tảng khác: không làm gì (Linux đã có `malloc_trim` ở nơi khác).
#[cfg(not(target_os = "windows"))]
pub fn trim_working_set() -> bool {
    false
}

/// Gom các khối trống của heap mặc định tiến trình (`HeapCompact`) để trả trang về hệ điều hành.
/// Heap này chứa mọi cấp phát C (SQLCipher, OpenSSL, zstd…) — nằm ngoài `mimalloc`.
#[cfg(target_os = "windows")]
pub fn compact_process_heap() {
    win::compact_default_heap();
}

/// Nền tảng khác: không làm gì.
#[cfg(not(target_os = "windows"))]
pub fn compact_process_heap() {}
