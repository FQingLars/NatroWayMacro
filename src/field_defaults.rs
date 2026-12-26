//! Standard per-field settings applied when a Gather slot's field changes.

use crate::config::Config;

#[derive(Clone, Copy)]
struct Defaults {
    name: &'static str,
    pattern: &'static str,
    size: &'static str,
    reps: &'static str,
    camera: &'static str,
    turns: &'static str,
    sprinkler: &'static str,
    distance: &'static str,
    percent: &'static str,
    gather_time: &'static str,
    convert: &'static str,
    drift: &'static str,
    shift_lock: &'static str,
    invert_fb: &'static str,
    invert_lr: &'static str,
}

const fn defaults(
    name: &'static str,
    pattern: &'static str,
    size: &'static str,
    reps: &'static str,
    camera: &'static str,
    turns: &'static str,
    sprinkler: &'static str,
    distance: &'static str,
    invert_lr: &'static str,
) -> Defaults {
    Defaults {
        name,
        pattern,
        size,
        reps,
        camera,
        turns,
        sprinkler,
        distance,
        percent: "95",
        gather_time: "10",
        convert: "Walk",
        drift: "0",
        shift_lock: "0",
        invert_fb: "0",
        invert_lr,
    }
}

const STANDARD: &[Defaults] = &[
    defaults(
        "Sunflower",
        "CornerXSnake",
        "M",
        "4",
        "None",
        "1",
        "Upper Left",
        "8",
        "1",
    ),
    defaults(
        "Dandelion",
        "CornerXSnake",
        "M",
        "6",
        "None",
        "1",
        "Upper Left",
        "10",
        "1",
    ),
    defaults(
        "Mushroom",
        "CornerXSnake",
        "M",
        "2",
        "None",
        "1",
        "Upper Left",
        "8",
        "1",
    ),
    defaults(
        "Blue Flower",
        "CornerXSnake",
        "M",
        "7",
        "Right",
        "2",
        "Center",
        "1",
        "0",
    ),
    defaults(
        "Clover",
        "Stationary",
        "S",
        "1",
        "None",
        "1",
        "Center",
        "1",
        "0",
    ),
    defaults(
        "Spider",
        "CornerXSnake",
        "M",
        "1",
        "None",
        "1",
        "Upper Left",
        "6",
        "1",
    ),
    defaults(
        "Strawberry",
        "CornerXSnake",
        "M",
        "1",
        "Right",
        "2",
        "Upper Right",
        "6",
        "1",
    ),
    defaults(
        "Bamboo",
        "CornerXSnake",
        "M",
        "3",
        "Left",
        "2",
        "Upper Left",
        "4",
        "1",
    ),
    defaults(
        "Pineapple",
        "CornerXSnake",
        "M",
        "1",
        "None",
        "1",
        "Upper Left",
        "8",
        "1",
    ),
    defaults(
        "Stump",
        "Stationary",
        "S",
        "1",
        "None",
        "1",
        "Center",
        "1",
        "0",
    ),
    defaults(
        "Cactus",
        "Stationary",
        "S",
        "1",
        "None",
        "1",
        "Center",
        "1",
        "0",
    ),
    defaults(
        "Pumpkin",
        "CornerXSnake",
        "M",
        "5",
        "Right",
        "2",
        "Right",
        "8",
        "1",
    ),
    defaults(
        "Pine Tree",
        "CornerXSnake",
        "M",
        "3",
        "Left",
        "2",
        "Upper Left",
        "7",
        "0",
    ),
    defaults(
        "Rose",
        "CornerXSnake",
        "M",
        "1",
        "Left",
        "4",
        "Lower Right",
        "10",
        "1",
    ),
    defaults(
        "Mountain Top",
        "CornerXSnake",
        "M",
        "3",
        "Left",
        "4",
        "Lower Left",
        "5",
        "0",
    ),
    defaults(
        "Coconut",
        "CornerXSnake",
        "M",
        "3",
        "Right",
        "2",
        "Right",
        "6",
        "1",
    ),
    defaults(
        "Pepper",
        "CornerXSnake",
        "M",
        "5",
        "None",
        "1",
        "Upper Right",
        "7",
        "0",
    ),
];

/// Set the selected field and its standard defaults for a Gather slot.
/// Slot follows the GUI/config convention and is one-based (1..=3).
/// Unrecognized field names are retained as the selected name without changing
/// the slot's other settings.
pub fn apply(cfg: &mut Config, slot: usize, field: &str) {
    if !(1..=3).contains(&slot) {
        return;
    }
    cfg.set(
        "Gather",
        &crate::config::gather_key("FieldName", slot),
        field,
    );
    let Some(d) = STANDARD.iter().find(|d| d.name.eq_ignore_ascii_case(field)) else {
        return;
    };

    for (key, value) in [
        ("FieldPattern", d.pattern),
        ("FieldPatternSize", d.size),
        ("PatternReps", d.reps),
        ("PatternShift", d.shift_lock),
        ("PatternInvertFB", d.invert_fb),
        ("PatternInvertLR", d.invert_lr),
        ("RotateDirection", d.camera),
        ("RotateTimes", d.turns),
        ("UntilMins", d.gather_time),
        ("UntilPack", d.percent),
        ("ReturnType", d.convert),
        ("SprinklerLoc", d.sprinkler),
        ("SprinklerDist", d.distance),
        ("DriftCheck", d.drift),
    ] {
        cfg.set("Gather", &crate::config::gather_key(key, slot), value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_every_standard_default() {
        let mut cfg = Config::default();
        apply(&mut cfg, 2, "Blue Flower");

        let expected = [
            ("FieldName2", "Blue Flower"),
            ("FieldPattern2", "CornerXSnake"),
            ("FieldPatternSize2", "M"),
            ("PatternReps2", "7"),
            ("PatternShift2", "0"),
            ("PatternInvertFB2", "0"),
            ("PatternInvertLR2", "0"),
            ("RotateDirection2", "Right"),
            ("RotateTimes2", "2"),
            ("UntilMins2", "10"),
            ("UntilPack2", "95"),
            ("ReturnType2", "Walk"),
            ("SprinklerLoc2", "Center"),
            ("SprinklerDist2", "1"),
            ("DriftCheck2", "0"),
        ];
        for (key, value) in expected {
            let key = if key.starts_with("Field") {
                key.to_string()
            } else {
                format!("Field{key}")
            };
            assert_eq!(cfg.get("Gather", &key), Some(value), "{key}");
        }
        assert_eq!(cfg.get("Gather", "FieldName1"), None);
    }

    #[test]
    fn unknown_field_changes_only_the_name() {
        let mut cfg = Config::default();
        cfg.set("Gather", "FieldPattern1", "CustomPattern");
        cfg.set("Gather", "PatternReps1", "8");

        apply(&mut cfg, 1, "A future field");

        assert_eq!(cfg.get("Gather", "FieldName1"), Some("A future field"));
        assert_eq!(cfg.get("Gather", "FieldPattern1"), Some("CustomPattern"));
        assert_eq!(cfg.get("Gather", "PatternReps1"), Some("8"));
    }

    #[test]
    fn matching_is_case_insensitive_and_invalid_slot_is_ignored() {
        let mut cfg = Config::default();
        apply(&mut cfg, 1, "clOvEr");
        assert_eq!(cfg.get("Gather", "FieldPattern1"), Some("Stationary"));
        let before = cfg.sections.clone();
        apply(&mut cfg, 4, "Pumpkin");
        assert_eq!(cfg.sections, before);
    }
}
