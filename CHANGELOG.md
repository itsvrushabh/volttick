# Changelog

All notable changes to **VoltTick** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Initial 100% Rust monorepo workspace (`volttick-core`, `volttick-tui`, `volttick-desktop`, `volttick-web`, `volttick-mobile`).
- `volttick-core`: Layered hardware BMS telemetry (Linux `/sys/class/power_supply/` & Intel RAPL, macOS IOKit, Windows Win32 `IOCTL_BATTERY_QUERY_INFORMATION`, `starship-battery` fallback, and simulated demo mode).
- `volttick-core`: Per-application power attribution model (`Sum(W_app) + W_idle == W_total`), OHLC candlestick aggregator (`15s`, `1m`, `5m`, `15m`, `1h`), and runtime prediction engine (Instantaneous, EMA-5m, EMA-15m, Bull/Base/Bear bands, What-If simulator).
- `volttick-tui`: Financial trading terminal UI with `BAT / PWR` candlestick chart, `APP / PWR` per-app view & compare mode, process order book, and live TTE/TTF forecast panel.
- `volttick-desktop`, `volttick-web`, `volttick-mobile`: Crate scaffolds and UI entrypoints.
- GitHub Actions CI/CD workflows, issue templates, and PR template.
