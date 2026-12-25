#![windows_subsystem = "windows"]

use ruststone::{about, app, edit, prefs, saver, scroll};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let code = match args.first().map(String::as_str) {
        Some("--save") => saver::child(rest),
        Some("--open") => rest.first().map_or(1, |t| saver::open(t)),
        Some("--edit") => edit::child(rest),
        Some("--scroll") => scroll::child(rest),
        Some("--settings") => prefs::child(),
        Some("--about") => about::child(),
        first => i32::from(app::run(first.and_then(app::Action::from_flag)).is_err()),
    };
    std::process::exit(code);
}
