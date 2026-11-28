//! Future battery runtime prediction engine (TTE / TTF, EMA-5m, EMA-15m,
//! Bull/Base/Bear confidence bands, What-If simulator, and projection trajectory).

use crate::types::{AppPowerSample, BatterySample, PowerState, RuntimeForecast, WhatIfScenario};

pub struct RuntimePredictor {
    ema_5m_watts: Option<f64>,
    ema_15m_watts: Option<f64>,
}

impl RuntimePredictor {
    pub fn new() -> Self {
        Self {
            ema_5m_watts: None,
            ema_15m_watts: None,
        }
    }

    /// Updates EMA-5m and EMA-15m with a 1-second sample and computes the forecast.
    pub fn update(&mut self, battery: &BatterySample, apps: &[AppPowerSample]) -> RuntimeForecast {
        let w = battery.watts.max(0.1);
        // Alpha for 1s sampling: 2 / (N + 1)
        let alpha_5m = 2.0 / (300.0 + 1.0);
        let alpha_15m = 2.0 / (900.0 + 1.0);

        self.ema_5m_watts = Some(match self.ema_5m_watts {
            Some(prev) => alpha_5m * w + (1.0 - alpha_5m) * prev,
            None => w,
        });
        self.ema_15m_watts = Some(match self.ema_15m_watts {
            Some(prev) => alpha_15m * w + (1.0 - alpha_15m) * prev,
            None => w,
        });

        let ema5 = self.ema_5m_watts.unwrap_or(w);
        let ema15 = self.ema_15m_watts.unwrap_or(w);

        let energy_target_wh = match battery.state {
            PowerState::Charging => (battery.energy_full_wh - battery.energy_remaining_wh).max(0.0),
            _ => battery.energy_remaining_wh.max(0.0),
        };

        let to_minutes = |watts: f64| -> Option<f64> {
            if watts > 0.2 {
                Some((energy_target_wh / watts) * 60.0)
            } else {
                None
            }
        };

        let instantaneous_minutes = to_minutes(w);
        let ema_5m_minutes = to_minutes(ema5);
        let ema_15m_minutes = to_minutes(ema15);

        let base_minutes = ema_5m_minutes.or(instantaneous_minutes);
        let bull_minutes = to_minutes((ema5 * 0.80).max(0.5));
        let bear_minutes = to_minutes(ema5 * 1.25);

        // Build future projection trajectory (minutes_from_now, projected_soc_percent)
        let mut trajectory = Vec::new();
        if let Some(base_m) = base_minutes {
            if base_m > 0.0 {
                let steps = 10;
                for i in 0..=steps {
                    let frac = i as f64 / steps as f64;
                    let t_min = base_m * frac;
                    let soc = match battery.state {
                        PowerState::Charging => {
                            battery.soc_percent + (100.0 - battery.soc_percent) * frac
                        }
                        _ => battery.soc_percent * (1.0 - frac),
                    };
                    trajectory.push((t_min, soc.clamp(0.0, 100.0)));
                }
            }
        }

        // What-If Scenario: closing the #1 power-consuming app
        let what_if = if battery.state != PowerState::Charging {
            apps.first().and_then(|top| {
                let current_tte = base_minutes?;
                let new_watts = (ema5 - top.watts).max(1.0);
                let projected_tte = to_minutes(new_watts)?;
                let gained = (projected_tte - current_tte).max(0.0);
                Some(WhatIfScenario {
                    target_app: top.name.clone(),
                    saved_watts: top.watts,
                    current_tte_minutes: current_tte,
                    projected_tte_minutes: projected_tte,
                    gained_minutes: gained,
                })
            })
        } else {
            None
        };

        RuntimeForecast {
            state: battery.state,
            instantaneous_minutes,
            ema_5m_minutes,
            ema_15m_minutes,
            bull_minutes,
            base_minutes,
            bear_minutes,
            trajectory,
            what_if,
        }
    }
}

impl Default for RuntimePredictor {
    fn default() -> Self {
        Self::new()
    }
}

/// Formats minutes into `Xh Ym`.
pub fn format_duration_minutes(mins: Option<f64>) -> String {
    match mins {
        Some(m) if m.is_finite() && m >= 0.0 => {
            let total_m = m.round() as u64;
            let h = total_m / 60;
            let rem_m = total_m % 60;
            if h > 0 {
                format!("{h}h {rem_m:02}m")
            } else {
                format!("{rem_m}m")
            }
        }
        _ => "--".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn predicts_tte_and_what_if() {
        let mut pred = RuntimePredictor::new();
        let bat = BatterySample {
            timestamp: Utc::now(),
            watts: 20.0,
            voltage_v: 11.4,
            current_a: 1.75,
            soc_percent: 50.0,
            energy_remaining_wh: 30.0,
            energy_full_wh: 60.0,
            energy_design_wh: 60.0,
            cycle_count: Some(100),
            temperature_c: Some(32.0),
            state: PowerState::Discharging,
            source: "test".to_string(),
        };
        let apps = vec![AppPowerSample {
            name: "firefox".to_string(),
            pid: 1234,
            watts: 10.0,
            cpu_percent: 45.0,
            memory_mb: 800.0,
            disk_bytes_per_sec: 0,
            share_percent: 50.0,
        }];
        let forecast = pred.update(&bat, &apps);
        assert_eq!(forecast.instantaneous_minutes.unwrap().round(), 90.0);
        let wi = forecast.what_if.unwrap();
        assert_eq!(wi.target_app, "firefox");
        assert!(wi.gained_minutes > 80.0);
    }
}
