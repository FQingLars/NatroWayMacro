mod ahk;
mod assets;
mod bugs;
mod capture;
mod config;
mod engine;
mod field_defaults;
mod gui;
mod image;
mod input;
mod scripts;
mod walk;
use anyhow::{bail, Context, Result};
use config::Config;
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let cmd = args.next();
    let base = std::env::var_os("NATRO_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(config::resolve_base_dir);
    match cmd.as_deref() {
        Some("--check-capture") => return engine::check_capture(&base),
        Some("--check-portals") => return capture::check_portals(),
        Some("--convert") => {
            let path = args.next().context("--convert FILE.ahk")?;
            print!(
                "{}",
                ahk::Program::from_ahk(&std::fs::read_to_string(path)?)?.json()?
            );
            return Ok(());
        }
        Some("--check") => {
            let assets = assets::Assets::load(&config::resolve_base_dir())?;
            anyhow::ensure!(
                assets.contains("toppollen")
                    && assets.contains("redcannon")
                    && assets.contains("colhey")
                    && assets.contains("shiftlock")
                    && assets.contains("hiveballoon")
                    && assets.contains("makehoney"),
                "missing HUD template"
            );
            println!(
                "{} scripts, {} simulations OK",
                scripts::SCRIPTS.len(),
                scripts::verify()?
            );
            return Ok(());
        }
        Some("--start" | "--pause" | "--stop") => return gui::send(&cmd.unwrap()[2..]),
        Some("--help" | "-h") => {
            println!("natro-waymacro [--check | --check-portals | --check-capture | --convert FILE.ahk | --migrate PATH | --start | --pause | --stop]");
            return Ok(());
        }
        None | Some("--migrate") => (),
        _ => bail!("Unknown argument; see --help"),
    }
    let mut cfg = Config::load(config::default_config_path(&base))?;
    cfg.ensure_defaults();
    if cmd.is_some() {
        let src = args
            .next()
            .context("--migrate requires a directory or INI path")?;
        let (changed, copied) = config::migrate_settings(std::path::Path::new(&src), &mut cfg)?;
        cfg.write()?;
        println!(
            "{}: {changed} keys changed, {copied} files copied",
            cfg.path.display()
        );
        return Ok(());
    }
    gui::open(cfg)
}
