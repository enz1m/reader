//! Launch the Reader library application.

#![deny(unconditional_recursion)]

fn main() -> iced::Result {
    enzui_iced_core::crash_report::CrashReporter::for_app(
        "enzim-reader",
        env!("CARGO_PKG_VERSION"),
    );
    enzim_reader::run()
}
