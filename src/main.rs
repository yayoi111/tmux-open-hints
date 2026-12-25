mod action;
mod agent_links;
mod config;
mod editor;
mod link_protocol;
mod platform;
mod render;
mod scan;
mod selection;
mod target;
mod tmux;
mod tracking;
mod view;

use render::Mode;
use std::env;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn report(tty: &str, result: Result<()>) {
    if let Err(error) = result {
        tmux::tell(tty, &error.to_string());
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["--version"] => println!("tmux-open-hints {}", env!("CARGO_PKG_VERSION")),
        ["show", tty, pane, width, height] => {
            report(tty, tmux::open_popup(tty, pane, width, height));
        }
        ["popup", tty, pane] => report(tty, render::popup(tty, pane)),
        [command @ ("start" | "auto" | "native" | "test-ui"), pid, tty, pane] => {
            let mode = match *command {
                "native" => Some(Mode::Native),
                "auto" => Some(Mode::Auto),
                "test-ui" => Some(Mode::Test),
                _ => None,
            };
            if let Err(error) = render::start(pid, tty, pane, mode) {
                tmux::reset(tty);
                tmux::tell(tty, &error.to_string());
                if mode == Some(Mode::Test) {
                    eprintln!("tmux-open-hints: {error}");
                }
            }
        }
        ["key", pid, tty, key] => render::key(pid, tty, key)?,
        ["check", tty, pane] => render::check(tty, pane)?,
        _ => return Err("usage: tmux-open-hints start <client-pid> <client-tty> <pane-id>".into()),
    }
    Ok(())
}
