//! Cầu nối "mốc đo RAM" giữa `zalo-app` và bộ đo ở tầng UI.
//!
//! `zalo-app` không biết gì về bộ đo `ram_probe` của ứng dụng, nên chỉ gọi [`mark`]; tầng UI đăng ký
//! hàm ghi log bằng [`set_hook`] lúc khởi động. Chưa đăng ký thì `mark` là no-op. Số lần chuyển tiếp
//! bị giới hạn ([`MAX_MARKS`]) để không làm đầy log khi ứng dụng chạy lâu.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

/// Số mốc tối đa được chuyển tiếp mỗi lần chạy (đủ phủ vài lần tải hội thoại đầu tiên).
pub const MAX_MARKS: u32 = 80;

static HOOK: OnceLock<fn(&str)> = OnceLock::new();
static COUNT: AtomicU32 = AtomicU32::new(0);

/// Đăng ký hàm nhận mốc (gọi một lần ở tầng UI).
pub fn set_hook(f: fn(&str)) {
    let _ = HOOK.set(f);
}

/// Báo một mốc (ví dụ `"threads:groups-done"`); không làm gì nếu chưa có hook hoặc đã quá giới hạn.
pub fn mark(tag: &str) {
    if let Some(f) = HOOK.get() {
        if COUNT.fetch_add(1, Ordering::Relaxed) < MAX_MARKS {
            f(tag);
        }
    }
}
