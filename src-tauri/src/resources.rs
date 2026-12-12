//! Sinais baratos do próprio Windows. Falha de leitura conserva o comportamento normal.
use std::time::Duration;

#[cfg(windows)]
pub fn low_memory() -> bool {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a estrutura tem o tamanho e a duração exigidos pela API.
    unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok()
        && under_pressure(status.dwMemoryLoad, status.ullAvailPhys)
}

#[cfg(not(windows))]
pub fn low_memory() -> bool {
    false
}

#[cfg(any(windows, test))]
fn under_pressure(load: u32, available_bytes: u64) -> bool {
    load >= 90 && available_bytes < 1536 * 1024 * 1024
}

/// Duas leituras seguidas (intervalo de 15 s). Depois de uma intervenção
/// dá um minuto ao sistema para devolver páginas e reavaliar a pressão.
#[derive(Default)]
pub struct Pressure {
    previous: bool,
    cooldown: u8,
}

impl Pressure {
    pub fn observe(&mut self, low: bool) -> bool {
        let sustained = self.previous && low;
        self.previous = low;
        self.cooldown = self.cooldown.saturating_sub(1);
        if sustained && self.cooldown == 0 {
            self.cooldown = 4;
            return true;
        }
        false
    }
}

#[cfg(windows)]
fn cpu_times() -> Option<(u64, u64)> {
    use windows::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    let (mut idle, mut kernel, mut user) = Default::default();
    // SAFETY: os três parâmetros apontam para FILETIMEs válidos até a volta.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

#[cfg(not(windows))]
fn cpu_times() -> Option<(u64, u64)> {
    None
}

fn busy(before: Option<(u64, u64)>, now: Option<(u64, u64)>) -> bool {
    let (Some((idle0, total0)), Some((idle, total))) = (before, now) else {
        return false;
    };
    let elapsed = total.saturating_sub(total0);
    elapsed > 0 && idle.saturating_sub(idle0).saturating_mul(5) < elapsed
}

/// Dá à página anterior a primeira fatia de CPU. A verificação só ocorre
/// durante uma restauração e nunca mantém o lock do estado durante a espera.
pub fn wait_for_slot(ready: impl Fn() -> bool) {
    let mut before = cpu_times();
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(500));
        let now = cpu_times();
        if ready() && !low_memory() && !busy(before, now) {
            return;
        }
        before = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pressure_needs_two_signals_and_backs_off() {
        assert!(!under_pressure(89, 64));
        assert!(!under_pressure(95, 2 * 1024 * 1024 * 1024));
        assert!(under_pressure(91, 512 * 1024 * 1024));
        let mut p = Pressure::default();
        assert_eq!(
            [true, false, true, true, true, true, true, true].map(|low| p.observe(low)),
            [false, false, false, true, false, false, false, true]
        );
    }
    #[test]
    fn cpu_uses_deltas_and_tolerates_missing_data() {
        assert!(busy(Some((100, 500)), Some((119, 600))));
        assert!(!busy(Some((100, 500)), Some((120, 600))));
        assert!(!busy(Some((100, 500)), Some((100, 500))));
        assert!(!busy(None, Some((0, 200))));
    }
}
