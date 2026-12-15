//! Tiện ích **Portable 100%** dùng chung cho mọi tầng (UI, `zalo-app`).
//!
//! Nguyên tắc: mọi dữ liệu của ứng dụng — cơ sở dữ liệu cục bộ, cache, cấu hình, khoá phiên, thư mục
//! tạm, tệp tải xuống mặc định — nằm trong thư mục `data/` đặt cùng cấp với file thực thi
//! ([`crate::default_data_dir`]). Không ghi ra `%AppData%`, `%TEMP%` hay `$HOME`, để có thể copy cả
//! thư mục sang máy khác và chạy ngay.

use std::path::{Path, PathBuf};

/// Thư mục tạm riêng của ứng dụng (con của `data/`).
pub const TEMP_SUBDIR: &str = "tmp";
/// Thư mục tải xuống mặc định (con của `data/`) khi người dùng chưa tự chọn thư mục khác.
pub const DOWNLOADS_SUBDIR: &str = "downloads";

/// Thư mục tạm của ứng dụng: `data/tmp` (tự tạo nếu chưa có). Thay cho `std::env::temp_dir()` để
/// tệp tạm (tin thoại đã giải mã, tệp tải dở, …) không rơi ra ngoài thư mục Portable.
///
/// Chỉ khi không xác định được thư mục dữ liệu (gần như không xảy ra, vì `main` đã kiểm tra từ
/// đầu bằng [`ensure_data_dir`]) mới lùi về thư mục tạm của hệ điều hành.
pub fn temp_dir() -> PathBuf {
    let dir = match crate::default_data_dir() {
        Ok(d) => d.join(TEMP_SUBDIR),
        Err(_) => std::env::temp_dir().join("peaZa"),
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Thư mục tải xuống mặc định: `data/downloads`. Không tạo thư mục (người gọi tự tạo khi cần ghi).
pub fn downloads_dir() -> PathBuf {
    match crate::default_data_dir() {
        Ok(d) => d.join(DOWNLOADS_SUBDIR),
        Err(_) => PathBuf::from(DOWNLOADS_SUBDIR),
    }
}

/// Dọn sạch nội dung `data/tmp` còn sót từ phiên trước (best-effort, bỏ qua mọi lỗi).
/// Chỉ gọi từ instance chính — sau khi đã giữ khoá single-instance.
pub fn clean_temp_dir() {
    if let Ok(d) = crate::default_data_dir() {
        clean_dir_contents(&d.join(TEMP_SUBDIR));
    }
}

fn clean_dir_contents(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let path = ent.path();
        let is_dir = ent.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let _ = if is_dir {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
    }
}

/// Bảo đảm thư mục dữ liệu Portable tồn tại và ghi được; trả về đường dẫn của nó.
/// Lỗi trả về thông điệp tiếng Việt đủ rõ để hiện thẳng cho người dùng.
pub fn ensure_data_dir() -> Result<PathBuf, String> {
    let dir = crate::default_data_dir()?;
    ensure_writable_dir(&dir)?;
    Ok(dir)
}

fn ensure_writable_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| cannot_write(dir, &e))?;
    let probe = dir.join(format!(".write-probe-{}", std::process::id()));
    std::fs::write(&probe, b"ok").map_err(|e| cannot_write(dir, &e))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

fn cannot_write(dir: &Path, err: &std::io::Error) -> String {
    format!(
        "Không ghi được vào thư mục dữ liệu:\n{}\n\nLý do: {err}\n\n\
         peaZa chạy ở chế độ Portable nên mọi dữ liệu nằm trong thư mục `data` cạnh peaZa.exe. \
         Hãy chép cả thư mục peaZa sang nơi có quyền ghi (ví dụ ổ D: hoặc Desktop), \
         tránh C:\\Program Files.",
        dir.display()
    )
}

/// Khoá ổn định (16 ký tự hex) suy ra từ đường dẫn thư mục dữ liệu hiện tại. Dùng đặt tên mutex/event/
/// socket của single-instance: hai bản Portable ở hai thư mục khác nhau chạy độc lập, còn cùng một
/// thư mục thì bị chặn mở trùng (tránh hai tiến trình cùng ghi một cơ sở dữ liệu).
pub fn instance_key() -> String {
    match crate::default_data_dir() {
        Ok(dir) => data_dir_key(&dir),
        Err(_) => format!("{:016x}", fnv1a64(b"peaZa")),
    }
}

/// Băm FNV-1a 64-bit (ổn định giữa các phiên bản Rust/ứng dụng — khác `DefaultHasher`) của đường dẫn
/// đã chuẩn hoá: `canonicalize` nếu được, đổi `\` thành `/`, bỏ tiền tố `\\?\` và dấu `/` cuối,
/// và (chỉ Windows) về chữ thường vì hệ tệp không phân biệt hoa/thường.
pub fn data_dir_key(dir: &Path) -> String {
    let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut s = canon.to_string_lossy().replace('\\', "/");
    let stripped = s.strip_prefix("//?/").map(str::to_owned);
    if let Some(t) = stripped {
        s = t;
    }
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    #[cfg(windows)]
    {
        s = s.to_lowercase();
    }
    format!("{:016x}", fnv1a64(s.as_bytes()))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_tmp(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("peaza-portable-{tag}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn fnv1a64_matches_reference_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn data_dir_key_is_stable_and_path_specific() {
        let a = data_dir_key(Path::new("/x/a/data"));
        assert_eq!(a.len(), 16);
        assert_eq!(a, data_dir_key(Path::new("/x/a/data/")));
        assert_ne!(a, data_dir_key(Path::new("/x/b/data")));
    }

    #[test]
    fn ensure_writable_dir_creates_nested_dir_and_removes_probe() {
        let base = unique_tmp("ok");
        let dir = base.join("data");
        ensure_writable_dir(&dir).expect("ghi được");
        assert!(dir.is_dir());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "probe phải được xoá");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn ensure_writable_dir_reports_unwritable_location() {
        let base = unique_tmp("bad");
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("not-a-dir");
        std::fs::write(&file, b"x").unwrap();
        let err = ensure_writable_dir(&file.join("data")).unwrap_err();
        assert!(err.contains("Không ghi được"), "{err}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn clean_dir_contents_empties_but_keeps_directory() {
        let dir = unique_tmp("clean");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.tmp"), b"1").unwrap();
        std::fs::write(dir.join("sub").join("b.tmp"), b"2").unwrap();
        clean_dir_contents(&dir);
        assert!(dir.is_dir());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
