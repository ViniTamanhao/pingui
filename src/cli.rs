use std::path::PathBuf;

use anyhow::Result;
use clap::{Arg, ArgAction, Command, value_parser};

use crate::config::{self, Config};

pub fn run() -> Result<Option<Config>> {
    let args = Command::new("pingui")
        .about("Animated focus overlay for Niri")
        .version(env!("CARGO_PKG_VERSION"))
        .arg(
            Arg::new("config")
                .long("config")
                .value_name("PATH")
                .value_parser(value_parser!(PathBuf))
                .help("Use this configuration file"),
        )
        .arg(
            Arg::new("init-config")
                .long("init-config")
                .action(ArgAction::SetTrue)
                .conflicts_with("validate-config")
                .help("Write a commented default configuration"),
        )
        .arg(
            Arg::new("validate-config")
                .long("validate-config")
                .action(ArgAction::SetTrue)
                .help("Validate configuration and exit"),
        )
        .get_matches();
    let explicit = args.get_one::<PathBuf>("config");
    let path = match explicit {
        Some(path) => path.clone(),
        None => config::path()?,
    };
    if args.get_flag("init-config") {
        config::init(&path)?;
        println!("Created {}", path.display());
        return Ok(None);
    }
    let config = config::load(&path, explicit.is_some())?;
    if args.get_flag("validate-config") {
        println!("Configuration is valid");
        return Ok(None);
    }
    Ok(Some(config))
}
