//! `oxel-demo`: walk a small lamplit gallery on the Oxel engine, or, with
//! `--island` anywhere on the command line, a generated island.

use std::ffi::OsString;
use std::process::ExitCode;

use oxel_demo::client;

fn main() -> ExitCode {
    let mut args: Vec<OsString> = std::env::args_os().collect();
    let all = args.len();
    args.retain(|a| a != "--island");
    if args.len() < all {
        oxel_app::run_with::<oxel_demo::island::Island>(&client::island(), args)
    } else {
        oxel_app::run_with::<oxel_demo::Demo>(&client::gallery(), args)
    }
}
