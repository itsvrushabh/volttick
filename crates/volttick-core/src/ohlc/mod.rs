//! OHLC candlestick aggregator for system-wide `BAT / PWR` and per-app `APP / PWR`.

use crate::types::{AppOhlcCandle, AppPowerSample, BatterySample, OhlcCandle, Timeframe};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone)]
struct SamplePoint {
    battery: BatterySample,
    app_watts: HashMap<String, f64>,
}

/// Aggregates 1-second hardware & process samples into OHLC candles.
pub struct OhlcAggregator {
    history: VecDeque<SamplePoint>,
    max_samples: usize,
}

impl OhlcAggregator {
    pub fn new(max_samples: usize) -> Self {
        Self {
            history: VecDeque::with_capacity(max_samples),
            max_samples,
        }
    }

    pub fn push(&mut self, battery: BatterySample, apps: &[AppPowerSample]) {
        let mut app_watts = HashMap::new();
        for app in apps {
            *app_watts.entry(app.name.clone()).or_insert(0.0) += app.watts;
        }
        if self.history.len() >= self.max_samples {
            self.history.pop_front();
        }
        self.history.push_back(SamplePoint { battery, app_watts });
    }

    /// Builds system-wide `BAT / PWR` OHLC candles for the given timeframe.
    pub fn candles(&self, timeframe: Timeframe) -> Vec<OhlcCandle> {
        let bucket_secs = timeframe.seconds();
        let mut buckets: Vec<(i64, Vec<&SamplePoint>)> = Vec::new();

        for point in &self.history {
            let ts = point.battery.timestamp.timestamp();
            let bucket_id = ts - ts.rem_euclid(bucket_secs);
            if let Some(last) = buckets.last_mut() {
                if last.0 == bucket_id {
                    last.1.push(point);
                    continue;
                }
            }
            buckets.push((bucket_id, vec![point]));
        }

        buckets
            .into_iter()
            .filter_map(|(bucket_id, pts)| {
                let first = pts.first()?;
                let last = pts.last()?;
                let open_w = first.battery.watts;
                let close_w = last.battery.watts;
                let high_w = pts
                    .iter()
                    .map(|p| p.battery.watts)
                    .fold(f64::NEG_INFINITY, f64::max);
                let low_w = pts
                    .iter()
                    .map(|p| p.battery.watts)
                    .fold(f64::INFINITY, f64::min);

                // Energy volume in mWh: sum(W * 1s) / 3.6
                let volume_mwh: f64 = pts.iter().map(|p| p.battery.watts / 3.6).sum();

                let mut app_sums: HashMap<String, f64> = HashMap::new();
                let count = pts.len() as f64;
                for p in &pts {
                    for (name, w) in &p.app_watts {
                        *app_sums.entry(name.clone()).or_insert(0.0) += w / count;
                    }
                }

                let start = DateTime::<Utc>::from_timestamp(bucket_id, 0)?;
                let end = DateTime::<Utc>::from_timestamp(bucket_id + bucket_secs, 0)?;

                Some(OhlcCandle {
                    start,
                    end,
                    open_w,
                    high_w,
                    low_w,
                    close_w,
                    soc_percent: last.battery.soc_percent,
                    volume_mwh,
                    state: last.battery.state,
                    app_watts: app_sums,
                })
            })
            .collect()
    }

    /// Builds per-application `APP / PWR` OHLC candles.
    pub fn app_candles(&self, app_name: &str, timeframe: Timeframe) -> Vec<AppOhlcCandle> {
        let sys_candles = self.candles(timeframe);
        let bucket_secs = timeframe.seconds();
        let mut out = Vec::with_capacity(sys_candles.len());

        for c in sys_candles {
            let start_ts = c.start.timestamp();
            let end_ts = start_ts + bucket_secs;
            let pts: Vec<f64> = self
                .history
                .iter()
                .filter(|p| {
                    let t = p.battery.timestamp.timestamp();
                    t >= start_ts && t < end_ts
                })
                .map(|p| p.app_watts.get(app_name).copied().unwrap_or(0.0))
                .collect();

            if pts.is_empty() {
                continue;
            }
            let open_w = *pts.first().unwrap_or(&0.0);
            let close_w = *pts.last().unwrap_or(&0.0);
            let high_w = pts.iter().copied().fold(0.0_f64, f64::max);
            let low_w = pts.iter().copied().fold(f64::INFINITY, f64::min);
            let share_percent = if c.close_w > 0.0 {
                (close_w / c.close_w) * 100.0
            } else {
                0.0
            };

            out.push(AppOhlcCandle {
                start: c.start,
                open_w,
                high_w,
                low_w,
                close_w,
                share_percent,
            });
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::PowerState;
    use chrono::Duration;

    #[test]
    fn aggregates_15s_candles() {
        let mut agg = OhlcAggregator::new(100);
        let base = Utc::now();
        for i in 0..30 {
            let sample = BatterySample {
                timestamp: base + Duration::seconds(i),
                watts: 10.0 + (i % 5) as f64,
                voltage_v: 11.4,
                current_a: 1.0,
                soc_percent: 80.0,
                energy_remaining_wh: 40.0,
                energy_full_wh: 50.0,
                energy_design_wh: 50.0,
                cycle_count: Some(10),
                temperature_c: Some(30.0),
                state: PowerState::Discharging,
                source: "test".to_string(),
            };
            agg.push(sample, &[]);
        }
        let candles = agg.candles(Timeframe::S15);
        assert!(!candles.is_empty());
        assert!(candles.iter().all(|c| c.high_w >= c.low_w));
    }
}
