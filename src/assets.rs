//! PNG recognition templates indexed by their in-game role.
use crate::image::Image;
use anyhow::{Context, Result};
use std::{collections::HashMap, path::Path, sync::Arc};

pub struct Assets {
    bitmaps: HashMap<String, Arc<Image>>,
    pub buff_chars: [Option<Arc<Image>>; 10],
}

impl Assets {
    pub fn load(_base_dir: &Path) -> Result<Self> {
        let mut entries: HashMap<String, String> =
            serde_json::from_str(include_str!("../templates.json"))?;
        for data in [
            include_str!("../boost_templates.json"),
            include_str!("../vicious_templates.json"),
            include_str!("../quest_templates.json"),
        ] {
            entries.extend(serde_json::from_str::<HashMap<String, String>>(data)?);
        }
        let mut bitmaps = HashMap::with_capacity(entries.len());
        bitmaps.insert(
            "died".into(),
            Arc::new(Image::from_png_bytes(include_bytes!("engine/died.png"))?),
        );
        for (key, png) in entries {
            let image = Image::from_base64(&png).with_context(|| format!("template {key}"))?;
            bitmaps.insert(key, Arc::new(image));
        }
        let buff_chars = std::array::from_fn(|i| bitmaps.remove(&format!("digit/{i}")));
        anyhow::ensure!(
            buff_chars.iter().all(Option::is_some),
            "missing buff digits"
        );
        eprintln!("loaded {} bitmaps", bitmaps.len());
        Ok(Self {
            bitmaps,
            buff_chars,
        })
    }

    pub fn get(&self, name: &str) -> Option<&Arc<Image>> {
        let key = name.to_ascii_lowercase();
        self.bitmaps
            .get(&key)
            .or_else(|| self.bitmaps.get(&key.replace('.', "/")))
    }

    pub fn group(&self, group: &str, name: &str) -> Option<&Arc<Image>> {
        self.get(&format!("{group}/{name}"))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

#[test]
fn loads_embedded_bitmaps() {
    let a = Assets::load(Path::new(".")).unwrap();
    assert!(a.bitmaps.len() >= 871);
    for key in [
        "toppollen",
        "e_button",
        "yes",
        "shrine/antpass",
        "redcannon",
    ] {
        assert!(a.contains(key), "{key}");
    }
}
