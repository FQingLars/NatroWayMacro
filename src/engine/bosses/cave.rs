use super::*;
use crate::image::Image;

impl Engine {
    fn scaled_move(&self, ms: f64, keys: &[&str]) -> Result<()> {
        self.moving(ms * (1800. / self.speed).round() / 100., keys, true)
    }
    fn enter_tunnel(&self) -> Result<bool> {
        self.ramp()?;
        if self
            .cfg
            .get_or("Settings", "MoveMethod", "Cannon")
            .eq_ignore_ascii_case("Walk")
        {
            self.steps(&[(67.5, "s a")])?;
            self.input.send_string("{sc034 4}");
            self.steps(&[(23.5, "w"), (31.5, "w d"), (10., "d")])?;
            self.input.send_string("{sc034 2}");
            self.steps(&[(28., "w"), (13., "a"), (25., "d"), (12., "space w")])?;
            self.input.send_string("{sc033 2}");
            self.steps(&[(35., "w"), (25., "d"), (12., "w"), (3.5, "d")])?;
            self.input.send_string("{sc034 4}");
            self.steps(&[(37., "w")])?;
        } else {
            self.cannon()?;
            self.moving(100., &["e"], true)?;
            self.wait(1000.)?;
            self.input.key_down("a");
            self.wait(100.)?;
            self.input.send_string("{space 2}");
            self.wait(900.)?;
            self.input.key_up("a");
            self.wait(6000.)?;
        }
        self.steps(&[(10., "w a"), (5., "s"), (15., "d"), (10., "s")])?;
        self.wait(3000.)?;
        self.input.send_string("{sc034 4}{sc149 3}");
        self.wait(200.)?;
        let frame = self.frame()?;
        let top = walk::crop_frame(
            &frame,
            0,
            0,
            frame.width as usize,
            frame.height as usize / 2,
        );
        let confirmed = [
            [133, 142, 143, 255],
            [45, 94, 11, 255],
            [180, 193, 195, 255],
        ]
        .into_iter()
        .any(|color| find(&top, &Image::solid(25, 25, color), 0, 0, 0, 0, 15).is_some());
        self.input.send_string("{sc033 2}{sc151 3}");
        Ok(confirmed)
    }
    fn fight_bear(&mut self) -> Result<bool> {
        self.input.send_string("{sc149 3}");
        for _ in 0..120 {
            self.hotbar("Attacking")?;
            for _ in 0..15 {
                let f = self.frame()?;
                let top = walk::crop_frame(&f, 0, 0, f.width as usize, f.height as usize / 3);
                if find(
                    &top,
                    self.assets.get("tunnelbear").context("tunnelbear")?,
                    0,
                    0,
                    0,
                    0,
                    5,
                )
                .is_none()
                {
                    break;
                }
                self.scaled_move(200., &["s"])?;
            }
            if self.boss_message("tunnelbeardead", 25)? {
                self.input.send_string("{sc151 3}");
                self.scaled_move(12000., &["w"])?;
                self.scaled_move(18000., &["s"])?;
                return Ok(true);
            }
            self.wait(1000.)?;
        }
        Ok(false)
    }
    fn fight_king(&mut self) -> Result<bool> {
        self.wait(2000.)?;
        for i in 0..307 {
            self.hotbar("Attacking")?;
            if self.boss_message("king", 25)? || self.amulet()?.is_some() {
                if i >= 7 {
                    self.input.key_press("sc034");
                }
                match i {
                    0 | 1 => {
                        self.scaled_move(1000., &["s", "d"])?;
                        self.scaled_move(if i == 0 { 2500. } else { 1000. }, &["s"])?;
                        self.scaled_move(500., &["d"])?;
                    }
                    2..=4 => {
                        self.scaled_move(
                            if i == 2 { 1500. } else { 1250. },
                            &[if i == 2 { "s" } else { "w" }],
                        )?;
                        self.scaled_move(if i == 4 { 2000. } else { 1000. }, &["a"])?;
                    }
                    _ => {
                        self.scaled_move(if i >= 7 { 3500. } else { 2500. }, &["w", "a"])?;
                        self.scaled_move(2500., &["a"])?;
                    }
                }
                if !self.boss_amulet(self.cfg.get_int("Collect", "KingBeetleAmuletMode", 1))? {
                    self.boss_loot(13.5, 7, "d")?;
                }
                return Ok(true);
            }
            match i {
                0..=3 => {
                    self.scaled_move(2000., &[if i % 2 == 0 { "s" } else { "d" }])?;
                    self.wait(if i == 1 { 100. } else { 1000. })?;
                }
                4 | 5 => self.scaled_move(2000., &["s", "d"])?,
                6 => {
                    self.wait(500.)?;
                    self.input.key_press("sc033");
                }
                _ => self.wait(1000.)?,
            }
        }
        Ok(false)
    }
    pub(super) fn cave(&mut self, f: &FieldConfig, tunnel: bool) -> Result<bool> {
        let key = if tunnel { "TunnelBear" } else { "KingBeetle" };
        for attempt in 1..=2 {
            self.boss_reset()?;
            self.ctl.report(format!("{key}: маршрут {attempt}/2"));
            if tunnel {
                if !self.enter_tunnel()? {
                    continue;
                }
            } else {
                self.run_script(&scripts::source(&self.cfg, "paths/gtf-blueflower")?, f)?;
                self.scaled_move(5000., &["d", "w"])?;
                self.scaled_move(4000., &["w"])?;
                self.input.send_string("{sc034 2}");
                self.wait(1000.)?;
            }
            if self
                .cfg
                .get_bool("Collect", &format!("{key}BabyCheck"), false)
            {
                self.ctl.report("Ожидание Baby Love");
                if !tunnel {
                    self.scaled_move(2000., &["s"])?;
                }
                self.wait(1500.)?;
                for _ in 0..30 {
                    if self.baby_love()? {
                        break;
                    }
                    self.wait(1000.)?;
                }
                if !tunnel {
                    self.scaled_move(1500., &["w"])?;
                    self.scaled_move(1500., &["a"])?;
                }
            }
            if tunnel {
                self.scaled_move(6000., &["s"])?;
                self.scaled_move(550., &["a"])?;
            } else {
                self.steps(&[(5., "d")])?;
                self.moving(200., &["space"], true)?;
                self.steps(&[(3., "d"), (5., "d w")])?;
                self.input.send_string("{sc033 2}");
                let mut inside = false;
                for _ in 0..5 {
                    self.wait(200.)?;
                    let frame = self.frame()?;
                    let area = walk::crop_frame(
                        &frame,
                        0,
                        frame.height as i32 / 2,
                        frame.width as usize,
                        frame.height as usize / 2,
                    );
                    if find(
                        &area,
                        self.assets.get("kingfloor").context("kingfloor")?,
                        0,
                        0,
                        0,
                        0,
                        10,
                    )
                    .is_some()
                    {
                        inside = true;
                        break;
                    }
                }
                if !inside {
                    continue;
                }
            }
            if !self.search_boss(250.)? {
                continue;
            }
            self.ctl.report(format!("Атака: {key}"));
            if if tunnel {
                self.fight_bear()?
            } else {
                self.fight_king()?
            } {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
