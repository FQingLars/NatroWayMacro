use crate::{
    ahk::{Host, Interpreter, Value},
    config::{Config, FieldConfig},
};
use anyhow::{bail, ensure, Context, Result};
include!(concat!(env!("OUT_DIR"), "/scripts.rs"));

pub fn interpreter(cfg: &Config, f: &FieldConfig) -> Interpreter {
    let mut vm = Interpreter::new();
    for (k, v) in [
        ("FwdKey", "sc011"),
        ("BackKey", "sc01f"),
        ("LeftKey", "sc01e"),
        ("RightKey", "sc020"),
        ("RotLeft", "sc033"),
        ("RotRight", "sc034"),
        ("RotUp", "sc149"),
        ("RotDown", "sc151"),
        ("ZoomIn", "sc017"),
        ("ZoomOut", "sc018"),
        ("SC_E", "sc012"),
        ("SC_R", "sc013"),
        ("SC_L", "sc026"),
        ("SC_Esc", "sc001"),
        ("SC_Enter", "sc01c"),
        ("SC_LShift", "sc02a"),
        ("SC_Space", "sc039"),
        ("SC_1", "sc002"),
        ("SC_Slash", "sc035"),
    ] {
        vm.set_str(k, v);
    }
    for (a, b, forward, back, invert) in [
        ("TCFBKey", "AFCFBKey", "sc011", "sc01f", f.invert_fb),
        ("TCLRKey", "AFCLRKey", "sc01e", "sc020", f.invert_lr),
    ] {
        vm.set_str(a, if invert { back } else { forward });
        vm.set_str(b, if invert { forward } else { back });
    }
    for (k, d) in [("HiveSlot", 6.), ("HiveBees", 50.), ("KeyDelay", 20.)] {
        vm.set_num(k, cfg.get_f64("Settings", k, d));
    }
    vm.set_str("MoveMethod", cfg.get_or("Settings", "MoveMethod", "Cannon"));
    vm.set_str("FieldName", &f.name);
    for (name, values) in crate::config::GATHER_SLOT_DEFAULTS {
        let key = crate::config::gather_key(name, f.slot);
        let value = cfg.get("Gather", &key).unwrap_or(values[f.slot - 1]);
        let var = key.trim_end_matches(char::is_numeric);
        if let Ok(n) = value.parse::<f64>() {
            vm.set_num(var, n);
        } else {
            vm.set_str(var, value);
        }
    }
    vm.set_num("reps", f.pattern_reps as f64);
    vm.set_num(
        "size",
        match f.pattern_size.as_str() {
            "XS" => 0.25,
            "S" => 0.5,
            "L" => 1.5,
            "XL" => 2.,
            _ => 1.,
        },
    );
    let loc = f.sprinkler_loc.to_ascii_lowercase();
    let corner = f.rotate_times == 1
        && f.rotate_direction.eq_ignore_ascii_case("left")
        && match f.path_name().as_str() {
            "pinetree" | "spider" => matches!(loc.as_str(), "upper" | "upper left"),
            "pineapple" => loc == "upper left",
            _ => false,
        };
    vm.set_num("facingcorner", corner as u8 as f64);
    vm
}

use crate::ahk::Program;
pub fn source(cfg: &Config, name: &str) -> Result<Program> {
    let key = name.to_lowercase();
    let (dir, stem) = key.split_once('/').context("script name")?;
    ensure!(
        matches!(dir, "paths" | "patterns") && !stem.contains('/'),
        "invalid script name"
    );
    if let Some(settings) = cfg.path.parent() {
        for folder in [
            settings.join("imported"),
            settings.parent().unwrap_or(settings).join(dir),
        ] {
            if let Ok(files) = std::fs::read_dir(folder) {
                let mut candidates = files.flatten().map(|e| e.path()).collect::<Vec<_>>();
                candidates.sort();
                for ext in ["json", "ahk"] {
                    let filename = format!("{stem}.{ext}");
                    if let Some(p) = candidates.iter().find(|p| {
                        p.file_name().unwrap().to_string_lossy().to_lowercase() == filename
                    }) {
                        let text = std::fs::read_to_string(p)?;
                        return (if ext == "json" {
                            Program::from_json(&text)
                        } else {
                            Program::from_ahk(&text)
                        })
                        .with_context(|| p.display().to_string());
                    }
                }
            }
        }
    }
    let text = SCRIPTS
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .with_context(|| format!("unknown script {name}"))?;
    Program::from_json(text).context(key)
}

#[derive(Default)]
struct Trace(Vec<String>);
impl Host for Trace {
    fn call(&mut self, name: &str, args: Vec<Value>) -> Result<Value> {
        self.0.push(format!("{name}:{args:?}"));
        match name {
            "send" => ensure!(!args[0].to_str().contains("{0"), "unresolved key: {args:?}"),
            "nm_walk" | "walk" => {
                ensure!(args[0].num() > 0., "invalid length: {args:?}");
                if name == "nm_walk" {
                    ensure!(
                        args.len() > 1 && args[1].to_str() != "0",
                        "missing key {args:?}"
                    );
                }
            }
            "sleep" | "hypersleep" | "nm_gotoramp" | "nm_gotocannon" | "dllcall" => (),
            _ => bail!("unexpected operation {name}"),
        }
        Ok(Value::Void)
    }
}
pub fn verify() -> Result<usize> {
    let mut cfg = Config::default();
    cfg.ensure_defaults();
    let mut count = 0;
    let mut errors = Vec::new();
    for (name, code) in SCRIPTS {
        let program = Program::from_json(code).context(*name)?;
        #[cfg(test)]
        let original = std::env::var_os("NATRO_REFERENCE")
            .map(|base| -> Result<String> {
                let (dir, stem) = name.split_once('/').unwrap();
                let root = std::path::Path::new(&base).join(dir);
                let file = std::fs::read_dir(root)?
                    .flatten()
                    .find(|p| {
                        p.file_name()
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&format!("{stem}.ahk"))
                    })
                    .context(*name)?;
                Ok(std::fs::read_to_string(file.path())?)
            })
            .transpose()?;
        for method in ["Walk", "Cannon"] {
            for slot in 1..=6 {
                cfg.set("Settings", "HiveSlot", slot.to_string());
                cfg.set("Settings", "MoveMethod", method);
                cfg.set("Settings", "HiveBees", if slot == 1 { "10" } else { "50" });
                let mut trace = Trace::default();
                let mut vm = interpreter(&cfg, &cfg.field_slot(1));
                if let Err(e) = vm.execute(&program, &mut trace) {
                    errors.push(format!("{name}: {e:#}"));
                    break;
                }
                #[cfg(test)]
                if let Some(original) = &original {
                    let mut reference = Trace::default();
                    interpreter(&cfg, &cfg.field_slot(1)).run(original, &mut reference)?;
                    assert_eq!(trace.0, reference.0, "{name} {method} {slot}");
                }
                if trace.0.is_empty() {
                    errors.push(format!("{name}: empty"));
                    break;
                }
                count += 1;
            }
        }
    }
    errors.sort();
    errors.dedup();
    ensure!(errors.is_empty(), "{}", errors.join("\n"));
    Ok(count)
}
#[test]
fn bundled_scripts() {
    assert_eq!(SCRIPTS.len(), 103);
    assert_eq!(verify().unwrap(), SCRIPTS.len() * 12);
}
