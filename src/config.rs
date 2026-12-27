//! NatroMacro-compatible INI configuration: reads/writes the same
//! `settings/nm_config.ini` key=value format (sections + keys) so existing
//! NatroMacro settings can be migrated and unknown keys are preserved.

use anyhow::{anyhow, Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type Section = BTreeMap<String, String>;

#[derive(Clone, Debug, Default)]
pub struct Config {
    pub sections: BTreeMap<String, Section>,
    pub path: PathBuf,
    pub dirty: bool,
}

pub const SETTINGS_DEFAULTS: &[(&str, &str)] = &[
    ("GuiTheme", "MacLion3"),
    ("AlwaysOnTop", "0"),
    ("MoveSpeedNum", "28"),
    ("MoveMethod", "Cannon"),
    ("SprinklerType", "Supreme"),
    ("ConvertBalloon", "Gather"),
    ("ConvertMins", "30"),
    ("LastConvertBalloon", "1"),
    ("DisableToolUse", "0"),
    ("AnnounceGuidingStar", "0"),
    ("NewWalk", "1"),
    ("WheelZoom", "0"),
    ("HiveSlot", "6"),
    ("HiveBees", "50"),
    ("PrivServer", ""),
    ("FallbackServer1", ""),
    ("FallbackServer2", ""),
    ("FallbackServer3", ""),
    ("ReconnectMethod", "Deeplink"),
    ("AutoReconnect", "0"),
    ("RecoveryRetries", "2"),
    ("MotionGuard", "1"),
    ("FreezeGuard", "1"),
    ("ServerAttempts", "5"),
    ("ReconnectTimeout", "180"),
    ("ClaimMethod", "ToSlot"),
    ("ReconnectInterval", ""),
    ("ReconnectHour", ""),
    ("ReconnectMin", ""),
    ("PublicFallback", "1"),
    ("GuiX", ""),
    ("GuiY", ""),
    ("GuiTransparency", "0"),
    ("BuffDetectReset", "0"),
    ("ClickCount", "1000"),
    ("ClickDelay", "10"),
    ("ClickMode", "1"),
    ("ClickDuration", "50"),
    ("KeyDelay", "20"),
    ("StartHotkey", "F1"),
    ("PauseHotkey", "F2"),
    ("StopHotkey", "F3"),
    ("AutoClickerHotkey", "F4"),
    ("TimersHotkey", "F5"),
    ("DebugHotkey", "F6"),
    ("ShowOnPause", "0"),
    ("IgnoreUpdateVersion", ""),
    ("IgnoreIncorrectRobloxSettings", "0"),
    ("FDCWarn", "1"),
    ("priorityListNumeric", "12345678"),
    ("EnableBeesmasTime", "0"),
    ("HideErrors", "1"),
    ("ReleaseChannel", "Stable"),
];

pub const QUEST_DEFAULTS: &[(&str, &str)] = &[
    ("QuestGatherMins", "5"),
    ("QuestGatherReturnBy", "Walk"),
    ("QuestBoostCheck", "0"),
    ("PolarQuestCheck", "0"),
    ("PolarQuestGatherInterruptCheck", "1"),
    ("PolarQuestProgress", "Unknown"),
    ("HoneyQuestCheck", "0"),
    ("HoneyQuestProgress", "Unknown"),
    ("BlackQuestCheck", "0"),
    ("BlackQuestProgress", "Unknown"),
    ("BrownQuestCheck", "0"),
    ("BrownQuestProgress", "Unknown"),
    ("BuckoQuestCheck", "0"),
    ("BuckoQuestGatherInterruptCheck", "1"),
    ("BuckoQuestProgress", "Unknown"),
    ("RileyQuestCheck", "0"),
    ("RileyQuestGatherInterruptCheck", "1"),
    ("RileyQuestProgress", "Unknown"),
];

/// Fields of a Gather slot; index 1..=3 appends the number to the key name.
pub const GATHER_SLOT_DEFAULTS: &[(&str, [&str; 3])] = &[
    ("FieldName", ["Sunflower", "None", "None"]),
    ("FieldPattern", ["Squares", "Lines", "Lines"]),
    ("FieldPatternSize", ["M", "M", "M"]),
    ("PatternReps", ["3", "3", "3"]),
    ("PatternShift", ["0", "0", "0"]),
    ("PatternInvertFB", ["0", "0", "0"]),
    ("PatternInvertLR", ["0", "0", "0"]),
    ("RotateDirection", ["None", "None", "None"]),
    ("RotateTimes", ["1", "1", "1"]),
    ("UntilMins", ["20", "15", "15"]),
    ("UntilPack", ["95", "95", "95"]),
    ("ReturnType", ["Walk", "Walk", "Walk"]),
    ("SprinklerLoc", ["Center", "Center", "Center"]),
    ("SprinklerDist", ["10", "10", "10"]),
    ("DriftCheck", ["1", "1", "1"]),
];

pub fn gather_key(field: &str, slot: usize) -> String {
    if field.starts_with("Field") {
        format!("{field}{slot}")
    } else {
        format!("Field{field}{slot}")
    }
}

fn read_ini(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if bytes.starts_with(&[255, 254]) || bytes.starts_with(&[254, 255]) {
        anyhow::ensure!(bytes.len() % 2 == 0, "Truncated UTF-16 INI");
        let decode = if bytes[0] == 255 {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        let words = bytes[2..]
            .chunks_exact(2)
            .map(|p| decode([p[0], p[1]]))
            .collect::<Vec<_>>();
        return Ok(String::from_utf16(&words)?);
    }
    Ok(String::from_utf8(bytes)?)
}

impl Config {
    pub fn load(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let mut cfg = Config {
            sections: BTreeMap::new(),
            path: path.clone(),
            dirty: false,
        };
        if path.exists() {
            let text = read_ini(&path)?;
            cfg.parse_ini(&text);
        }
        Ok(cfg)
    }

    pub fn parse_ini(&mut self, text: &str) {
        let text = text.trim_start_matches('\u{feff}');
        let mut section = "Settings".to_string();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with("//") {
                continue;
            }
            if line.starts_with('[') {
                if let Some(end) = line.find(']') {
                    section = line[1..end].trim().to_string();
                }
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                if k.is_empty() {
                    continue;
                }
                let v = v.trim().trim_matches('"').to_string();
                self.sections
                    .entry(section.clone())
                    .or_default()
                    .insert(k.to_string(), v);
            }
        }
    }

    pub fn ensure_defaults(&mut self) {
        crate::engine::bosses::defaults(self.sections.entry("Collect".into()).or_default());
        let planters = self.sections.entry("Planters".into()).or_default();
        crate::engine::planters::defaults(planters);
        planters
            .entry("MGatherPlanterLoot".into())
            .or_insert_with(|| "1".into());
        self.sections
            .entry("General".into())
            .or_default()
            .entry("MHarvestInterval".into())
            .or_insert_with(|| "2 hours".into());
        let boost = self.sections.entry("Boost".into()).or_default();
        crate::engine::boost::defaults(boost);
        for i in 1..=3 {
            boost
                .entry(format!("FieldBooster{i}"))
                .or_insert_with(|| "None".into());
        }
        boost
            .entry("FieldBoosterMins".into())
            .or_insert_with(|| "15".into());
        for (_, fields) in crate::engine::BOOSTERS {
            for field in fields {
                boost
                    .entry(format!("{}BoosterCheck", field.replace(' ', "")))
                    .or_insert_with(|| "1".into());
            }
        }
        let s = self.sections.entry("Settings".into()).or_default();
        for (k, v) in SETTINGS_DEFAULTS {
            s.entry(k.to_string()).or_insert_with(|| v.to_string());
        }
        let quests = self.sections.entry("Quests".into()).or_default();
        for (k, v) in QUEST_DEFAULTS {
            quests.entry((*k).into()).or_insert_with(|| (*v).into());
        }
        let collect = self.sections.entry("Collect".into()).or_default();
        for (k, v) in [
            ("StingerCheck", "0"),
            ("StingerDailyBonusCheck", "0"),
            ("StingerCloverCheck", "1"),
            ("StingerSpiderCheck", "1"),
            ("StingerCactusCheck", "1"),
            ("StingerRoseCheck", "1"),
            ("StingerMountainTopCheck", "1"),
            ("StingerPepperCheck", "1"),
            ("MondoAction", "Buff"),
            ("MondoLootDirection", "Random"),
            ("MondoSecs", "120"),
            ("AntPassAction", "Pass"),
            ("StickerPrinterEgg", "Basic"),
        ] {
            collect.entry(k.into()).or_insert_with(|| v.into());
        }
        for &(name, _) in crate::engine::COLLECT {
            collect.entry(format!("{name}Check")).or_insert_with(|| {
                if name == "Clock" {
                    "1".into()
                } else {
                    "0".into()
                }
            });
        }
        for (name, count) in [("Blender", 3), ("Shrine", 2)] {
            let sec = self.sections.entry(name.into()).or_default();
            for i in 1..=count {
                for (field, val) in [("Item", "None"), ("Amount", "0"), ("Index", "1")] {
                    sec.entry(format!("{name}{field}{i}"))
                        .or_insert_with(|| val.into());
                }
            }
        }
        self.sections
            .entry("Status".into())
            .or_default()
            .entry("TotalViciousKills".into())
            .or_insert_with(|| "0".into());
        let g = self.sections.entry("Gather".into()).or_default();
        for slot in 1..=3 {
            for (field, vals) in GATHER_SLOT_DEFAULTS {
                g.entry(gather_key(field, slot))
                    .or_insert_with(|| vals[slot - 1].to_string());
            }
        }
        g.entry("CurrentFieldNum".into())
            .or_insert_with(|| "1".into());
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections.get(section)?.get(key).map(|s| s.as_str())
    }

    pub fn get_or(&self, section: &str, key: &str, default: &str) -> String {
        self.get(section, key)
            .filter(|s| !s.is_empty())
            .unwrap_or(default)
            .to_string()
    }

    pub fn set(&mut self, section: &str, key: &str, value: impl Into<String>) {
        let v = value.into();
        let s = self.sections.entry(section.to_string()).or_default();
        if s.get(key).map(|x| x.as_str()) != Some(v.as_str()) {
            s.insert(key.to_string(), v);
            self.dirty = true;
        }
    }

    pub fn get_int(&self, section: &str, key: &str, default: i64) -> i64 {
        self.get(section, key)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map(|v| v as i64)
            .unwrap_or(default)
    }

    pub fn get_f64(&self, section: &str, key: &str, default: f64) -> f64 {
        self.get(section, key)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(default)
    }

    pub fn get_bool(&self, section: &str, key: &str, default: bool) -> bool {
        match self
            .get(section, key)
            .map(|s| s.trim().to_ascii_lowercase())
        {
            Some(s) => s == "1" || s == "true" || s == "yes" || s == "on",
            None => default,
        }
    }

    pub fn priority_list(&self) -> Vec<String> {
        const DEFAULT_ORDER: [&str; 8] = [
            "Night",
            "Mondo",
            "Planter",
            "Bugrun",
            "Collect",
            "QuestRotate",
            "Boost",
            "GoGather",
        ];
        let numeric = self.get_or("Settings", "priorityListNumeric", "12345678");
        let mut out = Vec::new();
        for ch in numeric.chars() {
            if let Some(d) = ch.to_digit(10) {
                if d >= 1 && d <= 8 {
                    let name = DEFAULT_ORDER[(d - 1) as usize].to_string();
                    if !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
        }
        if out.is_empty() {
            out = DEFAULT_ORDER.iter().map(|s| s.to_string()).collect();
        }
        out
    }

    pub fn field_slot(&self, slot: usize) -> FieldConfig {
        let g = |key: &str| -> String {
            let k = gather_key(key, slot);
            let base = GATHER_SLOT_DEFAULTS
                .iter()
                .find(|(f, _)| *f == key)
                .map(|(_, v)| v[slot - 1])
                .unwrap_or("");
            self.get("Gather", &k).unwrap_or(base).to_string()
        };
        FieldConfig {
            slot,
            name: g("FieldName"),
            pattern: g("FieldPattern"),
            pattern_size: g("FieldPatternSize"),
            pattern_reps: g("PatternReps").parse().unwrap_or(3),
            pattern_shift: g("PatternShift") == "1",
            invert_fb: g("PatternInvertFB") == "1",
            invert_lr: g("PatternInvertLR") == "1",
            rotate_direction: g("RotateDirection"),
            rotate_times: g("RotateTimes").parse().unwrap_or(1),
            until_mins: g("UntilMins").parse::<f64>().unwrap_or(20.0),
            until_pack: g("UntilPack").parse::<f64>().unwrap_or(95.0),
            return_type: g("ReturnType"),
            sprinkler_loc: g("SprinklerLoc"),
            sprinkler_dist: g("SprinklerDist").parse::<f64>().unwrap_or(10.0),
            drift_check: g("DriftCheck") == "1",
        }
    }

    /// Apply key=value updates from another config (used for settings migration).
    pub fn merge_from(&mut self, other: &Config) -> usize {
        let mut count = 0;
        for (sec, keys) in &other.sections {
            let dst = self.sections.entry(sec.clone()).or_default();
            for (k, v) in keys {
                if dst.get(k) != Some(v) {
                    dst.insert(k.clone(), v.clone());
                    count += 1;
                }
            }
        }
        if count > 0 {
            self.dirty = true;
        }
        count
    }

    pub fn write(&mut self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::new();
        for (sec, keys) in &self.sections {
            out.push('[');
            out.push_str(sec);
            out.push_str("]\n");
            for (k, v) in keys {
                out.push_str(k);
                out.push('=');
                out.push_str(v);
                out.push('\n');
            }
            out.push('\n');
        }
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let tmp = self
            .path
            .with_extension(format!("ini.{}.tmp", std::process::id()));
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| -> Result<()> {
            file.write_all(out.as_bytes())?;
            file.sync_all()?;
            std::fs::rename(&tmp, &self.path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result?;
        self.dirty = false;
        Ok(())
    }

    pub fn save_if_dirty(&mut self) -> Result<()> {
        if self.dirty {
            self.write()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct FieldConfig {
    pub slot: usize,
    pub name: String,
    pub pattern: String,
    pub pattern_size: String,
    pub pattern_reps: u32,
    pub pattern_shift: bool,
    pub invert_fb: bool,
    pub invert_lr: bool,
    pub rotate_direction: String,
    pub rotate_times: u32,
    pub until_mins: f64,
    pub until_pack: f64,
    pub return_type: String,
    pub sprinkler_loc: String,
    pub sprinkler_dist: f64,
    pub drift_check: bool,
}

impl FieldConfig {
    pub fn path_name(&self) -> String {
        self.name.replace(' ', "").to_ascii_lowercase()
    }
}

/// Default path to the config, mirroring original NatroMacro's relative layout.
pub fn default_config_path(base: &Path) -> PathBuf {
    base.join("settings").join("nm_config.ini")
}

/// Resolve the effective base directory (directory containing the executable or
/// the current working directory if it contains the assets).
pub fn resolve_base_dir() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if cwd.join("nm_image_assets").exists() || cwd.join("paths").exists() {
        return cwd;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.to_path_buf();
        }
    }
    cwd
}

/// Locate an existing NatroMacro `nm_config.ini` for migration.
pub fn find_settings_file(src: &Path) -> Option<PathBuf> {
    if src.is_file() {
        return Some(src.to_path_buf());
    }
    let candidates = [
        src.join("settings").join("nm_config.ini"),
        src.join("nm_config.ini"),
        src.join("submacros").join("settings").join("nm_config.ini"),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

/// Import settings from a NatroMacro installation/backup directory or INI file.
/// All keys (including ones unknown to this port) are carried over. Returns
/// number of changed keys and the copied imported-files count.
pub fn migrate_settings(src: &Path, dst_config: &mut Config) -> Result<(usize, usize)> {
    let file = find_settings_file(src)
        .ok_or_else(|| anyhow!("no settings/nm_config.ini found in {}", src.display()))?;
    let text = read_ini(&file)?;
    let mut other = Config::default();
    other.parse_ini(&text);
    let fields = file.with_file_name("field_config.ini");
    if fields.is_file() {
        let mut presets = Config::default();
        presets.parse_ini(&read_ini(&fields)?);
        crate::field_defaults::import(&mut other, &presets);
    }
    let manual = file.with_file_name("manual_planters.ini");
    if manual.is_file() {
        let mut schedule = Config::default();
        schedule.parse_ini(&read_ini(&manual)?);
        for (section, keys) in schedule.sections {
            if matches!(section.as_str(), "Slot 1" | "Slot 2" | "Slot 3" | "General") {
                other.sections.entry(section).or_default().extend(keys);
            }
        }
    }
    let changed = dst_config.merge_from(&other);

    // Copy imported patterns/paths/hashes alongside the config, if present.
    let mut copied = 0;
    let src_root = file
        .parent()
        .and_then(|p| {
            if p.ends_with("settings") {
                p.parent()
            } else {
                Some(p)
            }
        })
        .unwrap_or(src);
    let imported_candidates = [
        src_root.join("settings").join("imported"),
        src_root.join("imported"),
    ];
    let dst_base = dst_config
        .path
        .parent()
        .and_then(|p| {
            if p.ends_with("settings") {
                p.parent()
            } else {
                Some(p)
            }
        })
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let dst_imported = dst_base.join("settings").join("imported");
    for dir in imported_candidates {
        if dir.is_dir() && dir.canonicalize().ok() != dst_imported.canonicalize().ok() {
            std::fs::create_dir_all(&dst_imported)?;
            {
                for e in std::fs::read_dir(&dir)? {
                    let p = e?.path();
                    if p.is_file() {
                        if let Some(name) = p.file_name() {
                            let dest = dst_imported.join(name);
                            if dest.is_symlink() || p.is_symlink() {
                                continue;
                            }
                            std::fs::copy(&p, dest)?;
                            copied += 1;
                        }
                    }
                }
            }
            break;
        }
    }
    for folder in ["patterns", "paths"] {
        let dir = src_root.join(folder);
        if !dir.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let p = entry.path();
            if !entry.file_type()?.is_file()
                || !p.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("ahk") || e.eq_ignore_ascii_case("json")
                })
            {
                continue;
            }
            let key =
                format!("{folder}/{}", p.file_stem().unwrap().to_string_lossy()).to_lowercase();
            let text = std::fs::read_to_string(&p)?;
            let program = if p.extension().unwrap().eq_ignore_ascii_case("json") {
                crate::ahk::Program::from_json(&text)
            } else {
                crate::ahk::Program::from_ahk(&text)
            };
            let normalized = program.and_then(|p| p.json()).ok();
            if crate::scripts::SCRIPTS
                .iter()
                .any(|(k, src)| *k == key && normalized.as_deref() == Some(*src))
            {
                continue;
            }
            let dest = dst_imported.join(entry.file_name());
            if dest.exists() || dest.is_symlink() {
                continue;
            }
            std::fs::create_dir_all(&dst_imported)?;
            std::fs::copy(p, dest)?;
            copied += 1;
        }
    }
    Ok((changed, copied))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_manual_rotation() {
        let root = std::env::temp_dir().join(format!("natro-manual-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("nm_config.ini"), "[Planters]\nPlanterMode=1\nMPuffModeA=1\nMPuffMode2=1\nMPlanterHold2=1\nPlanterGlitter2=1234\n[Boost]\nLastGlitter=1234\n").unwrap();
        std::fs::write(root.join("manual_planters.ini"),"[General]\nMHarvestInterval=30 mins\n[Slot 2]\nMSlot2Cycle1Field=Rose\nMSlot2Cycle1Planter=Red Clay\nMSlot2Cycle1Glitter=1\n").unwrap();
        let mut cfg = Config::load(root.join("new/settings/nm_config.ini")).unwrap();
        migrate_settings(&root, &mut cfg).unwrap();
        cfg.write().unwrap();
        let saved = Config::load(cfg.path).unwrap();
        assert_eq!(saved.get("Slot 2", "MSlot2Cycle1Planter"), Some("Red Clay"));
        assert_eq!(saved.get("General", "MHarvestInterval"), Some("30 mins"));
        assert!(saved.get_bool("Slot 2", "MSlot2Cycle1Glitter", false));
        for key in ["MPuffModeA", "MPuffMode2", "MPlanterHold2"] {
            assert!(saved.get_bool("Planters", key, false));
        }
        assert_eq!(saved.get_int("Boost", "LastGlitter", 0), 1234);
        assert_eq!(saved.get_int("Planters", "PlanterGlitter2", 0), 1234);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn utf16_import() {
        let root = std::env::temp_dir().join(format!("natro-import-{}", std::process::id()));
        let src = root.join("old");
        std::fs::create_dir_all(src.join("settings")).unwrap();
        std::fs::create_dir_all(src.join("patterns")).unwrap();
        std::fs::write(src.join("patterns/Test.ahk"), "Walk(1)").unwrap();
        let data = "\u{feff}[Gather]\r\nFieldPatternReps1=7\r\nFieldUntilPack1=80\r\n[Extra]\r\nNote=Привет";
        std::fs::write(
            src.join("settings/nm_config.ini"),
            data.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let path = default_config_path(&root.join("new"));
        let mut cfg = Config::load(&path).unwrap();
        cfg.ensure_defaults();
        assert_eq!(migrate_settings(&src, &mut cfg).unwrap(), (3, 1));
        cfg.write().unwrap();
        let cfg = Config::load(path).unwrap();
        assert_eq!(cfg.field_slot(1).pattern_reps, 7);
        assert_eq!(cfg.field_slot(1).until_pack, 80.);
        assert_eq!(cfg.get("Extra", "Note"), Some("Привет"));
        assert_eq!(
            crate::scripts::source(&cfg, "patterns/test")
                .unwrap()
                .json()
                .unwrap(),
            crate::ahk::Program::from_ahk("Walk(1)")
                .unwrap()
                .json()
                .unwrap()
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn ini_roundtrip_and_migration() {
        let mut a = Config::default();
        a.parse_ini("[Settings]\nMoveSpeedNum=30\nCustomKey=abc\n[Status]\nTotalViciousKills=5\n");
        let mut b = Config::default();
        b.ensure_defaults();
        assert_eq!(b.merge_from(&a), 3);
        assert_eq!(b.get_int("Settings", "MoveSpeedNum", 28), 30);
        assert_eq!(b.get("Settings", "CustomKey"), Some("abc"));
        assert_eq!(b.get_int("Status", "TotalViciousKills", 0), 5);
        let mut c = Config::default();
        c.parse_ini("[Settings]\npriorityListNumeric=87654321\n");
        assert_eq!(c.priority_list()[0], "GoGather");
        assert_eq!(b.get_int("Gather", "CurrentFieldNum", 0), 1);
    }
}
