//! `volttick-mobile` — Android & iOS native app using Dioxus Mobile.

use dioxus::prelude::*;

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    rsx! {
        div { class: "volttick-mobile",
            h1 { "VoltTick Mobile (BAT / PWR)" }
            p { "Real-time battery trading monitor & runtime forecast." }
        }
    }
}
