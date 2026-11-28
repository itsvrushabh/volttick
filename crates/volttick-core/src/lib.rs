//! `volttick-core` — Hardware BMS telemetry, per-application power attribution,
//! OHLC candlestick aggregation, runtime prediction engine, and WebSocket sync.

pub mod hardware;
pub mod ohlc;
pub mod predictor;
pub mod process;
pub mod sync;
pub mod types;

pub use types::*;
