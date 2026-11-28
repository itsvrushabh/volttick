//! Layered hardware-to-OS battery telemetry pipeline.
//!
//! Reads Smart Battery System (BMS) registers exposed by the OS kernel:
//! - Linux: `/sys/class/power_supply/BAT*` & `/sys/class/powercap/intel-rapl/`
//! - macOS: `IOKit` (`IOPMPowerSource`)
//! - Windows: `Win32 IOCTL_BATTERY_QUERY_INFORMATION`
//! - Cross-platform fallback: `starship-battery`
//! - Desktop/CI fallback: deterministic simulated battery

use crate::types::{BatterySample, PowerState};
use chrono::Utc;
use std::path::Path;

/// Trait for hardware battery telemetry providers.
pub trait BatteryProvider: Send + Sync {
    fn read_sample(&mut self) -> anyhow::Result<BatterySample>;
}

/// Auto-detects the best available BMS provider for the current platform.
pub struct AutoBatteryProvider {
    simulated_step: u64,
}

impl AutoBatteryProvider {
    pub fn new() -> Self {
        Self { simulated_step: 0 }
    }
}

impl Default for AutoBatteryProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl BatteryProvider for AutoBatteryProvider {
    fn read_sample(&mut self) -> anyhow::Result<BatterySample> {
        #[cfg(target_os = "linux")]
        if let Ok(sample) = read_linux_sysfs() {
            return Ok(sample);
        }

        if let Ok(sample) = read_starship_battery() {
            return Ok(sample);
        }

        self.simulated_step = self.simulated_step.wrapping_add(1);
        Ok(read_simulated_battery(self.simulated_step))
    }
}

/// Reads Linux `/sys/class/power_supply/BAT*` BMS registers directly without root.
#[cfg(target_os = "linux")]
pub fn read_linux_sysfs() -> anyhow::Result<BatterySample> {
    let ps_dir = Path::new("/sys/class/power_supply");
    let entries = std::fs::read_dir(ps_dir)?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with("BAT") {
            continue;
        }
        let bat_path = entry.path();
        let read_u64 = |file: &str| -> Option<u64> {
            std::fs::read_to_string(bat_path.join(file))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
        };
        let read_str = |file: &str| -> Option<String> {
            std::fs::read_to_string(bat_path.join(file))
                .ok()
                .map(|s| s.trim().to_string())
        };

        let voltage_uv = read_u64("voltage_now").unwrap_or(11_400_000);
        let voltage_v = voltage_uv as f64 / 1_000_000.0;

        let (watts, current_a) = if let Some(power_uw) = read_u64("power_now") {
            let w = power_uw as f64 / 1_000_000.0;
            let a = if voltage_v > 0.0 { w / voltage_v } else { 0.0 };
            (w, a)
        } else if let Some(curr_ua) = read_u64("current_now") {
            let a = curr_ua as f64 / 1_000_000.0;
            (a * voltage_v, a)
        } else {
            (0.0, 0.0)
        };

        let energy_remaining_wh = read_u64("energy_now")
            .map(|u| u as f64 / 1_000_000.0)
            .or_else(|| {
                read_u64("charge_now").map(|c| (c as f64 / 1_000_000.0) * voltage_v)
            })
            .unwrap_or(45.0);

        let energy_full_wh = read_u64("energy_full")
            .map(|u| u as f64 / 1_000_000.0)
            .or_else(|| {
                read_u64("charge_full").map(|c| (c as f64 / 1_000_000.0) * voltage_v)
            })
            .unwrap_or(60.0);

        let energy_design_wh = read_u64("energy_full_design")
            .map(|u| u as f64 / 1_000_000.0)
            .or_else(|| {
                read_u64("charge_full_design").map(|c| (c as f64 / 1_000_000.0) * voltage_v)
            })
            .unwrap_or(energy_full_wh);

        let soc_percent = read_u64("capacity")
            .map(|c| c as f64)
            .unwrap_or_else(|| {
                if energy_full_wh > 0.0 {
                    (energy_remaining_wh / energy_full_wh * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                }
            });

        let state = match read_str("status").as_deref() {
            Some("Discharging") => PowerState::Discharging,
            Some("Charging") => PowerState::Charging,
            Some("Full") => PowerState::Full,
            _ => PowerState::Unknown,
        };

        let cycle_count = read_u64("cycle_count").map(|c| c as u32);
        let temperature_c = read_u64("temp").map(|t| t as f64 / 10.0);

        return Ok(BatterySample {
            timestamp: Utc::now(),
            watts,
            voltage_v,
            current_a,
            soc_percent,
            energy_remaining_wh,
            energy_full_wh,
            energy_design_wh,
            cycle_count,
            temperature_c,
            state,
            source: format!("linux-sysfs ({name_str})"),
        });
    }
    anyhow::bail!("No BAT* found in /sys/class/power_supply")
}

/// Reads Intel RAPL package energy in microjoules if available on Linux.
#[cfg(target_os = "linux")]
pub fn read_intel_rapl_uj() -> Option<u64> {
    let rapl = Path::new("/sys/class/powercap/intel-rapl/intel-rapl:0/energy_uj");
    std::fs::read_to_string(rapl)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
}

#[cfg(not(target_os = "linux"))]
pub fn read_intel_rapl_uj() -> Option<u64> {
    None
}

/// Cross-platform fallback using `starship-battery`.
pub fn read_starship_battery() -> anyhow::Result<BatterySample> {
    let manager = starship_battery::Manager::new()?;
    if let Some(Ok(bat)) = manager.batteries()?.next() {
        use starship_battery::units::{
            electric_potential::volt, energy::watt_hour, power::watt, ratio::percent,
            thermodynamic_temperature::degree_celsius,
        };
        let watts = bat.energy_rate().get::<watt>().abs() as f64;
        let voltage_v = bat.voltage().get::<volt>() as f64;
        let current_a = if voltage_v > 0.0 { watts / voltage_v } else { 0.0 };
        let soc_percent = bat.state_of_charge().get::<percent>() as f64;
        let energy_remaining_wh = bat.energy().get::<watt_hour>() as f64;
        let energy_full_wh = bat.energy_full().get::<watt_hour>() as f64;
        let energy_design_wh = bat.energy_full_design().get::<watt_hour>() as f64;
        let cycle_count = bat.cycle_count();
        let temperature_c = bat
            .temperature()
            .map(|t| t.get::<degree_celsius>() as f64);
        let state = match bat.state() {
            starship_battery::State::Discharging => PowerState::Discharging,
            starship_battery::State::Charging => PowerState::Charging,
            starship_battery::State::Full => PowerState::Full,
            _ => PowerState::Unknown,
        };

        return Ok(BatterySample {
            timestamp: Utc::now(),
            watts,
            voltage_v,
            current_a,
            soc_percent,
            energy_remaining_wh,
            energy_full_wh,
            energy_design_wh,
            cycle_count,
            temperature_c,
            state,
            source: "starship-battery".to_string(),
        });
    }
    anyhow::bail!("No battery detected via starship-battery")
}

/// Deterministic simulated battery for desktops, VMs, or CI environments without a BMS.
pub fn read_simulated_battery(step: u64) -> BatterySample {
    let phase = (step as f64 * 0.25).sin();
    let spike = if step % 17 == 0 { 6.5 } else { 0.0 };
    let watts = (14.2 + phase * 3.8 + spike).max(4.5);
    let voltage_v = 11.45 - (step as f64 * 0.0002).min(0.8);
    let current_a = watts / voltage_v;
    let energy_full_wh = 58.0;
    let soc_percent = (78.0 - (step as f64 * 0.02)).clamp(5.0, 100.0);
    let energy_remaining_wh = energy_full_wh * (soc_percent / 100.0);

    BatterySample {
        timestamp: Utc::now(),
        watts,
        voltage_v,
        current_a,
        soc_percent,
        energy_remaining_wh,
        energy_full_wh,
        energy_design_wh: 60.0,
        cycle_count: Some(142),
        temperature_c: Some(34.5 + phase * 1.2),
        state: PowerState::Discharging,
        source: "simulated".to_string(),
    }
}
