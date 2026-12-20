#![no_std]
#![no_main]
#![forbid(unsafe_code)]
#![allow(non_snake_case)]
#![windows_subsystem = "console"]

extern crate alloc;

mod cli;
mod cmd_dict;
mod cmd_inspect;
mod cmd_pack;
mod cmd_unpack;
mod format;

use alloc::format;
use dotrs::System::Console;

use crate::cli::{ArcError, Command, help_text, parse_cli, version_text};

fn dispatch(cmd: Command) -> Result<(), ArcError> {
    match cmd {
        Command::Help => {
            Console::write(help_text());
            Ok(())
        }
        Command::Version => {
            Console::write_line(version_text());
            Ok(())
        }
        Command::Pack(opts) => cmd_pack::run(opts),
        Command::Unpack(opts) => cmd_unpack::run(opts),
        Command::List(opts) => cmd_inspect::run_list(opts),
        Command::Verify(opts) => cmd_inspect::run_verify(opts),
        Command::DictTrain(opts) => cmd_dict::run(opts),
    }
}

fn app_main() -> i32 {
    let cmd = match parse_cli() {
        Ok(c) => c,
        Err(err) => {
            Console::write_error_line(&format!("エラー: {}", err.message()));
            return err.exit_code();
        }
    };
    match dispatch(cmd) {
        Ok(()) => 0,
        Err(err) => {
            Console::write_error_line(&format!("エラー: {}", err.message()));
            err.exit_code()
        }
    }
}

dotrs::entry!(app_main);
