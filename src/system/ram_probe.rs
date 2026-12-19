//! Bộ đo RAM nhẹ — Bước 0 của lộ trình tối ưu RAM peaZa.
//!
//! Ghi định kỳ (mặc định mỗi 60 giây, mẫu đầu sau 15 giây) vào `app.log` một dòng `[ram-probe]` gồm:
//! - Working Set / Private bytes / số luồng của tiến trình (Windows: `K32GetProcessMemoryInfo` +
//!   Toolhelp32; Linux: `/proc/self/status`);
//! - dung lượng từng kho cache ảnh đã giải mã (`media_cache::stats`);
//! - bộ nhớ SQLite đang giữ (`sqlite3_memory_used`);
//! - số byte heap Rust đang sống (`rust_heap=`) — chỉ khi build với `--features ram-probe`.
//!
//! Với `--features ram-probe`, mọi cấp phát đơn lẻ ≥ 4 MiB còn được ghi thành một dòng `[ram-bigalloc]`
//! (kích thước, tên luồng, backtrace rút gọn — có tên hàm nếu `peaZa.pdb` nằm cạnh file `.exe`), tối đa
//! 120 dòng/lần chạy: dùng để biết CHÍNH XÁC đoạn mã nào tạo các khối lớn và các đỉnh RAM tạm thời.
//!
//! Thêm dòng `[ram-map]` (Windows x64) — bản đồ vùng nhớ kiểu VMMap: tổng commit theo loại
//! (private/mapped/image) và 10 khối private commit lớn nhất (`*rust-heap` = khối chứa heap Rust).
//! Ghi ở mẫu đầu, mỗi 10 mẫu định kỳ và sau `tray-trim:after`.
//!
//! Không đổi hành vi ứng dụng; chi phí ≈ 0 (một luồng ngủ gần như cả đời).
//! Biến môi trường: `PEAZA_RAM_PROBE=0` tắt hẳn; `PEAZA_RAM_PROBE_SECS=<5..3600>` đổi chu kỳ.
//!
//! Cách đọc số liệu: `private` − (tổng cache ảnh + `sqlite` + `rust_heap`) ≈ phần nằm ngoài tầm
//! kiểm soát trực tiếp (driver GPU/D3D11, mã chương trình, stack, heap C của OpenSSL…).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const DEFAULT_INTERVAL_SECS: u64 = 60;
const FIRST_SAMPLE_DELAY_SECS: u64 = 15;

static START: OnceLock<Instant> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);

/// Bật mặc định; `PEAZA_RAM_PROBE=0|off|false` để tắt.
fn enabled() -> bool {
    !matches!(
        std::env::var("PEAZA_RAM_PROBE")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("0") | Some("off") | Some("false")
    )
}

fn interval() -> Duration {
    let secs = std::env::var("PEAZA_RAM_PROBE_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_INTERVAL_SECS)
        .clamp(5, 3600);
    Duration::from_secs(secs)
}

/// Khởi động luồng đo nền (gọi một lần, sau khi đã giữ khoá single-instance).
pub fn start() {
    if !enabled() || STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    START.get_or_init(Instant::now);
    log_now("boot");
    let every = interval();
    let _ = std::thread::Builder::new()
        .name("peaza-ram-probe".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(FIRST_SAMPLE_DELAY_SECS));
            let mut n: u32 = 0;
            loop {
                log_now("periodic");
                if n % 10 == 0 {
                    log_map("periodic");
                    log_census("periodic");
                }
                n = n.wrapping_add(1);
                std::thread::sleep(every);
            }
        });
}

/// Ghi ngay một mẫu có gắn nhãn (ví dụ trước/sau khi thu gọn RAM ở khay hệ thống).
pub fn log_now(tag: &str) {
    if !enabled() {
        return;
    }
    START.get_or_init(Instant::now);
    tracing::info!("{}", snapshot_line(tag));
}

/// Ghi một dòng `[ram-census]`: kích thước các cache JSON/tập hợp lớn của `AppCore`
/// (danh sách bạn bè thô, trạng thái online, ID đã xoá…). Dùng để biết phần heap Rust nằm ở đâu.
pub fn log_census(tag: &str) {
    if !enabled() {
        return;
    }
    tracing::info!("[ram-census] tag={tag} {}", crate::api::memory_census());
}

/// Ghi một dòng `[ram-map]` (chỉ Windows x64; nơi khác không làm gì).
pub fn log_map(tag: &str) {
    if !enabled() {
        return;
    }
    #[cfg(all(target_os = "windows", target_pointer_width = "64"))]
    {
        match vmap::summarize() {
            Some(s) => {
                let top = s
                    .top
                    .iter()
                    .map(|(base, commit, total, label)| {
                        format!(
                            "0x{base:x}={}MB/{}MB{}",
                            mb(*commit as u64),
                            mb(*total as u64),
                            if label.is_empty() {
                                String::new()
                            } else {
                                format!("*{label}")
                            }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                tracing::info!(
                    "[ram-map] tag={tag} private_commit={}MB private_reserve={}MB mapped={}MB image={}MB regions={} | top_private: {top}",
                    mb(s.private_commit as u64),
                    mb(s.private_reserve as u64),
                    mb(s.mapped_commit as u64),
                    mb(s.image_commit as u64),
                    s.regions,
                );
            }
            None => tracing::info!("[ram-map] tag={tag} không đọc được bản đồ vùng nhớ"),
        }
    }
    #[cfg(not(all(target_os = "windows", target_pointer_width = "64")))]
    {
        let _ = tag;
    }
}

fn mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

fn opt_mb(v: Option<u64>) -> String {
    v.map_or_else(|| "n/a".to_string(), mb)
}

fn snapshot_line(tag: &str) -> String {
    let up = START.get().map(|t| t.elapsed().as_secs()).unwrap_or(0);
    let m = read_process_memory();
    let c = crate::app::media_cache::stats();
    let (sqlite_used, sqlite_peak) = zalo_app::db::sqlite_memory_usage();
    let mut line = format!(
        "[ram-probe] tag={tag} up={up}s ws={}MB(peak {}) private={}MB commit_peak={}MB threads={} \
         | img avatar={}/{}MB media={}/{}MB lightbox={}/{}MB emoji={}/{}MB sticker={}/{}MB \
         hover_gif={}MB drops={} | sqlite={}MB(peak {})",
        opt_mb(m.working_set),
        opt_mb(m.peak_working_set),
        opt_mb(m.private),
        opt_mb(m.peak_commit),
        m.threads.map_or_else(|| "n/a".to_string(), |t| t.to_string()),
        c.avatars.0,
        mb(c.avatars.1 as u64),
        c.media.0,
        mb(c.media.1 as u64),
        c.lightbox_hd.0,
        mb(c.lightbox_hd.1 as u64),
        c.emojis.0,
        mb(c.emojis.1 as u64),
        c.stickers.0,
        mb(c.stickers.1 as u64),
        mb(c.hover_gif_bytes as u64),
        c.pending_drops,
        mb(sqlite_used.max(0) as u64),
        mb(sqlite_peak.max(0) as u64),
    );
    if let Some((live, peak)) = rust_heap_bytes() {
        line.push_str(&format!(" | rust_heap={}MB(peak {})", mb(live), mb(peak)));
    }
    line
}

/// Số liệu RAM của tiến trình (`None` = nền tảng không hỗ trợ / không đọc được).
#[derive(Clone, Copy, Debug, Default)]
struct ProcMem {
    working_set: Option<u64>,
    peak_working_set: Option<u64>,
    private: Option<u64>,
    peak_commit: Option<u64>,
    threads: Option<u32>,
}

#[cfg(target_os = "windows")]
fn read_process_memory() -> ProcMem {
    win::read()
}

#[cfg(target_os = "linux")]
fn read_process_memory() -> ProcMem {
    linux::read()
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn read_process_memory() -> ProcMem {
    ProcMem::default()
}

// ---------------------------------------------------------------------------
// Windows: khai báo FFI tối thiểu (không phụ thuộc feature của `windows-sys`)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod win {
    use super::ProcMem;
    use std::ffi::c_void;
    use std::mem::size_of;

    /// `PROCESS_MEMORY_COUNTERS_EX` (psapi.h).
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
        PrivateUsage: usize,
    }

    /// `THREADENTRY32` (tlhelp32.h).
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ThreadEntry32 {
        dwSize: u32,
        cntUsage: u32,
        th32ThreadID: u32,
        th32OwnerProcessID: u32,
        tpBasePri: i32,
        tpDeltaPri: i32,
        dwFlags: u32,
    }

    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentProcessId() -> u32;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> *mut c_void;
        fn Thread32First(snapshot: *mut c_void, entry: *mut ThreadEntry32) -> i32;
        fn Thread32Next(snapshot: *mut c_void, entry: *mut ThreadEntry32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    pub fn read() -> ProcMem {
        let mut out = ProcMem::default();
        // SAFETY: cấu trúc `repr(C)` toàn số nguyên, khởi tạo bằng 0 rồi đặt `cb` đúng kích thước;
        // `GetCurrentProcess` trả handle giả của tiến trình hiện tại (không cần đóng).
        unsafe {
            let mut c: ProcessMemoryCountersEx = std::mem::zeroed();
            let cb = size_of::<ProcessMemoryCountersEx>() as u32;
            c.cb = cb;
            if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, cb) != 0 {
                out.working_set = Some(c.WorkingSetSize as u64);
                out.peak_working_set = Some(c.PeakWorkingSetSize as u64);
                out.private = Some(c.PrivateUsage as u64);
                out.peak_commit = Some(c.PeakPagefileUsage as u64);
            }
        }
        out.threads = thread_count();
        out
    }

    /// Đếm luồng của tiến trình hiện tại bằng ảnh chụp Toolhelp32 (liệt kê luồng toàn hệ thống).
    fn thread_count() -> Option<u32> {
        // SAFETY: handle snapshot được kiểm tra hợp lệ và luôn đóng; `dwSize` đặt đúng trước khi gọi.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap.is_null() || snap as isize == -1 {
                return None;
            }
            let pid = GetCurrentProcessId();
            let mut entry = ThreadEntry32 {
                dwSize: size_of::<ThreadEntry32>() as u32,
                cntUsage: 0,
                th32ThreadID: 0,
                th32OwnerProcessID: 0,
                tpBasePri: 0,
                tpDeltaPri: 0,
                dwFlags: 0,
            };
            let mut count = 0u32;
            let mut more = Thread32First(snap, &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == pid {
                    count += 1;
                }
                more = Thread32Next(snap, &mut entry) != 0;
            }
            CloseHandle(snap);
            Some(count)
        }
    }
}

// ---------------------------------------------------------------------------
// Windows x64: bản đồ vùng nhớ bằng VirtualQuery (tương tự VMMap)
// ---------------------------------------------------------------------------

#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
mod vmap {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};

    /// `MEMORY_BASIC_INFORMATION` (bản 64-bit, có `PartitionId`).
    #[repr(C)]
    #[allow(non_snake_case)]
    struct MemoryBasicInformation {
        BaseAddress: *mut c_void,
        AllocationBase: *mut c_void,
        AllocationProtect: u32,
        PartitionId: u16,
        RegionSize: usize,
        State: u32,
        Protect: u32,
        Type: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn VirtualQuery(
            address: *const c_void,
            buffer: *mut MemoryBasicInformation,
            length: usize,
        ) -> usize;
        fn GetProcessHeaps(count: u32, handles: *mut *mut c_void) -> u32;
        fn GetProcessHeap() -> *mut c_void;
    }

    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_PRIVATE: u32 = 0x2_0000;
    const MEM_MAPPED: u32 = 0x4_0000;
    const MEM_IMAGE: u32 = 0x100_0000;
    const USER_SPACE_END: usize = 0x0000_7FFF_FFFE_FFFF;

    #[derive(Default, Clone, Copy)]
    struct Agg {
        commit: usize,
        reserve: usize,
    }

    pub struct Summary {
        pub private_commit: usize,
        pub private_reserve: usize,
        pub mapped_commit: usize,
        pub image_commit: usize,
        pub regions: u32,
        /// `(địa chỉ gốc, commit, commit+reserve, nhãn)`, giảm dần theo commit. Nhãn: `rust-heap` (khối chứa
        /// heap Rust), `proc-heap` (heap mặc định của tiến trình), `win32-heap` (heap Win32 khác), hoặc rỗng.
        pub top: Vec<(usize, usize, usize, &'static str)>,
    }

    pub fn summarize() -> Option<Summary> {
        // Địa chỉ một khối do allocator Rust cấp: dùng để nhận ra khối arena của heap Rust.
        let probe = Box::new(0u64);
        let rust_addr = &*probe as *const u64 as usize;

        let mut per_base: HashMap<usize, Agg> = HashMap::new();
        let mut sum = Summary {
            private_commit: 0,
            private_reserve: 0,
            mapped_commit: 0,
            image_commit: 0,
            regions: 0,
            top: Vec::new(),
        };
        let mut rust_base = 0usize;

        // SAFETY: `VirtualQuery` chỉ đọc siêu dữ liệu vùng nhớ; `mbi` là cấu trúc `repr(C)` toàn số
        // nguyên/con trỏ khởi tạo bằng 0, độ dài truyền vào đúng bằng kích thước của nó.
        unsafe {
            let mut mbi: MemoryBasicInformation = zeroed();
            let mut addr: usize = 0x1_0000;
            while addr < USER_SPACE_END {
                let got = VirtualQuery(
                    addr as *const c_void,
                    &mut mbi,
                    size_of::<MemoryBasicInformation>(),
                );
                if got == 0 || mbi.RegionSize == 0 {
                    break;
                }
                let base = mbi.BaseAddress as usize;
                let abase = mbi.AllocationBase as usize;
                let size = mbi.RegionSize;
                if base <= rust_addr && rust_addr < base.saturating_add(size) {
                    rust_base = abase;
                }
                sum.regions += 1;
                match mbi.State {
                    MEM_COMMIT => match mbi.Type {
                        MEM_PRIVATE => {
                            sum.private_commit += size;
                            per_base.entry(abase).or_default().commit += size;
                        }
                        MEM_MAPPED => sum.mapped_commit += size,
                        MEM_IMAGE => sum.image_commit += size,
                        _ => {}
                    },
                    MEM_RESERVE => {
                        if mbi.Type == MEM_PRIVATE {
                            sum.private_reserve += size;
                            per_base.entry(abase).or_default().reserve += size;
                        }
                    }
                    _ => {}
                }
                addr = match base.checked_add(size) {
                    Some(next) if next > addr => next,
                    _ => break,
                };
            }
        }
        drop(probe);

        // Nhận diện heap Win32: trên x64, handle heap = địa chỉ đầu của đoạn (segment) đầu tiên.
        let mut heap_label: HashMap<usize, &'static str> = HashMap::new();
        // SAFETY: `GetProcessHeaps` ghi tối đa 64 handle vào mảng cục bộ; `GetProcessHeap` luôn hợp lệ.
        unsafe {
            let default_heap = GetProcessHeap() as usize;
            let mut handles = [std::ptr::null_mut::<c_void>(); 64];
            let n = (GetProcessHeaps(handles.len() as u32, handles.as_mut_ptr()) as usize)
                .min(handles.len());
            for h in &handles[..n] {
                let key = *h as usize;
                heap_label.insert(
                    key,
                    if key == default_heap { "proc-heap" } else { "win32-heap" },
                );
            }
        }

        let mut list: Vec<(usize, Agg)> = per_base
            .into_iter()
            .filter(|(_, a)| a.commit > 0)
            .collect();
        list.sort_by(|a, b| b.1.commit.cmp(&a.1.commit));
        sum.top = list
            .into_iter()
            .take(10)
            .map(|(base, a)| {
                let label = if base == rust_base {
                    "rust-heap"
                } else {
                    heap_label.get(&base).copied().unwrap_or("")
                };
                (base, a.commit, a.commit + a.reserve, label)
            })
            .collect();
        Some(sum)
    }
}

// ---------------------------------------------------------------------------
// Linux (phát triển): /proc/self/status
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod linux {
    use super::ProcMem;

    fn kib_field(status: &str, key: &str) -> Option<u64> {
        status
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|rest| {
                rest.trim()
                    .trim_end_matches("kB")
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
            .map(|kb| kb * 1024)
    }

    pub fn read() -> ProcMem {
        let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
            return ProcMem::default();
        };
        ProcMem {
            working_set: kib_field(&status, "VmRSS:"),
            peak_working_set: kib_field(&status, "VmHWM:"),
            private: kib_field(&status, "RssAnon:"),
            peak_commit: None,
            threads: status
                .lines()
                .find_map(|l| l.strip_prefix("Threads:"))
                .and_then(|v| v.trim().parse::<u32>().ok()),
        }
    }
}

// ---------------------------------------------------------------------------
// Đếm heap Rust (chỉ khi build `--features ram-probe`)
// ---------------------------------------------------------------------------

#[cfg(feature = "ram-probe")]
use std::alloc::{GlobalAlloc, Layout};

#[cfg(feature = "ram-probe")]
static LIVE_BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(feature = "ram-probe")]
static PEAK_BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Bộ cấp phát thật nằm bên dưới bộ đếm: `mimalloc`, hoặc bộ cấp phát lai khi bật `hybrid-alloc`.
#[cfg(all(feature = "ram-probe", feature = "hybrid-alloc"))]
static INNER: crate::system::hybrid_alloc::HybridAlloc = crate::system::hybrid_alloc::HybridAlloc;
#[cfg(all(feature = "ram-probe", not(feature = "hybrid-alloc")))]
static INNER: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// `GlobalAlloc` bọc bộ cấp phát thật (`INNER`) và đếm số byte đang sống + đỉnh. Chỉ được đăng ký làm
/// `#[global_allocator]` khi bật feature `ram-probe` (xem `main.rs`); bản thường không tốn gì.
#[cfg(feature = "ram-probe")]
pub struct CountingAlloc;

/// Ngưỡng một lần cấp phát bị coi là "lớn" và được ghi log kèm backtrace.
#[cfg(feature = "ram-probe")]
const BIG_ALLOC_BYTES: usize = 4 * 1024 * 1024;
/// Số dòng `[ram-bigalloc]` tối đa mỗi lần chạy.
#[cfg(feature = "ram-probe")]
const BIG_ALLOC_MAX_REPORTS: u32 = 120;
#[cfg(feature = "ram-probe")]
static BIG_ALLOC_REPORTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[cfg(feature = "ram-probe")]
thread_local! {
    /// Chặn đệ quy: ghi log/backtrace cũng cấp phát bộ nhớ và sẽ quay lại `GlobalAlloc`.
    static IN_BIG_REPORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Ghi một cấp phát lớn (kèm tên luồng + backtrace rút gọn). Chạy sau khi cấp phát đã xong, ngoài mọi
/// vùng găng của allocator; có cờ chống đệ quy theo luồng và giới hạn số dòng.
#[cfg(feature = "ram-probe")]
#[cold]
#[inline(never)]
fn report_big_alloc(kind: &str, size: usize) {
    if BIG_ALLOC_REPORTS.load(Ordering::Relaxed) >= BIG_ALLOC_MAX_REPORTS {
        return;
    }
    // `try_with`: TLS có thể đã bị huỷ ở cuối đời luồng.
    let entered = IN_BIG_REPORT
        .try_with(|flag| {
            if flag.get() {
                false
            } else {
                flag.set(true);
                true
            }
        })
        .unwrap_or(false);
    if !entered {
        return;
    }
    BIG_ALLOC_REPORTS.fetch_add(1, Ordering::Relaxed);
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("<unnamed>").to_string();
    let bt: String = std::backtrace::Backtrace::force_capture()
        .to_string()
        .chars()
        .take(2000)
        .collect();
    tracing::info!(
        "[ram-bigalloc] kind={kind} size={}MB thread={name}\n{bt}",
        mb(size as u64)
    );
    let _ = IN_BIG_REPORT.try_with(|flag| flag.set(false));
}

#[cfg(feature = "ram-probe")]
#[inline]
fn note_grow(by: usize) {
    let now = LIVE_BYTES.fetch_add(by, Ordering::Relaxed).wrapping_add(by);
    PEAK_BYTES.fetch_max(now, Ordering::Relaxed);
}

#[cfg(feature = "ram-probe")]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = INNER.alloc(layout);
        if !p.is_null() {
            note_grow(layout.size());
            if layout.size() >= BIG_ALLOC_BYTES {
                report_big_alloc("alloc", layout.size());
            }
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = INNER.alloc_zeroed(layout);
        if !p.is_null() {
            note_grow(layout.size());
            if layout.size() >= BIG_ALLOC_BYTES {
                report_big_alloc("alloc_zeroed", layout.size());
            }
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        INNER.dealloc(ptr, layout);
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = INNER.realloc(ptr, layout, new_size);
        if !p.is_null() {
            if new_size >= layout.size() {
                note_grow(new_size - layout.size());
                if new_size >= BIG_ALLOC_BYTES && layout.size() < BIG_ALLOC_BYTES {
                    report_big_alloc("realloc", new_size);
                }
            } else {
                LIVE_BYTES.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        p
    }
}

#[cfg(feature = "ram-probe")]
fn rust_heap_bytes() -> Option<(u64, u64)> {
    Some((
        LIVE_BYTES.load(Ordering::Relaxed) as u64,
        PEAK_BYTES.load(Ordering::Relaxed) as u64,
    ))
}

#[cfg(not(feature = "ram-probe"))]
fn rust_heap_bytes() -> Option<(u64, u64)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mb_formats_with_one_decimal() {
        assert_eq!(mb(0), "0.0");
        assert_eq!(mb(1024 * 1024), "1.0");
        assert_eq!(mb(1536 * 1024), "1.5");
        assert_eq!(opt_mb(None), "n/a");
    }

    #[test]
    fn snapshot_line_has_all_sections() {
        let line = snapshot_line("test");
        for needle in ["[ram-probe]", "tag=test", "ws=", "private=", "| img ", "| sqlite="] {
            assert!(line.contains(needle), "thiếu `{needle}` trong: {line}");
        }
    }
}
