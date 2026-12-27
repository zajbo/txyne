//! Plain-text log file: `txyne.log` in the data folder (%LOCALAPPDATA%\Txyne).
//! Errors and key events are appended there, so a problem can be sent with the file.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// The log is started again once it grows past this size.
const MAX_BYTES: u64 = 1024 * 1024;

static WRITE_LOCK: Mutex<()> = Mutex::new(());

struct FileLog;

impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let _guard = WRITE_LOCK.lock();
        let line = format!("{} {:<5} {}\n", timestamp(), r.level(), r.args());
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path()) {
            let _ = f.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

/// Where the log file is.
pub fn path() -> PathBuf {
    crate::config::data_dir().join("txyne.log")
}

/// Installs the file logger. Call once at startup.
pub fn init() {
    let p = path();
    if std::fs::metadata(&p).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
        let _ = std::fs::remove_file(&p);
    }
    if log::set_boxed_logger(Box::new(FileLog)).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
        log::info!("Txyne {} ({}) started", env!("CARGO_PKG_VERSION"), env!("TXYNE_COMMIT"));
    }
}

/// UTC time as `YYYY-MM-DD HH:MM:SS`, without a date crate.
fn timestamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from day count (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn timestamp_has_expected_shape() {
        let t = super::timestamp();
        assert_eq!(t.len(), 19, "{t}");
        assert!(t.starts_with("20"), "{t}");
    }
}
