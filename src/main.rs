mod asar;
mod cli;
mod json;
mod options;
mod patcher;
mod pipeline;
mod platform;
mod tui;
mod updater;

use std::env;
use std::io::{self, BufRead, Write};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn pause_if_double_clicked(no_args: bool) {
    if no_args && platform::should_pause_on_exit() {
        print!("\nPress Enter to exit...");
        let _ = io::stdout().flush();
        let mut line = String::new();
        let _ = io::stdin().lock().read_line(&mut line);
    }
}

fn main() {
    updater::cleanup_old_binary();
    let args: Vec<String> = env::args().collect();
    let want_tui = args
        .iter()
        .skip(1)
        .any(|a| matches!(a.as_str(), "--tui" | "-tui" | "--gui" | "-gui"))
        || (args.len() == 1 && tui::available());
    if want_tui {
        if let Err(e) = tui::run() {
            eprintln!("[ERR] {e}");
            std::process::exit(1);
        }
        return;
    }
    let no_args = args.len() == 1;
    let code = match cli::run(&args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("[ERR] {e}");
            1
        }
    };
    pause_if_double_clicked(no_args);
    if code != 0 {
        std::process::exit(code);
    }
}
