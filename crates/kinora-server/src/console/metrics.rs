//! Only count payload bytes actually produced by HTTP bodies. Do not retain
//! headers, queries, addresses, file names or samples from user traffic.
use super::*;
use http_body_util::BodyExt;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Instant;

#[derive(Default)]
pub(crate) struct Monitor {
    sent: Arc<AtomicU64>,
    last: Mutex<Option<Sample>>,
}

struct Sample {
    time: Instant,
    sent: u64,
    ticks: Option<(u64, u64)>,
    rate: Option<u64>,
    cpu: Option<f64>,
}

// /proc/stat includes the two guest counters in user and nice. Exclude
// those extra columns. Paused CPUs and I/O wait do not count as busy.
#[cfg(any(test, target_os = "linux"))]
fn cpu_ticks(line: &str) -> Option<(u64, u64)> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let times = fields
        .take(8)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    Some((
        times.iter().sum(),
        times.get(3)? + times.get(4).copied().unwrap_or_default(),
    ))
}

#[cfg(target_os = "linux")]
fn status() -> (Option<(u64, u64)>, Option<u64>) {
    let ticks = std::fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| cpu_ticks(s.lines().next()?));
    let bytes = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            let line = s.lines().find(|line| line.starts_with("VmRSS:"))?;
            line.split_whitespace()
                .nth(1)?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        });
    (ticks, bytes)
}

#[cfg(not(target_os = "linux"))]
fn status() -> (Option<(u64, u64)>, Option<u64>) {
    (None, None)
}

impl Monitor {
    pub(crate) fn count(&self, response: Response) -> Response {
        let total = self.sent.clone();
        response.map(|body| {
            Body::new(body.map_frame(move |frame| {
                if let Some(data) = frame.data_ref() {
                    total.fetch_add(data.len() as u64, Ordering::Relaxed);
                }
                frame
            }))
        })
    }

    pub(super) fn read(&self) -> serde_json::Value {
        let (ticks, bytes) = status();
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let sent = self.sent.load(Ordering::Relaxed);
        let mut sample = Sample {
            time: now,
            sent,
            ticks,
            rate: None,
            cpu: None,
        };
        if let Some(previous) = last.as_ref() {
            let elapsed = now.duration_since(previous.time).as_secs_f64();
            if elapsed < 0.75 {
                return previous.json(bytes);
            }
            sample.rate = Some(((sent - previous.sent) as f64 / elapsed).round() as u64);
            sample.cpu = ticks
                .zip(previous.ticks)
                .and_then(|((total, idle), (t, i))| {
                    let all = total.checked_sub(t)?;
                    let busy = all.saturating_sub(idle.saturating_sub(i));
                    (all > 0).then(|| (busy as f64 * 1000. / all as f64).round() / 10.)
                });
        }
        let data = sample.json(bytes);
        *last = Some(sample);
        data
    }
}

impl Sample {
    fn json(&self, bytes: Option<u64>) -> serde_json::Value {
        json!({"hostCpuPercent":self.cpu, "residentBytes":bytes,
            "sentBytes":self.sent, "bytesPerSecond":self.rate})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linux_cpu_omits_guest_columns_and_handles_missing_io_wait() {
        assert_eq!(cpu_ticks("cpu  21 3 2 54 3 5 1 1 5 2"), Some((90, 57)));
        assert_eq!(cpu_ticks("cpu 1 2 3 4"), Some((10, 4)));
        assert_eq!(cpu_ticks("cpu 2"), None);
    }
}
