use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Battery charging/discharging state reported by the BMS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerState {
    Discharging,
    Charging,
    Full,
    Unknown,
}

/// Raw 1-second hardware telemetry sample from the OS BMS interface.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatterySample {
    pub timestamp: DateTime<Utc>,
    /// Signed power in Watts: positive = discharging draw, negative = AC charging (or vice versa in P&L).
    /// We store magnitude in `watts` (>= 0.0) and `state` for direction.
    pub watts: f64,
    /// Voltage in Volts.
    pub voltage_v: f64,
    /// Current in Amperes.
    pub current_a: f64,
    /// State of charge (0.0 - 100.0%).
    pub soc_percent: f64,
    /// Remaining energy in Watt-hours.
    pub energy_remaining_wh: f64,
    /// Full-charge capacity in Watt-hours.
    pub energy_full_wh: f64,
    /// Design capacity in Watt-hours.
    pub energy_design_wh: f64,
    /// Battery cycle count (if exposed by BMS).
    pub cycle_count: Option<u32>,
    /// Battery cell temperature in Celsius (if exposed by BMS).
    pub temperature_c: Option<f64>,
    pub state: PowerState,
    /// Source backend name (e.g. "linux-sysfs", "iokit", "win32-ioctl", "starship-battery", "simulated").
    pub source: String,
}

/// Selectable candlestick aggregation timeframes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Timeframe {
    S15,
    M1,
    M5,
    M15,
    H1,
}

impl Timeframe {
    pub const ALL: [Timeframe; 5] = [
        Timeframe::S15,
        Timeframe::M1,
        Timeframe::M5,
        Timeframe::M15,
        Timeframe::H1,
    ];

    pub fn seconds(self) -> i64 {
        match self {
            Timeframe::S15 => 15,
            Timeframe::M1 => 60,
            Timeframe::M5 => 300,
            Timeframe::M15 => 900,
            Timeframe::H1 => 3600,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Timeframe::S15 => "15s",
            Timeframe::M1 => "1m",
            Timeframe::M5 => "5m",
            Timeframe::M15 => "15m",
            Timeframe::H1 => "1h",
        }
    }
}

/// OHLC candlestick for system-wide `BAT / PWR` chart.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OhlcCandle {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub open_w: f64,
    pub high_w: f64,
    pub low_w: f64,
    pub close_w: f64,
    /// Battery percentage at candle close.
    pub soc_percent: f64,
    /// Energy consumed (or charged) during this interval in mWh.
    pub volume_mwh: f64,
    /// Dominant power state during this candle.
    pub state: PowerState,
    /// Per-app average wattage during this candle window (for historical inspection).
    pub app_watts: HashMap<String, f64>,
}

/// Per-application power attribution sample.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPowerSample {
    pub name: String,
    pub pid: u32,
    pub watts: f64,
    pub cpu_percent: f32,
    pub memory_mb: f64,
    pub disk_bytes_per_sec: u64,
    pub share_percent: f64,
}

/// OHLC candlestick for a single application (`APP / PWR`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppOhlcCandle {
    pub start: DateTime<Utc>,
    pub open_w: f64,
    pub high_w: f64,
    pub low_w: f64,
    pub close_w: f64,
    pub share_percent: f64,
}

/// What-If scenario showing runtime gained by closing the #1 power-consuming app.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatIfScenario {
    pub target_app: String,
    pub saved_watts: f64,
    pub current_tte_minutes: f64,
    pub projected_tte_minutes: f64,
    pub gained_minutes: f64,
}

/// Live runtime prediction with Bull / Base / Bear confidence bands.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeForecast {
    pub state: PowerState,
    /// Instantaneous Time-to-Empty (or Time-to-Full if charging) in minutes.
    pub instantaneous_minutes: Option<f64>,
    /// EMA-5m forecast in minutes.
    pub ema_5m_minutes: Option<f64>,
    /// EMA-15m forecast in minutes.
    pub ema_15m_minutes: Option<f64>,
    /// Bull (best case) minutes.
    pub bull_minutes: Option<f64>,
    /// Base (EMA) minutes.
    pub base_minutes: Option<f64>,
    /// Bear (worst case) minutes.
    pub bear_minutes: Option<f64>,
    /// Projected depletion/full trajectory points: (minutes_from_now, projected_soc_percent).
    pub trajectory: Vec<(f64, f64)>,
    pub what_if: Option<WhatIfScenario>,
}

/// Complete telemetry snapshot broadcast to UIs and WebSocket clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub battery: BatterySample,
    pub idle_watts: f64,
    pub apps: Vec<AppPowerSample>,
    pub forecast: RuntimeForecast,
    pub candles: Vec<OhlcCandle>,
    pub timeframe: Timeframe,
}
