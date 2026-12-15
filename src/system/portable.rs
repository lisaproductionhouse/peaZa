//! Cổng vào Portable cho tầng UI: kiểm tra `data/` ghi được ngay từ đầu tiến trình và báo lỗi rõ
//! ràng thay vì lặng lẽ ghi sang `%AppData%`/`%TEMP%`. Logic thuần nằm ở `zalo_app::portable`.

/// Bảo đảm thư mục `data/` cạnh file thực thi tồn tại và ghi được. Nếu không: hiện thông báo lỗi
/// (hộp thoại trên Windows, `stderr` ở nơi khác) rồi thoát tiến trình với mã 1.
pub fn ensure_data_dir_or_exit() {
    match zalo_app::portable::ensure_data_dir() {
        Ok(dir) => tracing::debug!("[portable] thư mục dữ liệu: {}", dir.display()),
        Err(msg) => {
            eprintln!("peaZa: {msg}");
            show_fatal_dialog("peaZa", &msg);
            std::process::exit(1);
        }
    }
}

#[cfg(target_os = "windows")]
fn show_fatal_dialog(title: &str, msg: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    let title = wide(title);
    let msg = wide(msg);
    // SAFETY: hai chuỗi UTF-16 kết thúc bằng NUL, sống đến hết lời gọi; HWND rỗng = không cửa sổ cha.
    let _ = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            msg.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}

#[cfg(not(target_os = "windows"))]
fn show_fatal_dialog(_title: &str, _msg: &str) {}
