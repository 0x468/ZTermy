#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

// The official GPUI test macro expands to absolute paths under `::gpui`.
#[cfg(test)]
extern crate gpui_kit as gpui;

mod app;

use std::{env, process::ExitCode};

const NAME: &str = env!("CARGO_PKG_NAME");
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, None) => app::run(),
        (Some(flag), None) if flag == "--version" || flag == "-V" => {
            println!("{NAME} {VERSION}");
            ExitCode::SUCCESS
        }
        (Some(flag), None) if flag == "--help" || flag == "-h" => {
            println!(
                "Usage: {NAME} [--help | --version]\n\nLaunch without arguments to open the window."
            );
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("Unsupported arguments. Run {NAME} --help for usage.");
            ExitCode::from(2)
        }
    }
}
