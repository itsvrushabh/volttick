//! `volttick-desktop` — Real-time GPU-accelerated desktop trading terminal for battery & power.

use eframe::egui;
use std::time::{Duration, Instant};
use volttick_core::{
    hardware::{AutoBatteryProvider, BatteryProvider},
    ohlc::OhlcAggregator,
    predictor::{format_duration_minutes, RuntimePredictor},
    process::ProcessPowerTracker,
    AppPowerSample, BatterySample, OhlcCandle, PowerState, RuntimeForecast, Timeframe,
};

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_title("VoltTick — Battery & Power Trading Terminal"),
        ..Default::default()
    };

    eframe::run_native(
        "VoltTick",
        options,
        Box::new(|_cc| Ok(Box::new(VoltTickDesktop::new()))),
    )
}

#[derive(PartialEq, Eq)]
enum ChartMode {
    System,
    App(String),
}

struct VoltTickDesktop {
    provider: AutoBatteryProvider,
    proc_tracker: ProcessPowerTracker,
    predictor: RuntimePredictor,
    aggregator: OhlcAggregator,
    battery: BatterySample,
    idle_watts: f64,
    apps: Vec<AppPowerSample>,
    forecast: RuntimeForecast,
    timeframe: Timeframe,
    chart_mode: ChartMode,
    compare_apps: Vec<String>,
    selected_candle: Option<usize>,
    spike_threshold_w: f64,
    last_alert: Option<Instant>,
    last_tick: Instant,
}

impl VoltTickDesktop {
    fn new() -> Self {
        let mut provider = AutoBatteryProvider::new();
        let battery = provider
            .read_sample()
            .unwrap_or_else(|_| volttick_core::hardware::read_simulated_battery(0));
        let mut proc_tracker = ProcessPowerTracker::new();
        let (idle_watts, apps) = proc_tracker.sample(battery.watts);
        let mut predictor = RuntimePredictor::new();
        let forecast = predictor.update(&battery, &apps);
        let mut aggregator = OhlcAggregator::new(3600);
        aggregator.push(battery.clone(), &apps);

        Self {
            provider,
            proc_tracker,
            predictor,
            aggregator,
            battery,
            idle_watts,
            apps,
            forecast,
            timeframe: Timeframe::S15,
            chart_mode: ChartMode::System,
            compare_apps: Vec::new(),
            selected_candle: None,
            spike_threshold_w: 30.0,
            last_alert: None,
            last_tick: Instant::now(),
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        if let Ok(bat) = self.provider.read_sample() {
            let (idle, apps) = self.proc_tracker.sample(bat.watts);
            self.forecast = self.predictor.update(&bat, &apps);
            self.aggregator.push(bat.clone(), &apps);
            self.battery = bat;
            self.idle_watts = idle;
            self.apps = apps;

            // Update window title as live tray/status indicator
            let tte = format_duration_minutes(self.forecast.base_minutes);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                "VoltTick — {:.1}W • {:.0}% • {}",
                self.battery.watts, self.battery.soc_percent, tte
            )));

            // Trigger background spike alert if above threshold (rate-limited to 30s)
            if self.battery.watts >= self.spike_threshold_w
                && self
                    .last_alert
                    .map_or(true, |t| t.elapsed() >= Duration::from_secs(30))
            {
                self.last_alert = Some(Instant::now());
                let top = self
                    .apps
                    .first()
                    .map(|a| a.name.as_str())
                    .unwrap_or("system");
                let _ = std::process::Command::new("notify-send")
                    .arg("VoltTick Power Spike")
                    .arg(format!("{:.1}W draw (top: {top})", self.battery.watts))
                    .spawn();
            }
        }
    }
}

impl eframe::App for VoltTickDesktop {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.last_tick.elapsed() >= Duration::from_secs(1) {
            self.tick(ctx);
            self.last_tick = Instant::now();
        }
        ctx.request_repaint_after(Duration::from_millis(250));

        // Top ticker bar
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let ticker = match &self.chart_mode {
                    ChartMode::System => "BAT / PWR".to_string(),
                    ChartMode::App(name) => format!("{name} / PWR"),
                };
                ui.heading(
                    egui::RichText::new(format!("VOLTTICK  {ticker}"))
                        .strong()
                        .color(egui::Color32::from_rgb(0, 210, 255)),
                );
                ui.separator();

                let state_color = match self.battery.state {
                    PowerState::Charging => egui::Color32::from_rgb(38, 166, 154),
                    PowerState::Discharging => egui::Color32::from_rgb(239, 83, 80),
                    _ => egui::Color32::YELLOW,
                };
                ui.label(
                    egui::RichText::new(format!("{:.2} W", self.battery.watts))
                        .size(18.0)
                        .strong()
                        .color(state_color),
                );
                ui.separator();
                ui.label(format!(
                    "SoC: {:.1}% ({:.1}/{:.1} Wh) | {:.2} V | Src: {}",
                    self.battery.soc_percent,
                    self.battery.energy_remaining_wh,
                    self.battery.energy_full_wh,
                    self.battery.voltage_v,
                    self.battery.source
                ));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.chart_mode != ChartMode::System
                        && ui.button("Back to BAT/PWR").clicked()
                    {
                        self.chart_mode = ChartMode::System;
                    }
                    if self.selected_candle.is_some() && ui.button("Live").clicked() {
                        self.selected_candle = None;
                    }
                    for tf in Timeframe::ALL.iter().rev() {
                        if ui
                            .selectable_label(self.timeframe == *tf, tf.label())
                            .clicked()
                        {
                            self.timeframe = *tf;
                            self.selected_candle = None;
                        }
                    }
                });
            });
        });

        // Right panel: Runtime Forecast & What-If Simulator
        egui::SidePanel::right("forecast_panel")
            .default_width(290.0)
            .show(ctx, |ui| {
                ui.heading("Runtime Forecast");
                ui.separator();
                let mode_lbl = match self.forecast.state {
                    PowerState::Charging => "Time-to-Full (TTF)",
                    _ => "Time-to-Empty (TTE)",
                };
                ui.label(
                    egui::RichText::new(mode_lbl)
                        .strong()
                        .color(egui::Color32::GOLD),
                );
                ui.label(format!(
                    "Instantaneous: {}",
                    format_duration_minutes(self.forecast.instantaneous_minutes)
                ));
                ui.label(format!(
                    "EMA-5m:        {}",
                    format_duration_minutes(self.forecast.ema_5m_minutes)
                ));
                ui.label(format!(
                    "EMA-15m:       {}",
                    format_duration_minutes(self.forecast.ema_15m_minutes)
                ));

                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Confidence Bands")
                        .strong()
                        .color(egui::Color32::LIGHT_BLUE),
                );
                ui.colored_label(
                    egui::Color32::from_rgb(38, 166, 154),
                    format!(
                        "Bull (Best):  {}",
                        format_duration_minutes(self.forecast.bull_minutes)
                    ),
                );
                ui.colored_label(
                    egui::Color32::GOLD,
                    format!(
                        "Base (EMA):   {}",
                        format_duration_minutes(self.forecast.base_minutes)
                    ),
                );
                ui.colored_label(
                    egui::Color32::from_rgb(239, 83, 80),
                    format!(
                        "Bear (Worst): {}",
                        format_duration_minutes(self.forecast.bear_minutes)
                    ),
                );

                if let Some(wi) = &self.forecast.what_if {
                    ui.add_space(12.0);
                    ui.separator();
                    ui.label(
                        egui::RichText::new("What-If Simulator")
                            .strong()
                            .color(egui::Color32::from_rgb(200, 130, 255)),
                    );
                    ui.label(format!(
                        "Closing {} (-{:.1} W):",
                        wi.target_app, wi.saved_watts
                    ));
                    ui.label(format!(
                        "{} → {} (+{})",
                        format_duration_minutes(Some(wi.current_tte_minutes)),
                        format_duration_minutes(Some(wi.projected_tte_minutes)),
                        format_duration_minutes(Some(wi.gained_minutes)),
                    ));
                }
            });

        // Bottom panel: Process Power Order Book
        let candles = self.aggregator.candles(self.timeframe);
        egui::TopBottomPanel::bottom("order_book")
            .default_height(240.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(format!(
                        "Process Power Order Book (Idle Floor: {:.2} W)",
                        self.idle_watts
                    ));
                    if let Some(idx) = self.selected_candle {
                        if let Some(c) = candles.get(idx) {
                            ui.colored_label(
                                egui::Color32::YELLOW,
                                format!("[FROZEN @ {}]", c.start.format("%H:%M:%S")),
                            );
                        }
                    }
                });
                ui.separator();

                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("proc_grid")
                        .num_columns(7)
                        .striped(true)
                        .spacing([20.0, 4.0])
                        .show(ui, |ui| {
                            ui.strong("Cmp");
                            ui.strong("Application");
                            ui.strong("PID");
                            ui.strong("Watts");
                            ui.strong("Share %");
                            ui.strong("CPU %");
                            ui.strong("Mem (MB)");
                            ui.end_row();

                            for app in &self.apps {
                                let mut is_cmp = self.compare_apps.contains(&app.name);
                                if ui.checkbox(&mut is_cmp, "").changed() {
                                    if is_cmp && self.compare_apps.len() < 3 {
                                        self.compare_apps.push(app.name.clone());
                                    } else {
                                        self.compare_apps.retain(|x| x != &app.name);
                                    }
                                }
                                if ui.selectable_label(false, &app.name).clicked() {
                                    self.chart_mode = ChartMode::App(app.name.clone());
                                }
                                ui.label(app.pid.to_string());
                                ui.label(format!("{:.2} W", app.watts));
                                ui.label(format!("{:.1}%", app.share_percent));
                                ui.label(format!("{:.1}%", app.cpu_percent));
                                ui.label(format!("{:.0}", app.memory_mb));
                                ui.end_row();
                            }
                        });
                });
            });

        // Central panel: Line Chart (Current, Future & Per-Application)
        egui::CentralPanel::default().show(ctx, |ui| {
            draw_line_chart(
                ui,
                &candles,
                &self.forecast,
                &self.chart_mode,
                &self.compare_apps,
                &mut self.selected_candle,
            );
        });
    }
}

fn draw_line_chart(
    ui: &mut egui::Ui,
    candles: &[OhlcCandle],
    forecast: &RuntimeForecast,
    chart_mode: &ChartMode,
    compare_apps: &[String],
    selected_candle: &mut Option<usize>,
) {
    let available = ui.available_size();
    let (response, painter) = ui.allocate_painter(available, egui::Sense::click_and_drag());
    let rect = response.rect;

    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(18, 22, 28));

    if candles.is_empty() {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Collecting 1s BMS samples...",
            egui::FontId::proportional(16.0),
            egui::Color32::GRAY,
        );
        return;
    }

    let visible_count = candles.len().min(60);
    let start_idx = candles.len().saturating_sub(visible_count);
    let slice = &candles[start_idx..];

    let future_pts = forecast.trajectory.len().min(10);
    let total_slots = (visible_count + future_pts).max(2);

    let mut min_w = slice
        .iter()
        .map(|c| c.close_w)
        .fold(f64::INFINITY, f64::min)
        .max(0.0);
    let mut max_w = slice
        .iter()
        .map(|c| c.close_w)
        .fold(0.0_f64, f64::max)
        .max(min_w + 1.0);
    if let ChartMode::App(app_name) = chart_mode {
        let app_max = slice
            .iter()
            .filter_map(|c| c.app_watts.get(app_name).copied())
            .fold(0.0_f64, f64::max);
        max_w = max_w.max(app_max);
        min_w = 0.0;
    }

    let pad = (max_w - min_w) * 0.15;
    let y_min = (min_w - pad).max(0.0);
    let y_max = max_w + pad;

    let chart_rect = rect.shrink2(egui::vec2(54.0, 32.0));
    let step_x = chart_rect.width() / (total_slots - 1) as f32;

    let to_y = |w: f64| -> f32 {
        let norm = ((w - y_min) / (y_max - y_min)) as f32;
        chart_rect.bottom() - norm * chart_rect.height()
    };

    // Horizontal grid lines + Left Watts Axis + Right SoC % Axis
    for g in 0..=4 {
        let frac = g as f32 / 4.0;
        let gy = chart_rect.bottom() - frac * chart_rect.height();
        painter.line_segment(
            [
                egui::pos2(chart_rect.left(), gy),
                egui::pos2(chart_rect.right(), gy),
            ],
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(32, 38, 48)),
        );
        let label_w = y_min + (y_max - y_min) * frac as f64;
        painter.text(
            egui::pos2(chart_rect.left() - 6.0, gy),
            egui::Align2::RIGHT_CENTER,
            format!("{label_w:.1}W"),
            egui::FontId::monospace(10.0),
            egui::Color32::GRAY,
        );
        let soc_pct = (frac * 100.0).round() as u32;
        painter.text(
            egui::pos2(chart_rect.right() + 6.0, gy),
            egui::Align2::LEFT_CENTER,
            format!("{soc_pct}%"),
            egui::FontId::monospace(10.0),
            egui::Color32::GOLD,
        );
    }

    // 1. Current System Power Line (BAT / PWR)
    let sys_points: Vec<egui::Pos2> = slice
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let x = chart_rect.left() + i as f32 * step_x;
            egui::pos2(x, to_y(c.close_w))
        })
        .collect();

    if sys_points.len() >= 2 {
        painter.add(egui::Shape::line(
            sys_points.clone(),
            egui::Stroke::new(2.2_f32, egui::Color32::from_rgb(0, 210, 255)),
        ));
    }

    // 2. Per-Application & Compare Mode Lines
    let cmp_colors = [
        egui::Color32::from_rgb(255, 167, 38),  // Orange
        egui::Color32::from_rgb(206, 147, 216), // Magenta
        egui::Color32::from_rgb(156, 204, 101), // Lime
    ];
    let mut plotted_apps: Vec<&str> = Vec::new();
    if let ChartMode::App(app_name) = chart_mode {
        plotted_apps.push(app_name.as_str());
    }
    for name in compare_apps {
        if !plotted_apps.contains(&name.as_str()) {
            plotted_apps.push(name.as_str());
        }
    }
    for (idx, app_name) in plotted_apps.iter().take(3).enumerate() {
        let app_points: Vec<egui::Pos2> = slice
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let x = chart_rect.left() + i as f32 * step_x;
                let w = c.app_watts.get(*app_name).copied().unwrap_or(0.0);
                egui::pos2(x, to_y(w))
            })
            .collect();
        if app_points.len() >= 2 {
            painter.add(egui::Shape::line(
                app_points,
                egui::Stroke::new(2.0_f32, cmp_colors[idx % cmp_colors.len()]),
            ));
        }
    }

    // 3. Future Battery Depletion / Charge Line (SoC % -> 0% or 100%, dashed gold)
    if future_pts > 1 {
        let to_soc_y = |soc: f64| -> f32 {
            let norm = (soc.clamp(0.0, 100.0) / 100.0) as f32;
            chart_rect.bottom() - norm * chart_rect.height()
        };

        let mut prev = egui::pos2(
            chart_rect.left() + (visible_count - 1) as f32 * step_x,
            to_soc_y(forecast.trajectory[0].1),
        );
        for (step, &(_mins, soc)) in forecast.trajectory.iter().enumerate().skip(1) {
            let x = chart_rect.left() + (visible_count - 1 + step) as f32 * step_x;
            let y = to_soc_y(soc);
            let next = egui::pos2(x, y);
            if step % 2 == 1 {
                painter.line_segment(
                    [prev, next],
                    egui::Stroke::new(2.0_f32, egui::Color32::GOLD),
                );
            }
            prev = next;
        }

        // Label at the end of the future trajectory showing how long the battery lasts
        let tte_label = format_duration_minutes(forecast.base_minutes);
        let end_lbl = match forecast.state {
            PowerState::Charging => format!("100% in {tte_label}"),
            _ => format!("0% in {tte_label}"),
        };
        painter.text(
            egui::pos2(prev.x - 4.0, (prev.y - 12.0).max(chart_rect.top() + 4.0)),
            egui::Align2::RIGHT_BOTTOM,
            end_lbl,
            egui::FontId::monospace(11.0),
            egui::Color32::GOLD,
        );
    }

    // Interactive Hover Crosshair & Tooltip
    if let Some(pos) = response.hover_pos() {
        if chart_rect.contains(pos) {
            painter.line_segment(
                [
                    egui::pos2(pos.x, chart_rect.top()),
                    egui::pos2(pos.x, chart_rect.bottom()),
                ],
                egui::Stroke::new(
                    1.0_f32,
                    egui::Color32::from_rgba_unmultiplied(200, 200, 200, 90),
                ),
            );
            let idx = ((pos.x - chart_rect.left()) / step_x).round() as usize;
            if let Some(c) = slice.get(idx) {
                let top_app = c
                    .app_watts
                    .iter()
                    .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|(n, w)| format!("{n}: {w:.1}W"))
                    .unwrap_or_else(|| "idle".to_string());
                let tip = format!(
                    "{}\n{:.2}W | {:.1}%\nTop: {top_app}",
                    c.start.format("%H:%M:%S"),
                    c.close_w,
                    c.soc_percent
                );
                painter.text(
                    egui::pos2(
                        (pos.x + 10.0).min(chart_rect.right() - 130.0),
                        chart_rect.top() + 24.0,
                    ),
                    egui::Align2::LEFT_TOP,
                    tip,
                    egui::FontId::monospace(10.5),
                    egui::Color32::WHITE,
                );
            }
        }
    }

    // Click to inspect historical point
    if response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let idx = ((pos.x - chart_rect.left()) / step_x).round() as usize;
            if idx < slice.len() {
                *selected_candle = Some(start_idx + idx);
            }
        }
    }

    // Legend & HUD
    let hud_candle = selected_candle
        .and_then(|idx| candles.get(idx))
        .or_else(|| candles.last());
    if let Some(c) = hud_candle {
        let app_info = if let ChartMode::App(name) = chart_mode {
            let aw = c.app_watts.get(name).copied().unwrap_or(0.0);
            format!("   |   {name}: {aw:.2}W")
        } else {
            String::new()
        };
        let hud = format!(
            "Current: {:.2}W   |   SoC: {:.1}%   |   Vol: {:.2} mWh{app_info}   |   [Cyan: System | Gold: Future | Orange: App]",
            c.close_w, c.soc_percent, c.volume_mwh
        );
        painter.text(
            egui::pos2(rect.left() + 12.0, rect.top() + 8.0),
            egui::Align2::LEFT_TOP,
            hud,
            egui::FontId::monospace(11.5),
            egui::Color32::LIGHT_GRAY,
        );
    }
}
