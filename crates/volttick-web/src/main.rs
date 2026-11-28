//! `volttick-web` — WebAssembly (WASM) live remote dashboard using Dioxus.

use dioxus::prelude::*;

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    rsx! {
        div { class: "volttick-dashboard",
            h1 { "VoltTick Live Remote Dashboard (BAT / PWR)" }
            p { "Connects to volttick-core WebSocket sync (ws://127.0.0.1:9876) for real-time OHLC candles & process order book." }
        }
    }
}
