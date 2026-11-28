use anyhow::Result;
use clap::Parser;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Bar, BarChart, BarGroup, Block, Borders, Cell, Paragraph, Row, Table, TableState},
    Frame, Terminal,
};
use std::{
    io,
    time::{Duration, Instant},
};
use volttick_core::{
    hardware::{AutoBatteryProvider, BatteryProvider},
    ohlc::OhlcAggregator,
    predictor::{format_duration_minutes, RuntimePredictor},
    process::ProcessPowerTracker,
    AppPowerSample, BatterySample, OhlcCandle, PowerState, RuntimeForecast, Timeframe,
};

#[derive(Parser, Debug)]
#[command(
    name = "volttick",
    about = "VoltTick — Battery & Power Trading Terminal"
)]
struct Cli {
    /// Initial timeframe (15s, 1m, 5m, 15m, 1h)
    #[arg(short, long, default_value = "15s")]
    timeframe: String,
}

#[derive(PartialEq, Eq)]
enum ChartMode {
    System,
    App(String),
}

struct AppState {
    battery: BatterySample,
    idle_watts: f64,
    apps: Vec<AppPowerSample>,
    forecast: RuntimeForecast,
    timeframe: Timeframe,
    chart_mode: ChartMode,
    compare_apps: Vec<String>,
    selected_candle: Option<usize>,
    table_state: TableState,
    aggregator: OhlcAggregator,
    predictor: RuntimePredictor,
    proc_tracker: ProcessPowerTracker,
    provider: AutoBatteryProvider,
}

impl AppState {
    fn new(timeframe: Timeframe) -> Self {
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

        let mut table_state = TableState::default();
        if !apps.is_empty() {
            table_state.select(Some(0));
        }

        Self {
            battery,
            idle_watts,
            apps,
            forecast,
            timeframe,
            chart_mode: ChartMode::System,
            compare_apps: Vec::new(),
            selected_candle: None,
            table_state,
            aggregator,
            predictor,
            proc_tracker,
            provider,
        }
    }

    fn tick(&mut self) {
        if let Ok(bat) = self.provider.read_sample() {
            let (idle, apps) = self.proc_tracker.sample(bat.watts);
            self.forecast = self.predictor.update(&bat, &apps);
            self.aggregator.push(bat.clone(), &apps);
            self.battery = bat;
            self.idle_watts = idle;
            self.apps = apps;
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let tf = match cli.timeframe.as_str() {
        "1m" => Timeframe::M1,
        "5m" => Timeframe::M5,
        "15m" => Timeframe::M15,
        "1h" => Timeframe::H1,
        _ => Timeframe::S15,
    };

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = AppState::new(tf);
    let mut last_tick = Instant::now();

    let res = loop {
        terminal.draw(|f| draw_ui(f, &mut app))?;

        let timeout = Duration::from_millis(200);
        if event::poll(timeout)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    match key.code {
                        KeyCode::Char('q') => break Ok(()),
                        KeyCode::Char('1') => app.timeframe = Timeframe::S15,
                        KeyCode::Char('2') => app.timeframe = Timeframe::M1,
                        KeyCode::Char('3') => app.timeframe = Timeframe::M5,
                        KeyCode::Char('4') => app.timeframe = Timeframe::M15,
                        KeyCode::Char('5') => app.timeframe = Timeframe::H1,
                        KeyCode::Down | KeyCode::Char('j') => {
                            let len = app.apps.len();
                            if len > 0 {
                                let i = app.table_state.selected().map_or(0, |i| (i + 1) % len);
                                app.table_state.select(Some(i));
                            }
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            let len = app.apps.len();
                            if len > 0 {
                                let i = app.table_state.selected().map_or(0, |i| {
                                    if i == 0 {
                                        len - 1
                                    } else {
                                        i - 1
                                    }
                                });
                                app.table_state.select(Some(i));
                            }
                        }
                        KeyCode::Enter => {
                            if let Some(idx) = app.table_state.selected() {
                                if let Some(selected_app) = app.apps.get(idx) {
                                    app.chart_mode = ChartMode::App(selected_app.name.clone());
                                }
                            }
                        }
                        KeyCode::Char('c') => {
                            if let Some(idx) = app.table_state.selected() {
                                if let Some(selected_app) = app.apps.get(idx) {
                                    let name = selected_app.name.clone();
                                    if let Some(pos) =
                                        app.compare_apps.iter().position(|x| x == &name)
                                    {
                                        app.compare_apps.remove(pos);
                                    } else if app.compare_apps.len() < 3 {
                                        app.compare_apps.push(name);
                                    }
                                }
                            }
                        }
                        KeyCode::Left => {
                            let count = app.aggregator.candles(app.timeframe).len();
                            if count > 0 {
                                app.selected_candle = Some(match app.selected_candle {
                                    Some(i) => i.saturating_sub(1),
                                    None => count.saturating_sub(1),
                                });
                            }
                        }
                        KeyCode::Right => {
                            let count = app.aggregator.candles(app.timeframe).len();
                            if let Some(i) = app.selected_candle {
                                if i + 1 < count {
                                    app.selected_candle = Some(i + 1);
                                } else {
                                    app.selected_candle = None;
                                }
                            }
                        }
                        KeyCode::Esc | KeyCode::Char('l') => {
                            app.chart_mode = ChartMode::System;
                            app.selected_candle = None;
                        }
                        _ => {}
                    }
                }
            }
        }

        if last_tick.elapsed() >= Duration::from_secs(1) {
            app.tick();
            last_tick = Instant::now();
        }
    };

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    res
}

fn draw_ui(f: &mut Frame, app: &mut AppState) {
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(14),
            Constraint::Length(11),
            Constraint::Length(1),
        ])
        .split(f.area());

    draw_header(f, app, root[0]);

    let mid = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(70), Constraint::Percentage(30)])
        .split(root[1]);

    let candles = app.aggregator.candles(app.timeframe);
    draw_chart_panel(f, app, &candles, mid[0]);
    draw_forecast_panel(f, app, mid[1]);
    draw_order_book(f, app, &candles, root[2]);

    let help = Paragraph::new(
        " [1-5] Timeframe  [←/→] Inspect Candle  [Enter] APP/PWR  [c] Compare  [Esc/l] Live  [q] Quit ",
    )
    .style(Style::default().fg(Color::DarkGray));
    f.render_widget(help, root[3]);
}

fn draw_header(f: &mut Frame, app: &AppState, area: Rect) {
    let state_color = match app.battery.state {
        PowerState::Charging => Color::Green,
        PowerState::Discharging => Color::Red,
        _ => Color::Yellow,
    };
    let state_label = match app.battery.state {
        PowerState::Charging => "CHARGING (+)",
        PowerState::Discharging => "DISCHARGING (-)",
        PowerState::Full => "FULL",
        PowerState::Unknown => "UNKNOWN",
    };
    let ticker = match &app.chart_mode {
        ChartMode::System => "BAT / PWR".to_string(),
        ChartMode::App(name) => format!("{name} / PWR"),
    };

    let line = Line::from(vec![
        Span::styled(
            format!(" VOLTTICK  {ticker} "),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" | "),
        Span::styled(
            format!("{:.2} W", app.battery.watts),
            Style::default()
                .fg(state_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            " | SoC: {:.1}% ({:.1}/{:.1} Wh) | {:.2}V | ",
            app.battery.soc_percent,
            app.battery.energy_remaining_wh,
            app.battery.energy_full_wh,
            app.battery.voltage_v
        )),
        Span::styled(state_label, Style::default().fg(state_color)),
        Span::raw(format!(
            " | TF: {} | Src: {}",
            app.timeframe.label(),
            app.battery.source
        )),
    ]);

    let header = Paragraph::new(line).block(Block::default().borders(Borders::ALL));
    f.render_widget(header, area);
}

fn draw_chart_panel(f: &mut Frame, app: &AppState, candles: &[OhlcCandle], area: Rect) {
    let title = match &app.chart_mode {
        ChartMode::System => format!(
            " BAT / PWR ({}) — OHLC Watts & Volume ",
            app.timeframe.label()
        ),
        ChartMode::App(name) => {
            format!(" {name} / PWR ({}) — Per-App Watts ", app.timeframe.label())
        }
    };

    let hud_text = if let Some(idx) = app.selected_candle {
        if let Some(c) = candles.get(idx) {
            format!(
                " [FROZEN {}] O:{:.2}W H:{:.2}W L:{:.2}W C:{:.2}W | SoC:{:.1}% | Vol:{:.2}mWh ",
                c.start.format("%H:%M:%S"),
                c.open_w,
                c.high_w,
                c.low_w,
                c.close_w,
                c.soc_percent,
                c.volume_mwh
            )
        } else {
            " LIVE ".to_string()
        }
    } else if let Some(c) = candles.last() {
        format!(
            " [LIVE] O:{:.2}W H:{:.2}W L:{:.2}W C:{:.2}W | SoC:{:.1}% | Vol:{:.2}mWh ",
            c.open_w, c.high_w, c.low_w, c.close_w, c.soc_percent, c.volume_mwh
        )
    } else {
        " Waiting for samples... ".to_string()
    };

    let bars: Vec<Bar> = match &app.chart_mode {
        ChartMode::System => candles
            .iter()
            .rev()
            .take(24)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|c| {
                let color = match c.state {
                    PowerState::Charging => Color::Green,
                    _ => Color::Red,
                };
                Bar::default()
                    .value((c.close_w * 10.0).round() as u64)
                    .label(Line::from(c.start.format("%M:%S").to_string()))
                    .style(Style::default().fg(color))
            })
            .collect(),
        ChartMode::App(name) => app
            .aggregator
            .app_candles(name, app.timeframe)
            .iter()
            .rev()
            .take(24)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|c| {
                Bar::default()
                    .value((c.close_w * 10.0).round() as u64)
                    .label(Line::from(c.start.format("%M:%S").to_string()))
                    .style(Style::default().fg(Color::Cyan))
            })
            .collect(),
    };

    let chart = BarChart::default()
        .block(
            Block::default()
                .title(title)
                .title_bottom(hud_text)
                .borders(Borders::ALL),
        )
        .data(BarGroup::default().bars(&bars))
        .bar_width(5)
        .bar_gap(1);

    f.render_widget(chart, area);
}

fn draw_forecast_panel(f: &mut Frame, app: &AppState, area: Rect) {
    let fc = &app.forecast;
    let mode_lbl = match fc.state {
        PowerState::Charging => "Time-to-Full (TTF)",
        _ => "Time-to-Empty (TTE)",
    };

    let mut lines = vec![
        Line::from(Span::styled(
            format!(" {mode_lbl}"),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            " Instant : {}",
            format_duration_minutes(fc.instantaneous_minutes)
        )),
        Line::from(format!(
            " EMA-5m  : {}",
            format_duration_minutes(fc.ema_5m_minutes)
        )),
        Line::from(format!(
            " EMA-15m : {}",
            format_duration_minutes(fc.ema_15m_minutes)
        )),
        Line::from(""),
        Line::from(Span::styled(
            " Confidence Bands",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled(" Bull : ", Style::default().fg(Color::Green)),
            Span::raw(format_duration_minutes(fc.bull_minutes)),
        ]),
        Line::from(vec![
            Span::styled(" Base : ", Style::default().fg(Color::Yellow)),
            Span::raw(format_duration_minutes(fc.base_minutes)),
        ]),
        Line::from(vec![
            Span::styled(" Bear : ", Style::default().fg(Color::Red)),
            Span::raw(format_duration_minutes(fc.bear_minutes)),
        ]),
        Line::from(""),
    ];

    if let Some(wi) = &fc.what_if {
        lines.push(Line::from(Span::styled(
            " What-If Simulator",
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(format!(
            " Close {} (-{:.1}W):",
            wi.target_app, wi.saved_watts
        )));
        lines.push(Line::from(format!(
            " {} -> {} (+{})",
            format_duration_minutes(Some(wi.current_tte_minutes)),
            format_duration_minutes(Some(wi.projected_tte_minutes)),
            format_duration_minutes(Some(wi.gained_minutes)),
        )));
    }

    let panel = Paragraph::new(lines).block(
        Block::default()
            .title(" Runtime Forecast ")
            .borders(Borders::ALL),
    );
    f.render_widget(panel, area);
}

fn draw_order_book(f: &mut Frame, app: &mut AppState, candles: &[OhlcCandle], area: Rect) {
    let header = Row::new(vec![
        "Application",
        "PID",
        "Watts",
        "Share %",
        "CPU %",
        "Mem (MB)",
    ])
    .style(
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    );

    let rows: Vec<Row> = if let Some(idx) = app.selected_candle {
        if let Some(c) = candles.get(idx) {
            let mut items: Vec<_> = c.app_watts.iter().collect();
            items.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
            items
                .into_iter()
                .map(|(name, w)| {
                    let share = if c.close_w > 0.0 {
                        (w / c.close_w) * 100.0
                    } else {
                        0.0
                    };
                    Row::new(vec![
                        Cell::from(name.clone()),
                        Cell::from("-"),
                        Cell::from(format!("{w:.2} W")),
                        Cell::from(format!("{share:.1}%")),
                        Cell::from("-"),
                        Cell::from("-"),
                    ])
                })
                .collect()
        } else {
            Vec::new()
        }
    } else {
        app.apps
            .iter()
            .map(|a| {
                let tag = if app.compare_apps.contains(&a.name) {
                    format!("* {}", a.name)
                } else {
                    a.name.clone()
                };
                Row::new(vec![
                    Cell::from(tag),
                    Cell::from(a.pid.to_string()),
                    Cell::from(format!("{:.2} W", a.watts)),
                    Cell::from(format!("{:.1}%", a.share_percent)),
                    Cell::from(format!("{:.1}%", a.cpu_percent)),
                    Cell::from(format!("{:.0}", a.memory_mb)),
                ])
            })
            .collect()
    };

    let title = format!(
        " Process Power Order Book (Idle Floor: {:.2} W) ",
        app.idle_watts
    );

    let table = Table::new(
        rows,
        [
            Constraint::Percentage(30),
            Constraint::Percentage(10),
            Constraint::Percentage(15),
            Constraint::Percentage(15),
            Constraint::Percentage(15),
            Constraint::Percentage(15),
        ],
    )
    .header(header)
    .block(Block::default().title(title).borders(Borders::ALL))
    .row_highlight_style(Style::default().bg(Color::DarkGray));

    f.render_stateful_widget(table, area, &mut app.table_state);
}
