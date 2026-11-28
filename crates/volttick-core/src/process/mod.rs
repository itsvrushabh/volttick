//! Per-application power attribution model.
//!
//! Combines `sysinfo` process CPU/memory/disk telemetry with total BMS wattage
//! so that `Sum(W_app) + W_idle == W_total`.

use crate::types::AppPowerSample;
use sysinfo::{ProcessesToUpdate, System};

pub struct ProcessPowerTracker {
    sys: System,
    /// Baseline hardware floor (screen, motherboard, radios) in Watts.
    pub idle_floor_watts: f64,
}

impl ProcessPowerTracker {
    pub fn new() -> Self {
        let mut sys = System::new_all();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        Self {
            sys,
            idle_floor_watts: 3.5,
        }
    }

    /// Samples active processes and attributes `total_watts` across them.
    /// Returns `(idle_watts, sorted_apps)`.
    pub fn sample(&mut self, total_watts: f64) -> (f64, Vec<AppPowerSample>) {
        self.sys.refresh_processes(ProcessesToUpdate::All, true);

        let idle_watts = total_watts.min(self.idle_floor_watts).max(0.0);
        let dynamic_watts = (total_watts - idle_watts).max(0.0);

        let mut raw_weights: Vec<(u32, String, f32, f64, u64, f64)> = Vec::new();
        let mut total_weight = 0.0_f64;

        for (pid, proc_) in self.sys.processes() {
            let cpu = proc_.cpu_usage();
            let disk = proc_.disk_usage();
            let disk_bps = disk.read_bytes + disk.written_bytes;
            let mem_mb = proc_.memory() as f64 / (1024.0 * 1024.0);

            // Weight combines CPU% (primary) + disk I/O activity.
            let weight = (cpu as f64) + (disk_bps as f64 / 1_048_576.0) * 0.5;
            if weight > 0.05 {
                total_weight += weight;
                raw_weights.push((
                    pid.as_u32(),
                    proc_.name().to_string_lossy().into_owned(),
                    cpu,
                    mem_mb,
                    disk_bps,
                    weight,
                ));
            }
        }

        let mut apps: Vec<AppPowerSample> = raw_weights
            .into_iter()
            .map(
                |(pid, name, cpu_percent, memory_mb, disk_bytes_per_sec, weight)| {
                    let watts = if total_weight > 0.0 {
                        dynamic_watts * (weight / total_weight)
                    } else {
                        0.0
                    };
                    let share_percent = if total_watts > 0.0 {
                        (watts / total_watts) * 100.0
                    } else {
                        0.0
                    };
                    AppPowerSample {
                        name,
                        pid,
                        watts,
                        cpu_percent,
                        memory_mb,
                        disk_bytes_per_sec,
                        share_percent,
                    }
                },
            )
            .collect();

        apps.sort_by(|a, b| {
            b.watts
                .partial_cmp(&a.watts)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        apps.truncate(25);

        (idle_watts, apps)
    }
}

impl Default for ProcessPowerTracker {
    fn default() -> Self {
        Self::new()
    }
}
