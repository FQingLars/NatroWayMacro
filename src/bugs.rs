//! Bugrun encounters and converted loot routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bug {
    pub name: &'static str,
    pub field: &'static str,
    pub check: &'static str,
    pub last: &'static str,
    pub cooldown: i64,
    pub loot: &'static str,
    pub bees: i64,
}

pub const BUGS: &[Bug] = &[
    Bug {
        name: "Spider",
        field: "spider",
        check: "BugrunSpiderCheck",
        last: "LastBugrunSpider",
        cooldown: 1830,
        loot: include_str!("../loot/spider.json"),
        bees: 5,
    },
    Bug {
        name: "Ladybug",
        field: "strawberry",
        check: "BugrunLadybugsCheck",
        last: "LastBugrunLadybugs",
        cooldown: 330,
        loot: include_str!("../loot/strawberry.json"),
        bees: 5,
    },
    Bug {
        name: "Ladybug",
        field: "mushroom",
        check: "BugrunLadybugsCheck",
        last: "LastBugrunLadybugs",
        cooldown: 330,
        loot: include_str!("../loot/mushroom.json"),
        bees: 0,
    },
    Bug {
        name: "Ladybug",
        field: "clover",
        check: "BugrunLadybugsCheck",
        last: "LastBugrunLadybugs",
        cooldown: 330,
        loot: include_str!("../loot/clover.json"),
        bees: 5,
    },
    Bug {
        name: "Rhino Beetle",
        field: "clover",
        check: "BugrunRhinoBeetlesCheck",
        last: "LastBugrunRhinoBeetles",
        cooldown: 330,
        loot: include_str!("../loot/clover.json"),
        bees: 5,
    },
    Bug {
        name: "Rhino Beetle",
        field: "blue flower",
        check: "BugrunRhinoBeetlesCheck",
        last: "LastBugrunRhinoBeetles",
        cooldown: 330,
        loot: include_str!("../loot/blueflower.json"),
        bees: 0,
    },
    Bug {
        name: "Rhino Beetle",
        field: "bamboo",
        check: "BugrunRhinoBeetlesCheck",
        last: "LastBugrunRhinoBeetles",
        cooldown: 330,
        loot: include_str!("../loot/bamboo.json"),
        bees: 5,
    },
    Bug {
        name: "Rhino Beetle",
        field: "pineapple",
        check: "BugrunRhinoBeetlesCheck",
        last: "LastBugrunRhinoBeetles",
        cooldown: 330,
        loot: include_str!("../loot/pineapple.json"),
        bees: 10,
    },
    Bug {
        name: "Mantis",
        field: "pineapple",
        check: "BugrunMantisCheck",
        last: "LastBugrunMantis",
        cooldown: 1230,
        // The original shared pineapple pickup is performed by nm_Move/nm_loot;
        // those helpers are intentionally left to the caller.
        loot: include_str!("../loot/pineapple.json"),
        bees: 10,
    },
    Bug {
        name: "Werewolf",
        field: "pumpkin",
        check: "BugrunWerewolfCheck",
        last: "LastBugrunWerewolf",
        cooldown: 3630,
        loot: include_str!("../loot/pumpkin.json"),
        bees: 15,
    },
    Bug {
        name: "Mantis",
        field: "pine tree",
        check: "BugrunMantisCheck",
        last: "LastBugrunMantis",
        cooldown: 1230,
        loot: include_str!("../loot/pinetree.json"),
        bees: 15,
    },
    Bug {
        name: "Scorpion",
        field: "rose",
        check: "BugrunScorpionsCheck",
        last: "LastBugrunScorpions",
        cooldown: 1230,
        loot: include_str!("../loot/rose.json"),
        bees: 15,
    },
];

#[cfg(test)]
mod tests {
    use super::BUGS;

    #[test]
    fn all_bug_movement_and_loot_scripts_parse() {
        for bug in BUGS {
            crate::ahk::Program::from_json(bug.loot)
                .unwrap_or_else(|error| panic!("{} loot: {error:#}", bug.name));
            assert_eq!(
                bug.bees == 0,
                matches!(bug.field, "mushroom" | "blue flower")
            );
            assert!((0..=50).contains(&bug.bees) && bug.cooldown > 0);
        }
    }
}
