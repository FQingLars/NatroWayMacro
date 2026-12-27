use super::*;

// Keep the HUD, chat, avatar and hotbar out of the motion estimate.
type Pixel = [u8; 3];
fn pixel(f: &Frame, x: usize, y: usize) -> Pixel {
    let i = (y * f.width as usize + x) * 4;
    [f.data[i], f.data[i + 1], f.data[i + 2]]
}
pub(super) fn sample(f: &Frame) -> Vec<Pixel> {
    let mut out = Vec::with_capacity(960);
    for row in 0..24 {
        for col in 0..40 {
            let x = (2 * col + 1) * f.width as usize / 80;
            let y = (2 * row + 1) * f.height as usize / 48;
            out.push(pixel(f, x, y));
        }
    }
    out
}
fn stationary(a: &[Pixel], b: &[Pixel]) -> bool {
    let mut changes = 0;
    for row in 6..20 {
        for col in (6..17).chain(23..34) {
            let i = row * 40 + col;
            if (0..3).any(|c| a[i][c].abs_diff(b[i][c]) > 22) {
                changes += 1;
            }
        }
    }
    changes < 22
}

#[derive(Debug, PartialEq)]
pub(super) enum Issue {
    Stuck,
    Frozen,
}
#[derive(Default)]
pub(super) struct Motion {
    script: bool,
    last: Option<(u64, Vec<Pixel>)>,
    sampled_at: Option<Instant>,
    still: Option<Instant>,
    blocked: Option<Instant>,
}
impl Motion {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
    pub(super) fn script(&mut self, active: bool) {
        self.script = active;
        self.blocked = None;
    }
    pub(super) fn sample(&mut self, f: &Frame, now: Instant, walking: bool) -> Option<Issue> {
        if self.last.as_ref().is_some_and(|(seq, _)| *seq == f.seq) {
            return None;
        }
        if self
            .sampled_at
            .replace(now)
            .is_some_and(|t| now.duration_since(t) > Duration::from_secs(2))
        {
            self.still = None;
            self.blocked = None;
            self.last = None;
        }
        let current = sample(f);
        let previous = self.last.replace((f.seq, current))?.1;
        let current = &self.last.as_ref().unwrap().1;
        if current == &previous {
            self.blocked = None;
            let since = *self.still.get_or_insert(now);
            return (now.duration_since(since) >= Duration::from_secs(12)).then_some(Issue::Frozen);
        }
        self.still = None;
        if !self.script || !walking || !stationary(&previous, current) {
            self.blocked = None;
            return None;
        }
        // Short pushes against walls intentionally align several stock routes.
        let since = *self.blocked.get_or_insert(now);
        (now.duration_since(since) >= Duration::from_secs(3)).then_some(Issue::Stuck)
    }
}

const W: usize = 16;
const H: usize = 10;
// Low resolution chromaticity map of the surroundings at the end of gtf.
// Each cell averages 25 samples. No screenshot is persisted.
fn signature(f: &Frame) -> Vec<Pixel> {
    let mut cells = Vec::with_capacity(W * H);
    for y in 0..H {
        for x in 0..W {
            let mut sum = [0usize; 3];
            for j in 0..5 {
                for i in 0..5 {
                    let px = (x * 10 + 2 * i + 1) * f.width as usize / (10 * W);
                    let py = (y * 10 + 2 * j + 1 + 25) * f.height as usize / (15 * H);
                    let rgb = pixel(f, px, py);
                    for c in 0..3 {
                        sum[c] += rgb[c] as usize;
                    }
                }
            }
            let total = sum.iter().sum::<usize>().max(1);
            cells.push(sum.map(|v| (v * 255 / total) as u8));
        }
    }
    cells
}
fn similarity(a: &[Pixel], b: &[Pixel]) -> usize {
    let mut best = 0;
    for dy in 0..=2 {
        for dx in 0..=2 {
            let mut hits = 0;
            let mut total = 0;
            for y in 1..H - 1 {
                for x in 1..W - 1 {
                    if (6..10).contains(&x) && (3..7).contains(&y) {
                        continue;
                    }
                    let p = a[y * W + x];
                    let q = b[(y + dy - 1) * W + x + dx - 1];
                    let error = (0..3).map(|c| p[c].abs_diff(q[c]) as usize).sum::<usize>();
                    hits += usize::from(error <= 36);
                    total += 1;
                }
            }
            best = best.max(hits * 100 / total);
        }
    }
    best
}
impl Engine {
    pub(super) fn verify_arrival(&self, f: &FieldConfig) -> Result<()> {
        self.wait(400.)?;
        if self.visible("redcannon")? {
            return self.route_failure("Маршрут завершился у красной пушки");
        }
        self.set_shift_lock(false)?;
        let saved = self.cfg.get("Arrival", &f.name).filter(|s| !s.is_empty());
        let reference = saved
            .map(serde_json::from_str::<Vec<Pixel>>)
            .transpose()
            .context("Повреждён ориентир поля")?;
        let mut best = 0;
        let mut last = None;
        for _ in 0..4 {
            let frame = self.frame()?;
            if last != Some(frame.seq) && hud_offset(&frame, &self.assets).is_some() {
                last = Some(frame.seq);
                let view = signature(&frame);
                self.ctl.stats.lock().unwrap().arrival =
                    Some((f.name.clone(), serde_json::to_string(&view)?));
                let Some(reference) = reference.as_ref() else {
                    self.ctl.report(format!(
                        "{} · нет сохранённого ориентира, проверка по подсказкам",
                        f.name
                    ));
                    return Ok(());
                };
                ensure!(reference.len() == W * H, "Неверный размер ориентира поля");
                best = best.max(similarity(reference, &view));
                if best >= 60 {
                    self.ctl
                        .report(format!("{} · совпадение ориентира {best}%", f.name));
                    return Ok(());
                }
            }
            self.wait(250.)?;
        }
        if last.is_none() {
            return self.route_failure("Прибытие · не вижу HUD");
        }
        self.route_failure(&format!(
            "{} · совпадение {best}% · проверьте маршрут, угол камеры и масштаб",
            f.name
        ))
    }

    pub(super) fn check_placement(&self) -> Result<()> {
        if !matches!(
            self.cfg.get("Settings", "SprinklerType"),
            Some("Supreme" | "Basic")
        ) {
            return Ok(());
        }
        let icon = self.assets.get("standing").context("standing")?;
        for _ in 0..5 {
            self.wait(160.)?;
            let frame = self.frame()?;
            let area = walk::crop_frame(
                &frame,
                frame.width as i32 - 400,
                frame.height as i32 - 400,
                400,
                400,
            );
            if find(&area, icon, 0, 0, 0, 0, 25).is_some() {
                return self.route_failure("Спринклер · игра сообщает, что персонаж вне поля");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(color: Pixel) -> Frame {
        let [r, g, b] = color;
        Frame {
            width: 160,
            height: 120,
            data: [r, g, b, 255].repeat(160 * 120),
            seq: 0,
            captured_at: Instant::now(),
        }
    }

    #[test]
    fn static_game_requires_fresh_frames_and_a_long_timeout() {
        let mut m = Motion::default();
        let now = Instant::now();
        let mut f = frame([30, 60, 90]);
        m.script(true);
        for sec in 0..13 {
            f.seq = sec;
            assert_eq!(m.sample(&f, now + Duration::from_secs(sec), true), None);
        }
        assert_eq!(m.sample(&f, now + Duration::from_secs(13), true), None);
        f.seq += 1;
        assert_eq!(
            m.sample(&f, now + Duration::from_secs(14), true),
            Some(Issue::Frozen)
        );
        m.clear();
        assert_eq!(m.sample(&f, now + Duration::from_secs(15), true), None);
    }

    #[test]
    fn wall_push_ignores_hud_activity_but_resets_on_motion_and_release() {
        let now = Instant::now();
        let mut m = Motion::default();
        m.script(true);
        for sec in 0..=10 {
            let mut f = frame(if sec < 3 { [30, 60, 90] } else { [90, 110, 40] });
            f.seq = sec;
            f.data[(2 * 160 + 2) * 4] = sec as u8;
            let issue = m.sample(&f, now + Duration::from_secs(sec), sec != 6);
            assert_eq!(issue, (sec == 10).then_some(Issue::Stuck));
        }
    }

    #[test]
    fn observation_gap_is_not_a_freeze() {
        let mut m = Motion::default();
        let now = Instant::now();
        let mut f = frame([60, 60, 90]);
        for sec in [0, 1, 25, 26] {
            f.seq = sec;
            assert_eq!(m.sample(&f, now + Duration::from_secs(sec), false), None);
        }
    }

    #[test]
    fn field_signature_ignores_brightness_and_small_translation() {
        let day = signature(&frame([160, 100, 10]));
        let night = signature(&frame([80, 50, 5]));
        let other = signature(&frame([10, 60, 190]));
        assert_eq!(similarity(&day, &night), 100);
        assert_eq!(similarity(&day, &other), 0);
        let mut pattern = day.clone();
        for y in 0..H {
            for x in (0..W).step_by(2) {
                pattern[y * W + x] = other[0];
            }
        }
        let mut shifted = pattern.clone();
        shifted.rotate_left(1);
        assert_eq!(similarity(&pattern, &shifted), 100);
    }
}
