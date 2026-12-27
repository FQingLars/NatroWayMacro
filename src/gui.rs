use crate::{
    config::{self, Config},
    engine::{self, Control},
};
use anyhow::{bail, Context, Result};
use eframe::egui;
use std::{
    os::unix::net::UnixDatagram,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

const FIELDS: &[&str] = &[
    "None",
    "Bamboo",
    "Blue Flower",
    "Cactus",
    "Clover",
    "Coconut",
    "Dandelion",
    "Mountain Top",
    "Mushroom",
    "Pepper",
    "Pine Tree",
    "Pineapple",
    "Pumpkin",
    "Rose",
    "Spider",
    "Strawberry",
    "Stump",
    "Sunflower",
];
fn patterns(cfg: &Config) -> Vec<String> {
    let mut list = vec![
        "Auryn",
        "CornerXSnake",
        "Diamonds",
        "e_lol",
        "Fork",
        "Lines",
        "Slimline",
        "Snake",
        "Squares",
        "Stationary",
        "SuperCat",
        "XSnake",
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    if let Some(settings) = cfg.path.parent() {
        for dir in [
            settings.join("imported"),
            settings.parent().unwrap_or(settings).join("patterns"),
        ] {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if !path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("ahk") || ext.eq_ignore_ascii_case("json")
                }) {
                    continue;
                }
                let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let lower = name.to_lowercase();
                if !matches!(
                    lower.as_str(),
                    "patterns" | "patternhashes" | "paths" | "pathhashes"
                ) && !lower.starts_with("gt")
                    && !lower.starts_with("wf-")
                    && !list.iter().any(|v| v.eq_ignore_ascii_case(name))
                {
                    list.push(name.to_owned());
                }
            }
        }
    }
    list.sort_by_key(|s| s.to_lowercase());
    list
}

struct Editor<'a> {
    cfg: &'a mut Config,
    section: &'static str,
    slot: usize,
}
impl Editor<'_> {
    fn key(&self, name: &str) -> String {
        if self.slot == 0 {
            name.to_owned()
        } else {
            config::gather_key(name, self.slot)
        }
    }
    fn choice(&mut self, ui: &mut egui::Ui, name: &str, items: &[&str], width: f32) {
        let key = self.key(name);
        let old = self.cfg.get_or(self.section, &key, "");
        let mut value = old.as_str();
        egui::ComboBox::from_id_salt(&key)
            .width(width)
            .selected_text(&old)
            .show_ui(ui, |ui| {
                for &item in items {
                    ui.selectable_value(&mut value, item, item);
                }
            });
        if value != old {
            if name == "FieldName" {
                crate::field_defaults::apply(self.cfg, self.slot, value);
            } else {
                self.cfg.set(self.section, &key, value);
            }
        }
    }
    fn flag(&mut self, ui: &mut egui::Ui, name: &str, label: &str) {
        let key = self.key(name);
        let mut value = self.cfg.get_bool(self.section, &key, false);
        if ui.checkbox(&mut value, label).changed() {
            self.cfg
                .set(self.section, &key, if value { "1" } else { "0" });
        }
    }
    fn number(&mut self, ui: &mut egui::Ui, name: &str, min: f64, max: f64, suffix: &str) {
        let key = self.key(name);
        let mut n = self.cfg.get_f64(self.section, &key, min);
        let decimals = if matches!(
            name,
            "MoveSpeedNum" | "UntilMins" | "AutoFieldBoostRefresh" | "AFBHoursLimit"
        ) {
            2
        } else {
            0
        };
        if ui
            .add(
                egui::DragValue::new(&mut n)
                    .speed(if decimals == 0 { 0.12 } else { 0.05 })
                    .range(min..=max)
                    .clamp_existing_to_range(false)
                    .max_decimals(decimals)
                    .suffix(suffix),
            )
            .on_hover_text("Потяните мышью или нажмите для ввода числа")
            .changed()
        {
            self.cfg
                .set(self.section, &key, format!("{:.*}", decimals, n));
        }
    }
}

fn gather(ui: &mut egui::Ui, cfg: &mut Config, patterns: &[String]) {
    let names = patterns.iter().map(String::as_str).collect::<Vec<_>>();
    egui::Grid::new("rotation")
        .striped(true)
        .spacing([12., 8.])
        .show(ui, |ui| {
            for (title, details) in [
                ("Gathering", "Field rotation"),
                ("Pattern", "Shape"),
                ("Until", "Mins"),
                ("Sprinkler", "Start location"),
            ] {
                ui.vertical(|ui| {
                    ui.strong(title);
                    ui.horizontal(|ui| {
                        let start = ui.cursor().min.x;
                        ui.small(details);
                        if title == "Pattern" {
                            ui.add_space((start + 130. - ui.cursor().min.x).max(0.));
                            ui.small("Length");
                            ui.add_space((start + 192. - ui.cursor().min.x).max(0.));
                            ui.small("Width");
                        } else if title == "Until" {
                            ui.small("Pack %");
                        }
                    });
                });
            }
            ui.end_row();
            for slot in 1..=3 {
                let mut ed = Editor {
                    cfg,
                    section: "Gather",
                    slot,
                };
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!("{slot}:"));
                        ed.choice(ui, "FieldName", FIELDS, 125.);
                    });
                    ui.add_enabled_ui(
                        !ed.cfg.field_slot(slot).name.eq_ignore_ascii_case("none"),
                        |ui| {
                            let field=ed.cfg.field_slot(slot);
                            ui.add_enabled_ui(ed.cfg.get("Settings","SprinklerType")==Some("Supreme") && !field.pattern.eq_ignore_ascii_case("Stationary"),|ui|{
                                ed.flag(ui, "DriftCheck", "Drift compensation");
                            }).response.on_hover_text("После паттерна ищет Supreme Saturator и идёт к нему. Нужен видимый спринклер и вид сверху. Для Stationary отключено.");
                            ui.horizontal(|ui|{
                                if ui.small_button("Save").on_hover_text("Сохранить параметры поля для всех слотов, Quests и Planters").clicked(){
                                    crate::field_defaults::save(ed.cfg,slot);
                                }
                                if ui.small_button("Load").on_hover_text("Вернуть сохранённые параметры поля или стандартные, если сохранения нет").clicked(){
                                    crate::field_defaults::apply(ed.cfg,slot,&field.name);
                                }
                                if ed.cfg.get(&format!("Field:{}",field.name),"pattern").is_some(){ui.small("Saved");}
                                if ed.cfg.get("Arrival",&field.name).is_some_and(|s|!s.is_empty()) && ui.small_button("×").on_hover_text("Удалить ориентир поля, сохранённый в Status").clicked(){
                                    ed.cfg.set("Arrival",&field.name,"");
                                }
                            });
                        },
                    );
                });
                let enabled = !ed.cfg.field_slot(slot).name.eq_ignore_ascii_case("none");
                ui.add_enabled_ui(enabled, |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ed.choice(ui, "FieldPattern", &names, 130.);
                            ed.choice(ui, "FieldPatternSize", &["XS", "S", "M", "L", "XL"], 54.);
                            ed.number(ui, "PatternReps", 1., 9., "");
                        });
                        ui.horizontal(|ui| {
                            ed.flag(ui, "PatternShift", "Shift-Lock");
                            ui.label("Invert:");
                            ed.flag(ui, "PatternInvertFB", "F/B");
                            ed.flag(ui, "PatternInvertLR", "L/R");
                        });
                        ui.horizontal(|ui| {
                            ui.label("Rotate camera:");
                            ed.choice(ui, "RotateDirection", &["None", "Left", "Right"], 82.);
                            ui.add_enabled_ui(
                                ed.cfg.field_slot(slot).rotate_direction != "None",
                                |ui| ed.number(ui, "RotateTimes", 1., 4., "×"),
                            );
                        });
                    });
                });
                ui.add_enabled_ui(enabled, |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ed.number(ui, "UntilMins", 0.01, 9999., "");
                            ed.number(ui, "UntilPack", 0., 100., " %");
                        });
                        ui.label("To hive by:");
                        ed.choice(ui, "ReturnType", &["Walk", "Reset"], 112.);
                    });
                });
                ui.add_enabled_ui(enabled, |ui| {
                    ui.vertical(|ui| {
                        ed.choice(
                            ui,
                            "SprinklerLoc",
                            &[
                                "Center",
                                "Upper Left",
                                "Upper",
                                "Upper Right",
                                "Left",
                                "Right",
                                "Lower Left",
                                "Lower",
                                "Lower Right",
                            ],
                            122.,
                        );
                        ui.label("Distance:");
                        ui.add_enabled_ui(
                            !ed.cfg
                                .field_slot(slot)
                                .sprinkler_loc
                                .eq_ignore_ascii_case("center"),
                            |ui| ed.number(ui, "SprinklerDist", 1., 10., " / 10"),
                        );
                    });
                });
                ui.end_row();
            }
        });
}

#[test]
fn rotation_fits_default_window() {
    let ctx = egui::Context::default();
    let mut cfg = Config::default();
    cfg.ensure_defaults();
    let list = patterns(&cfg);
    let mut size = egui::Vec2::ZERO;
    for _ in 0..4 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 420.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    size = egui::ScrollArea::both()
                        .show(ui, |ui| gather(ui, &mut cfg, &list))
                        .content_size;
                });
            },
        );
    }
    assert!(!cfg.dirty);
    assert!(size.x <= 784. && size.y <= 310., "Gather size {size:?}");
}

#[test]
fn tabs_keep_controls_visible() {
    let ctx = egui::Context::default();
    let mut cfg = Config::default();
    cfg.ensure_defaults();
    let mut app = App {
        patterns: patterns(&cfg),
        cfg,
        ctl: Default::default(),
        worker: None,
        tab: 0,
        log: Default::default(),
        reverse: true,
        match_options: false,
        season_days: 30,
        rx: mpsc::channel().1,
        hotkeys: "Portal: start F1 · pause F2 · stop F3".into(),
        socket: UnixDatagram::unbound().unwrap(),
    };
    for (tab, expected) in [
        "Sunflower",
        "Wealth Clock",
        "Session stats",
        "Move speed",
        "Field Boosters",
        "Bug Run",
        "Manual Planters",
        "Allowed fields",
        "Auto reconnect",
        "Polar Bear",
    ]
    .iter()
    .enumerate()
    {
        app.tab = if tab >= 8 { tab - 1 } else { tab.min(6) };
        if tab == 6 {
            app.cfg.set("Planters", "PlanterMode", "1");
            app.cfg.set("Planters", "PlanterField1", "Rose");
            app.cfg.set("Planters", "MPlanterHold1", "1");
        }
        if tab == 7 {
            app.cfg.set("Planters", "PlanterMode", "2");
        }
        let mut visible = Vec::new();
        for _ in 0..4 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 420.),
                    )),
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            visible.clear();
            for shape in out.shapes {
                if let egui::Shape::Text(t) = shape.shape {
                    if shape.clip_rect.contains(t.pos) {
                        visible.push(t.galley.text().to_owned());
                    }
                }
            }
        }
        if tab == 1 || tab == 6 {
            for label in if tab == 1 {
                [
                    "Blender",
                    "Sticker Printer",
                    "Wind Shrine",
                    "Winter MM",
                    "Options…",
                ]
            } else {
                ["Held", "Harvest now", "Puff Mode", "G", "F"]
            } {
                assert!(visible.iter().any(|s| s.contains(label)), "{label} missing");
            }
        }
        if tab == 3 {
            assert!(visible.iter().any(|v| v.contains("Zoom with mouse wheel")));
        }
        if tab == 4 {
            for label in [
                "Auto Field Boost",
                "Sticker Stack",
                "Voucher",
                "Hotbar",
                "Sunflower",
                "Coconut",
                "Glitter",
            ] {
                assert!(visible.iter().any(|v| v.contains(label)), "{label} missing");
            }
        }
        if tab == 5 {
            assert!(visible.iter().any(|v| v.contains("Retry")));
            for (_, label, _) in engine::bosses::LIST {
                assert!(visible.iter().any(|v| v.contains(label)), "missing {label}");
            }
        }
        for s in [*expected, "Start (F1)", "Pause (F2)", "Stop (F3)"] {
            assert!(
                visible.iter().any(|v| v.contains(s)),
                "{s} missing on tab {tab}: {visible:?}"
            );
        }
    }
}

fn socket_path() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").context("Missing XDG_RUNTIME_DIR")?)
            .join("natro-waymacro.sock"),
    )
}
pub fn send(cmd: &str) -> Result<()> {
    UnixDatagram::unbound()?
        .send_to(cmd.as_bytes(), socket_path()?)
        .context("Open NatroWaymacro first")?;
    Ok(())
}
fn listen() -> Result<UnixDatagram> {
    let path = socket_path()?;
    if path.exists() {
        match UnixDatagram::unbound()?.connect(&path) {
            Ok(()) => bail!("NatroWaymacro already running"),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                std::fs::remove_file(&path)?
            }
            Err(e) => return Err(e.into()),
        }
    }
    let sock = UnixDatagram::bind(path)?;
    sock.set_nonblocking(true)?;
    Ok(sock)
}
async fn shortcuts(cfg: Config, tx: Sender<String>) -> Result<()> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures_util::StreamExt;
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let keys = [
        ("start", "StartHotkey"),
        ("pause", "PauseHotkey"),
        ("stop", "StopHotkey"),
    ]
    .map(|(id, k)| {
        NewShortcut::new(id, format!("NatroWaymacro: {id}"))
            .preferred_trigger(cfg.get("Settings", k))
    });
    let mut events = portal.receive_activated().await?;
    let bound = portal
        .bind_shortcuts(&session, &keys, None, Default::default())
        .await?
        .response()?;
    tx.send(format!(
        "Portal: {}",
        bound
            .shortcuts()
            .iter()
            .map(|k| format!("{} {}", k.id(), k.trigger_description()))
            .collect::<Vec<_>>()
            .join(" · ")
    ))?;
    while let Some(ev) = events.next().await {
        tx.send(ev.shortcut_id().to_string())?;
    }
    session.close().await?;
    Ok(())
}
struct App {
    cfg: Config,
    ctl: Control,
    worker: Option<JoinHandle<Result<()>>>,
    tab: usize,
    patterns: Vec<String>,
    log: std::collections::VecDeque<String>,
    reverse: bool,
    match_options: bool,
    season_days: i64,
    rx: Receiver<String>,
    hotkeys: String,
    socket: UnixDatagram,
}
impl App {
    fn draw(&mut self, ctx: &egui::Context) {
        let running = self.worker.is_some();
        for status in self.ctl.take_reports() {
            if status.is_empty() || self.log.back() == Some(&status) {
                continue;
            }
            if self.log.len() >= 200 {
                self.log.pop_front();
            }
            self.log.push_back(status);
        }
        let status = self.log.back().cloned().unwrap_or_default();
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(9., 6.);
                for (i, name) in [
                    "Gather",
                    "Collect",
                    "Status",
                    "Settings",
                    "Boost",
                    "Kill",
                    "Planters",
                    "Reconnect",
                    "Quests",
                ]
                .iter()
                .enumerate()
                {
                    ui.selectable_value(&mut self.tab, i, *name);
                }
            });
        });
        egui::TopBottomPanel::bottom("controls").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Status:");
                ui.add(
                    egui::Label::new(if status.is_empty() {
                        "Готово"
                    } else {
                        &status
                    })
                    .truncate(),
                )
                .on_hover_text(&status);
            });
            ui.horizontal(|ui| {
                let paused = self.ctl.pause.is_cancelled();
                for (cmd, label, key, enabled) in [
                    ("start", "Start", "StartHotkey", !running),
                    (
                        "pause",
                        if paused { "Resume" } else { "Pause" },
                        "PauseHotkey",
                        running,
                    ),
                    ("stop", "Stop", "StopHotkey", running),
                ] {
                    let label = if self.hotkeys.starts_with("Portal:") {
                        format!("{label} ({})", self.cfg.get_or("Settings", key, ""))
                    } else {
                        label.to_owned()
                    };
                    if ui
                        .add_enabled(
                            enabled,
                            egui::Button::new(label).min_size(egui::vec2(98., 26.)),
                        )
                        .on_hover_text(&self.hotkeys)
                        .clicked()
                    {
                        self.action(cmd);
                    }
                }
                ui.separator();
                if self.hotkeys.starts_with("Глобальные") {
                    ui.small("Без глобальных клавиш · --start / --pause / --stop")
                        .on_hover_text(&self.hotkeys);
                } else {
                    ui.small("Ввод в активное окно. Держите Sober в фокусе.");
                }
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::both().id_salt(self.tab).show(ui, |ui| {
                ui.set_min_width(590.);
                if self.tab == 2 {
                    self.status_tab(ui);
                    return;
                }
                if self.tab == 6 && self.cfg.get_int("Planters", "PlanterMode", 0) == 1 {
                    if !running {
                        Self::harvest_controls(ui, &mut self.cfg);
                    } else if self.ctl.pause.is_cancelled() {
                        if let Some(cfg) = self.ctl.paused_profile.lock().unwrap().as_mut() {
                            Self::harvest_controls(ui, cfg);
                        }
                    } else {
                        ui.small("Pause to view current slots and queue a harvest.");
                    }
                }
                ui.add_enabled_ui(!running, |ui| match self.tab {
                    0 => gather(ui, &mut self.cfg, &self.patterns),
                    1 => self.collect_tab(ui),
                    4 => self.boost_tab(ui),
                    5 => self.kill_tab(ui),
                    6 => self.planter_tab(ui),
                    7 => self.reconnect_tab(ui),
                    8 => self.quests_tab(ui),
                    _ => self.settings_tab(ui),
                });
            });
        });
        if !running && self.cfg.dirty && !ctx.input(|i| i.pointer.any_down()) {
            if let Err(e) = self.cfg.write() {
                self.ctl.report(format!("Ошибка сохранения: {e}"));
            }
        }
    }

    fn status_tab(&mut self, ui: &mut egui::Ui) {
        ui.columns(2, |cols| {
            cols[0].group(|ui| {
                ui.horizontal(|ui| {
                    ui.strong("Status Log");
                    ui.checkbox(&mut self.reverse, "Reverse order");
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(225.)
                    .stick_to_bottom(!self.reverse)
                    .show(ui, |ui| {
                        if self.log.is_empty() {
                            ui.weak("Событий пока нет");
                        }
                        for i in 0..self.log.len() {
                            ui.label(
                                &self.log[if self.reverse {
                                    self.log.len() - 1 - i
                                } else {
                                    i
                                }],
                            );
                        }
                    });
            });
            cols[1].group(|ui| {
                ui.strong("Session stats");
                ui.separator();
                let stats = self.ctl.stats.lock().unwrap();
                if let Some((field,view))=&stats.arrival{
                    ui.horizontal(|ui|{
                        ui.label(format!("Arrival: {field}"));
                        if ui.add_enabled(self.worker.is_none(),egui::Button::new("Remember"))
                            .on_hover_text("После Stop: запомнить последний вид сразу после маршрута, до установки спринклера. Сохраняйте только проверенные выезды.")
                            .clicked(){
                            self.cfg.set("Arrival",field,view.clone());
                            self.ctl.report(format!("Сохранён ориентир · {field}"));
                        }
                    });
                }
                let time = |d: Duration| {
                    format!(
                        "{:02}:{:02}:{:02}",
                        d.as_secs() / 3600,
                        d.as_secs() / 60 % 60,
                        d.as_secs() % 60
                    )
                };
                egui::Grid::new("stats").striped(true).show(ui, |ui| {
                    for (label, v) in [
                        ("Gather cycles", stats.fields.to_string()),
                        ("Gather time", time(stats.gather)),
                        ("Convert time", time(stats.convert)),
                        ("Collect · E pressed", stats.collected.to_string()),
                        ("Collect · missed", stats.missed.to_string()),
                        ("Boss kills", stats.bosses.to_string()),
                        ("Recoveries", stats.recoveries.to_string()),
                        ("Reconnects", stats.reconnects.to_string()),
                    ] {
                        ui.label(label);
                        ui.monospace(v);
                        ui.end_row();
                    }
                });
            });
            cols[1].label(&self.hotkeys);
        });
    }

    fn boost_tab(&mut self, ui: &mut egui::Ui) {
        let mut ed = Editor {
            cfg: &mut self.cfg,
            section: "Boost",
            slot: 0,
        };
        let was_chasing = ed.cfg.get_bool("Boost", "BoostChaserCheck", false);
        let was_auto = ed.cfg.get_bool("Boost", "AutoFieldBoostActive", false);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(276.);
                ui.group(|ui| {
                    ui.strong("Field Boosters");
                    ui.horizontal(|ui| {
                        for i in 1..=3 {
                            ed.choice(
                                ui,
                                &format!("FieldBooster{i}"),
                                &["None", "Red", "Blue", "Mountain"],
                                78.,
                            );
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Minimum interval");
                        ed.number(ui, "FieldBoosterMins", 0., 60., " min");
                    });
                });
                ed.flag(ui, "BoostChaserCheck", "Gather in boosted field");
                if !was_chasing && ed.cfg.get_bool("Boost", "BoostChaserCheck", false) {
                    ed.cfg.set("Boost", "AutoFieldBoostActive", "0");
                }
                ui.add_enabled_ui(ed.cfg.get_bool("Boost", "BoostChaserCheck", false), |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        for (name, fields) in engine::BOOSTERS {
                            ui.vertical(|ui| {
                                ui.set_width(87.);
                                ui.strong(name);
                                for field in fields {
                                    ed.flag(
                                        ui,
                                        &format!("{}BoosterCheck", field.replace(' ', "")),
                                        field,
                                    );
                                }
                                if name == "Blue" {
                                    ed.flag(ui, "CoconutBoosterCheck", "Coconut");
                                } else if name == "Red" {
                                    ed.flag(ui, "MountainTopBoosterCheck", "Mtn Top");
                                }
                            });
                        }
                    });
                });
            });
            ui.vertical(|ui| {
                ui.set_width(245.);
                ui.group(|ui| {
                    ed.flag(ui, "AutoFieldBoostActive", "Auto Field Boost");
                    if !was_auto && ed.cfg.get_bool("Boost", "AutoFieldBoostActive", false) {
                        ed.cfg.set("Boost", "BoostChaserCheck", "0");
                        for key in ["AFBdiceUsed", "AFBglitterUsed"] {
                            ed.cfg.set("Boost", key, "0");
                        }
                    }
                    ui.horizontal(|ui| {
                        ed.flag(ui, "AFBFieldEnable", "Booster");
                        ui.label("Refresh");
                        ed.number(ui, "AutoFieldBoostRefresh", 8., 15., " min");
                    });
                    for item in ["Dice", "Glitter"] {
                        ui.horizontal(|ui| {
                            ed.flag(ui, &format!("AFB{item}Enable"), item);
                            ed.choice(
                                ui,
                                &format!("AFB{item}Hotbar"),
                                &["None", "2", "3", "4", "5", "6", "7"],
                                48.,
                            );
                            ed.flag(ui, &format!("AFB{item}LimitEnable"), "Max");
                            ed.number(ui, &format!("AFB{item}Limit"), 1., 9999., "");
                        });
                    }
                    ui.horizontal(|ui| {
                        ed.flag(ui, "AFBHoursLimitEnable", "Time limit");
                        ed.number(ui, "AFBHoursLimit", 0.01, 999., " h");
                    });
                    ui.small(format!(
                        "Used: {} Dice · {} Glitter",
                        ed.cfg.get_int("Boost", "AFBdiceUsed", 0),
                        ed.cfg.get_int("Boost", "AFBglitterUsed", 0)
                    ));
                });
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ed.flag(ui, "StickerStackCheck", "Sticker Stack");
                        ed.choice(
                            ui,
                            "StickerStackItem",
                            &["Tickets", "Sticker", "Sticker+Tickets"],
                            111.,
                        );
                    });
                    ui.horizontal(|ui| {
                        ed.flag(ui, "StickerStackMode", "Fixed timer");
                        ed.number(ui, "StickerStackTimer", 900., 86400., " s");
                    });
                    ui.horizontal(|ui| {
                        ed.flag(ui, "StickerStackHive", "Hive skin");
                        ed.flag(ui, "StickerStackCub", "Cub");
                        ed.flag(ui, "StickerStackVoucher", "Voucher");
                    });
                });
            });
            ui.vertical(|ui| {
                ui.set_width(221.);
                ui.group(|ui| {
                    ui.strong("Hotbar · mode / interval");
                    for n in 2..=7 {
                        ui.horizontal(|ui| {
                            ui.label(n.to_string());
                            let k = format!("HotbarWhile{n}");
                            ed.choice(
                                ui,
                                &k,
                                &[
                                    "Never",
                                    "Always",
                                    "At Hive",
                                    "Gathering",
                                    "Attacking",
                                    "GatherStart",
                                    "Microconverter",
                                    "Whirligig",
                                    "Enzymes",
                                    "Snowflake",
                                ],
                                114.,
                            );
                            ed.number(ui, &format!("HotbarTime{n}"), 0., 86400., " s");
                        });
                        if ed.cfg.get("Boost", &format!("HotbarWhile{n}")) == Some("Snowflake") {
                            ui.horizontal(|ui| {
                                ui.label("Snowflake max");
                                ed.number(ui, &format!("HotbarMax{n}"), 0., 100., "%");
                            });
                        }
                    }
                });
                ui.small(
                    "Dice / Glitter: use separate slots set to Never. Check items before Start.",
                );
                if engine::boost::conflict(ed.cfg) {
                    ui.colored_label(
                        egui::Color32::DARK_RED,
                        "Slot conflict: auto items blocked.",
                    );
                }
                if ed.cfg.get_bool("Boost", "StickerStackCheck", false) {
                    ui.small("Sticker Stack spends tickets or donates selected items.");
                }
            });
        });
    }
    fn plus_tab(&mut self, ui: &mut egui::Ui) {
        use engine::planters::{item_id, ITEMS, PRIORITIES};
        let mut ed = Editor {
            cfg: &mut self.cfg,
            section: "Planters",
            slot: 0,
        };
        ui.horizontal(|ui| {
            ui.label("Harvest");
            let mut mode = if ed.cfg.get_bool("Planters", "HarvestFullGrown", false) {
                2
            } else if ed
                .cfg
                .get_bool("Planters", "AutomaticHarvestInterval", false)
            {
                1
            } else {
                0
            };
            let before = mode;
            for (i, label) in ["Timed", "Auto", "Full"].iter().enumerate() {
                ui.selectable_value(&mut mode, i, *label);
            }
            if before != mode {
                ed.cfg.set(
                    "Planters",
                    "AutomaticHarvestInterval",
                    if mode == 1 { "1" } else { "0" },
                );
                ed.cfg.set(
                    "Planters",
                    "HarvestFullGrown",
                    if mode == 2 { "1" } else { "0" },
                );
            }
            ui.add_enabled_ui(mode == 0, |ui| {
                ed.number(ui, "HarvestInterval", 1., 99., " h")
            });
            ui.label("Max");
            ed.number(ui, "MaxAllowedPlanters", 0., 3., "");
            ed.flag(ui, "GatherPlanterLoot", "Gather loot");
            ed.flag(ui, "ConvertFullBagHarvest", "Convert ≥95%");
            ed.flag(ui, "GatherFieldSipping", "Sip in Gather field");
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.strong("Nectar priority · minimum");
                ui.horizontal(|ui| {
                    for (preset, order) in [
                        ("Blue", [0, 1, 2, 3, 4]),
                        ("Red", [4, 3, 1, 2, 0]),
                        ("White", [2, 1, 3, 0, 4]),
                    ] {
                        if ui
                            .button(preset)
                            .on_hover_text("Reset nectar priorities, minimums and allowed fields")
                            .clicked()
                        {
                            ed.cfg.set("Planters", "nPreset", preset);
                            for &field in &FIELDS[1..] {
                                let allowed = match field {
                                    "Bamboo" => preset != "Blue",
                                    "Pumpkin" => preset == "Red",
                                    "Clover" => preset != "Red",
                                    "Mountain Top" | "Coconut" | "Stump" | "Mushroom" => false,
                                    _ => true,
                                };
                                ed.cfg.set(
                                    "Planters",
                                    &format!("{}FieldCheck", field.replace(' ', "")),
                                    if allowed { "1" } else { "0" },
                                );
                            }
                            for (i, n) in order.iter().enumerate() {
                                ed.cfg.set(
                                    "Planters",
                                    &format!("n{}priority", i + 1),
                                    PRIORITIES[*n],
                                );
                                ed.cfg.set(
                                    "Planters",
                                    &format!("n{}minPercent", i + 1),
                                    ["70", "80", "80", "80", "40"][i],
                                );
                            }
                        }
                    }
                });
                for i in 1..=5 {
                    ui.horizontal(|ui| {
                        ui.label(i.to_string());
                        let k = format!("n{i}priority");
                        let old = ed.cfg.get_or("Planters", &k, "None");
                        ed.choice(ui, &k, PRIORITIES, 108.);
                        let new = ed.cfg.get_or("Planters", &k, "None");
                        if old != new && new != "None" {
                            for j in 1..=5 {
                                let other = format!("n{j}priority");
                                if i != j && ed.cfg.get("Planters", &other) == Some(&new) {
                                    ed.cfg.set("Planters", &other, &old);
                                }
                            }
                        }
                        let min = format!("n{i}minPercent");
                        let before = ed.cfg.get_or("Planters", &min, "");
                        ed.number(ui, &min, 0., 100., "%");
                        if old != new || ed.cfg.get_or("Planters", &min, "") != before {
                            ed.cfg.set("Planters", "nPreset", "Custom");
                        }
                    });
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.strong("Allowed planters");
                egui::Grid::new("plus_items").show(ui, |ui| {
                    for pair in ITEMS[1..].chunks(2) {
                        for item in pair {
                            ed.flag(ui, &format!("{}Check", item_id(item)), item);
                        }
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.strong("Allowed fields");
                egui::Grid::new("plus_fields").show(ui, |ui| {
                    for pair in FIELDS[1..].chunks(2) {
                        for field in pair {
                            ed.flag(ui, &format!("{}FieldCheck", field.replace(' ', "")), field);
                        }
                        ui.end_row();
                    }
                });
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            for s in 1..=3 {
                let field = ed
                    .cfg
                    .get_or("Planters", &format!("PlanterField{s}"), "None");
                let item = ed
                    .cfg
                    .get_or("Planters", &format!("PlanterName{s}"), "None");
                ui.label(format!("{s} · {field} · {item}"));
                ui.separator();
            }
        });
    }
    fn harvest_controls(ui: &mut egui::Ui, cfg: &mut Config) {
        ui.horizontal(|ui| {
            for s in 1..=3 {
                let key = format!("PlanterHarvestNow{s}");
                let field = cfg
                    .get("Planters", &format!("PlanterField{s}"))
                    .unwrap_or("None");
                let held = cfg.get_bool("Planters", &format!("MPlanterHold{s}"), false);
                let queued = cfg.get_bool("Planters", &key, false);
                let occupied = !matches!(field, "" | "None");
                ui.label(format!(
                    "{s} · {field}{}",
                    if held { " · Held" } else { "" }
                ));
                ui.add_enabled_ui(occupied, |ui| {
                    if ui
                        .button(if queued {
                            "Cancel harvest"
                        } else {
                            "Harvest now"
                        })
                        .on_hover_text(
                            "Next Planter pass, even before maturity. Start or resume to run.",
                        )
                        .clicked()
                    {
                        cfg.set("Planters", &key, if queued { "0" } else { "1" });
                    }
                });
            }
        });
    }
    fn planter_tab(&mut self, ui: &mut egui::Ui) {
        let mut mode = self.cfg.get_int("Planters", "PlanterMode", 0);
        ui.horizontal(|ui| {
            for (i, label) in ["Off", "Manual Planters", "Planters+"].iter().enumerate() {
                if ui.selectable_value(&mut mode, i as i64, *label).changed() {
                    self.cfg.set("Planters", "PlanterMode", mode.to_string());
                }
            }
            if mode == 2 {
                Editor {
                    cfg: &mut self.cfg,
                    section: "Planters",
                    slot: 0,
                }
                .flag(
                    ui,
                    "GotoPlanterField",
                    "Gather in planter field (overrides Gather)",
                );
                return;
            }
            Editor {
                cfg: &mut self.cfg,
                section: "General",
                slot: 0,
            }
            .choice(ui, "MHarvestInterval", engine::planters::TIMES, 92.);
            Editor {
                cfg: &mut self.cfg,
                section: "Planters",
                slot: 0,
            }
            .flag(ui, "MGatherPlanterLoot", "Gather loot");
            let mut ed = Editor {
                cfg: &mut self.cfg,
                section: "Planters",
                slot: 0,
            };
            ed.flag(ui, "MPlanterGatherA", "Gather in slots");
            for i in 1..=3 {
                ed.flag(ui, &format!("MPlanterGather{i}"), &i.to_string());
            }
        });
        if mode == 2 {
            return self.plus_tab(ui);
        }
        ui.horizontal(|ui| {
            let mut ed = Editor {
                cfg: &mut self.cfg,
                section: "Planters",
                slot: 0,
            };
            ed.flag(ui, "MPuffModeA", "Puff Mode · hold slots");
            ui.add_enabled_ui(ed.cfg.get_bool("Planters", "MPuffModeA", false), |ui| {
                for s in 1..=3 {
                    ed.flag(ui, &format!("MPuffMode{s}"), &s.to_string());
                }
            });
            ui.small(
                "F = Full (otherwise timed)   G = use Glitter   ·   Empty row 1 disables a slot.",
            );
        });
        egui::Grid::new("planter_slots")
            .striped(true)
            .spacing([6., 3.])
            .show(ui, |ui| {
                ui.label("#");
                let slots = ["Slot 1", "Slot 2", "Slot 3"];
                for section in slots {
                    ui.strong(format!("{section} · Planter / Field"));
                }
                ui.end_row();
                for cycle in 1..=9 {
                    ui.label(cycle.to_string());
                    for (i, section) in slots.iter().enumerate() {
                        let mut ed = Editor {
                            cfg: &mut self.cfg,
                            section,
                            slot: 0,
                        };
                        let prefix = format!("MSlot{}Cycle{cycle}", i + 1);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.;
                            ed.choice(
                                ui,
                                &format!("{prefix}Planter"),
                                engine::planters::ITEMS,
                                82.,
                            );
                            ed.choice(ui, &format!("{prefix}Field"), FIELDS, 82.);
                            let key = format!("{prefix}AutoFull");
                            let mut full = ed.cfg.get(section, &key) == Some("Full");
                            if ui
                                .checkbox(&mut full, "F")
                                .on_hover_text("Full: wait for maturity")
                                .changed()
                            {
                                ed.cfg
                                    .set(section, &key, if full { "Full" } else { "Timed" });
                            }
                            ed.flag(ui, &format!("{prefix}Glitter"), "G");
                        });
                    }
                    ui.end_row();
                }
            });
    }
    fn kill_tab(&mut self, ui: &mut egui::Ui) {
        let mut ed = Editor {
            cfg: &mut self.cfg,
            section: "Collect",
            slot: 0,
        };
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ed.flag(ui, "StingerCheck", "Kill Vicious Bee");
                ui.add_enabled_ui(ed.cfg.get_bool("Collect", "StingerCheck", false), |ui| {
                    ed.flag(ui, "StingerDailyBonusCheck", "Only Daily Bonus");
                });
                ui.label(format!(
                    "Total kills: {}",
                    self.ctl
                        .stats
                        .lock()
                        .unwrap()
                        .vicious_kills
                        .unwrap_or_else(|| ed.cfg.get_int("Status", "TotalViciousKills", 0))
                ));
            });
            ui.add_enabled_ui(ed.cfg.get_bool("Collect", "StingerCheck", false), |ui| {
                ui.horizontal(|ui| {
                    for (key, label) in [
                        ("StingerCloverCheck", "Clover"),
                        ("StingerSpiderCheck", "Spider"),
                        ("StingerCactusCheck", "Cactus"),
                        ("StingerRoseCheck", "Rose"),
                        ("StingerMountainTopCheck", "Mountain Top"),
                        ("StingerPepperCheck", "Pepper"),
                    ] {
                        ed.flag(ui, key, label);
                    }
                });
            });
        });
        ui.horizontal(|ui| {
            ui.strong("Bug Run");
            for (label, value) in [("Select all", "1"), ("Clear all", "0")] {
                if ui.button(label).clicked() {
                    for bug in crate::bugs::BUGS {
                        ed.cfg.set("Collect", bug.check, value);
                        ed.cfg
                            .set("Collect", &bug.check.replace("Check", "Loot"), value);
                    }
                    ed.cfg.set("Collect", "BugrunInterruptCheck", value);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Monster respawn reduction");
            ed.number(ui, "MonsterRespawnTime", 0., 40., " %");
            ed.flag(ui, "BugrunInterruptCheck", "Interrupt gathering");
        });
        let bees = ed.cfg.get_int("Settings", "HiveBees", 50);
        ui.horizontal_top(|ui| {
            egui::Grid::new("bugrun").striped(true).show(ui, |ui| {
                for title in ["Monster", "Kill", "Loot", "Fields", "Min. bees"] {
                    ui.strong(title);
                }
                ui.end_row();
                for (i, bug) in crate::bugs::BUGS.iter().enumerate() {
                    if crate::bugs::BUGS[..i].iter().any(|b| b.check == bug.check) {
                        continue;
                    }
                    let group = crate::bugs::BUGS.iter().filter(|b| b.check == bug.check);
                    let min = group.clone().map(|b| b.bees).min().unwrap();
                    ui.label(bug.name);
                    ui.add_enabled_ui(bees >= min, |ui| ed.flag(ui, bug.check, ""));
                    ui.add_enabled_ui(
                        bees >= min && ed.cfg.get_bool("Collect", bug.check, false),
                        |ui| ed.flag(ui, &bug.check.replace("Check", "Loot"), ""),
                    );
                    ui.label(group.map(|b| b.field).collect::<Vec<_>>().join(", "));
                    ui.label(min.to_string());
                    ui.end_row();
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.strong("Bosses");
                for (key, name, _) in engine::bosses::LIST {
                    ui.horizontal(|ui| {
                        ed.flag(ui, &format!("{key}Check"), name);
                        if matches!(key, "KingBeetle" | "TunnelBear") {
                            ed.flag(ui, &format!("{key}BabyCheck"), "Baby Love");
                        }
                        if matches!(key, "KingBeetle" | "StumpSnail") {
                            ed.flag(
                                ui,
                                if key == "KingBeetle" {
                                    "KingBeetleAmuletMode"
                                } else {
                                    "ShellAmuletMode"
                                },
                                "Keep Old",
                            );
                        }
                    });
                }
                for (title, prefix) in [("Snail", "Snail"), ("Chick", "Chick")] {
                    ui.horizontal(|ui| {
                        ui.label(title);
                        let key = format!("{prefix}Time");
                        let mut kill = ed
                            .cfg
                            .get_or("Collect", &key, "15")
                            .eq_ignore_ascii_case("Kill");
                        if ui.checkbox(&mut kill, "Until kill").changed() {
                            ed.cfg
                                .set("Collect", &key, if kill { "Kill" } else { "15" });
                        }
                        if !kill {
                            ed.number(ui, &key, 1., 1440., " min");
                        }
                        if prefix == "Snail"
                            && ui
                                .button("Retry")
                                .on_hover_text("Сбросить таймер улитки для следующего Bugrun")
                                .clicked()
                        {
                            ed.cfg.set("Collect", "LastStumpSnail", "1");
                        }
                    });
                }
                ui.small("Keep Old выключен: ручной выбор амулета.");
            });
        });
    }
    fn collect_tab(&mut self, ui: &mut egui::Ui) {
        use engine::collect::{self, blender, donation};
        if self.match_options {
            ui.horizontal(|ui| {
                if ui.button("← Collect").clicked() {
                    self.match_options = false
                }
                ui.strong("Memory Match · отложить до последнего шанса");
            });
            egui::Grid::new("match_ignore")
                .striped(true)
                .show(ui, |ui| {
                    for s in ["Item", "Normal", "Mega", "Night", "Extreme", "Winter"] {
                        ui.strong(s);
                    }
                    ui.end_row();
                    for &(item, mask) in collect::MATCH_ITEMS {
                        ui.label(item);
                        let key = format!("{item}MatchIgnore");
                        let mut bits = self.cfg.get_int("Collect", &key, 0);
                        for i in 0..5 {
                            let bit = 1i64 << i;
                            let mut on = bits & bit != 0;
                            ui.add_enabled_ui(mask as i64 & bit != 0, |ui| {
                                if ui.checkbox(&mut on, "").changed() {
                                    bits ^= bit;
                                    self.cfg.set("Collect", &key, bits.to_string());
                                }
                            });
                        }
                        ui.end_row();
                    }
                });
            return;
        }
        fn queue(
            ui: &mut egui::Ui,
            cfg: &mut Config,
            section: &'static str,
            items: &[&str],
            count: usize,
        ) {
            let mut ed = Editor {
                cfg,
                section,
                slot: 0,
            };
            let mut options = vec!["None"];
            options.extend_from_slice(items);
            ui.horizontal(|ui| {
                ed.flag(
                    ui,
                    &format!("{section}Check"),
                    if section == "Shrine" {
                        "Wind Shrine"
                    } else {
                        "Blender"
                    },
                );
                ui.small("шт. × циклы");
            });
            for i in 1..=count {
                ui.horizontal(|ui| {
                    let item = format!("{section}Item{i}");
                    let amount = format!("{section}Amount{i}");
                    let index = format!("{section}Index{i}");
                    let old = ed.cfg.get_or(section, &item, "None");
                    ed.choice(ui, &item, &options, 101.);
                    let selected = ed.cfg.get(section, &item);
                    if selected != Some(old.as_str()) {
                        let empty = selected == Some("None");
                        ed.cfg.set(section, &amount, if empty { "0" } else { "1" });
                        ed.cfg.set(section, &index, "1");
                    }
                    ed.number(ui, &amount, 1., 999., "");
                    let mut infinite = ed
                        .cfg
                        .get(section, &index)
                        .is_some_and(|s| s.eq_ignore_ascii_case("Infinite") || s == "∞");
                    if !infinite {
                        ed.number(ui, &index, 0., 9999., "");
                    }
                    if ui.checkbox(&mut infinite, "∞").changed() {
                        ed.cfg
                            .set(section, &index, if infinite { "Infinite" } else { "1" });
                    }
                });
            }
        }
        let mut ed = Editor {
            cfg: &mut self.cfg,
            section: "Collect",
            slot: 0,
        };
        ui.spacing_mut().item_spacing = egui::vec2(4., 2.);
        ui.columns(3, |cols| {
            cols[0].group(|ui| {
                ui.strong("Collect");
                ui.horizontal(|ui| {
                    ed.flag(ui, "ClockCheck", "Wealth Clock");
                    ed.flag(ui, "HoneystormCheck", "Honeystorm");
                });
                ui.horizontal(|ui| {
                    ed.flag(ui, "MondoBuffCheck", "Mondo");
                    ed.choice(ui, "MondoAction", &["Buff", "Kill"], 56.);
                    if ed.cfg.get("Collect", "MondoAction") == Some("Kill") {
                        ed.choice(
                            ui,
                            "MondoLootDirection",
                            &["Random", "Left", "Right", "Ignore"],
                            76.,
                        );
                    } else {
                        ed.number(ui, "MondoSecs", 1., 900., " s");
                    }
                });
                ui.horizontal(|ui| {
                    ed.flag(ui, "AntPassCheck", "Ant Pass");
                    ed.choice(ui, "AntPassAction", &["Pass", "Challenge"], 90.);
                });
                let challenge = ed.cfg.get("Collect", "AntPassAction") == Some("Challenge");
                ui.add_enabled_ui(challenge, |ui| {
                    ed.flag(ui, "AntPassBuyCheck", "Use Tickets for Ant Pass")
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong("Memory Match");
                    if ui.small_button("Options…").clicked() {
                        self.match_options = true;
                    }
                });
                ui.columns(2, |cells| {
                    for (i, name) in ["Normal", "Mega", "Night", "Extreme"].iter().enumerate() {
                        ed.flag(&mut cells[i % 2], &format!("{name}MemoryMatchCheck"), name);
                    }
                });
                ed.flag(ui, "MemoryMatchInterruptCheck", "Interrupt Gather");
            });
            cols[1].group(|ui| {
                ui.strong("Dispensers");
                ui.columns(2, |cells| {
                    for (i, (key, label)) in [
                        ("HoneyDis", "Honey"),
                        ("TreatDis", "Treat"),
                        ("BlueberryDis", "Blueberry"),
                        ("StrawberryDis", "Strawberry"),
                        ("CoconutDis", "Coconut"),
                        ("GlueDis", "Glue"),
                        ("RoyalJellyDis", "Royal Jelly"),
                        ("RoboPass", "Robo Pass"),
                    ]
                    .iter()
                    .enumerate()
                    {
                        ed.flag(&mut cells[i % 2], &format!("{key}Check"), label);
                    }
                });
                ui.horizontal(|ui| {
                    ed.flag(ui, "StickerPrinterCheck", "Sticker Printer");
                    ed.choice(ui, "StickerPrinterEgg", donation::PRINTER_ITEMS, 86.);
                });
                ui.separator();
                queue(ui, ed.cfg, "Shrine", donation::SHRINE_ITEMS, 2);
            });
            cols[2].group(|ui| {
                queue(ui, ed.cfg, "Blender", blender::ITEMS, 3);
                ui.separator();
                let slot = ed.cfg.get_int("Blender", "LastBlenderRot", 1);
                let left =
                    ed.cfg.get_int("Blender", &format!("BlenderTime{slot}"), 0) - engine::unix();
                if left > 0 {
                    ui.label(format!("Blender: {} min", left / 60 + 1));
                }
                ui.small(
                    "Royal Jelly, Gummy Beacon и RBP требуют Cannon. Glue расходует Gumdrops.",
                );
                ui.small("Sticker Printer расходует выбранное яйцо.");
            });
        });
        ui.group(|ui| {
            let now = engine::unix();
            let mut season = collect::beesmas(ed.cfg, now);
            ui.horizontal(|ui| {
                let toggled = ui.checkbox(&mut season, "Beesmas").changed();
                if season && !toggled {
                    self.season_days = (ed.cfg.get_int("Settings", "EnableBeesmasTime", 0) - now)
                        .saturating_add(86399)
                        / 86400;
                }
                let edited = ui
                    .add(
                        egui::DragValue::new(&mut self.season_days)
                            .range(1..=89)
                            .suffix(" дн."),
                    )
                    .changed();
                if toggled || (edited && season) {
                    ed.cfg.set(
                        "Settings",
                        "EnableBeesmasTime",
                        if season {
                            now + self.season_days * 86400
                        } else {
                            0
                        }
                        .to_string(),
                    );
                }
                ed.flag(ui, "BeesmasGatherInterruptCheck", "Interrupt Gather");
                ui.small("Wreath — при возврате пешком");
            });
            ui.add_enabled_ui(season, |ui| {
                ui.columns(6, |cells| {
                    for (i, (key, label)) in [
                        ("Stockings", "Stockings"),
                        ("Wreath", "Wreath"),
                        ("Feast", "Feast"),
                        ("Gingerbread", "Gingerbread"),
                        ("SnowMachine", "Snow Machine"),
                        ("Candles", "Candles"),
                        ("Samovar", "Samovar"),
                        ("LidArt", "Lid Art"),
                        ("GummyBeacon", "Gummy Beacon"),
                        ("RBPDelevel", "RBP Delevel"),
                        ("WinterMemoryMatch", "Winter MM"),
                    ]
                    .iter()
                    .enumerate()
                    {
                        ed.flag(&mut cells[i % 6], &format!("{key}Check"), label);
                    }
                });
            });
        });
    }

    fn quests_tab(&mut self, ui: &mut egui::Ui) {
        let journal = self.ctl.stats.lock().unwrap().journal.clone();
        let mut ed = Editor {
            cfg: &mut self.cfg,
            section: "Quests",
            slot: 0,
        };
        ui.horizontal(|ui| {
            ui.label("Gather limit");
            ed.number(ui, "QuestGatherMins", 1., 999., " min");
            ui.label("Return to hive");
            ed.choice(ui, "QuestGatherReturnBy", &["Walk", "Reset"], 74.);
            ed.flag(ui, "QuestBoostCheck", "Use Boost tab");
        });
        ui.separator();
        ui.columns(3, |cols| {
            for (i, (name, check, interrupt)) in [
                (
                    "Polar Bear",
                    "PolarQuestCheck",
                    Some("PolarQuestGatherInterruptCheck"),
                ),
                ("Honey Bee", "HoneyQuestCheck", None),
                ("Black Bear", "BlackQuestCheck", None),
                ("Brown Bear", "BrownQuestCheck", None),
                (
                    "Bucko Bee",
                    "BuckoQuestCheck",
                    Some("BuckoQuestGatherInterruptCheck"),
                ),
                (
                    "Riley Bee",
                    "RileyQuestCheck",
                    Some("RileyQuestGatherInterruptCheck"),
                ),
            ]
            .iter()
            .enumerate()
            {
                cols[i % 3].group(|ui| {
                    ui.strong(*name);
                    ed.flag(ui, check, "Enable");
                    if let Some(key) = interrupt {
                        ed.flag(ui, key, "Allow Gather Interrupt");
                    }
                    let key = format!("{}Progress", check.trim_end_matches("Check"));
                    ui.label(
                        journal
                            .get(&key)
                            .cloned()
                            .unwrap_or_else(|| ed.cfg.get_or("Quests", &key, "Unknown"))
                            .replace('|', "\n"),
                    );
                });
            }
        });
    }

    fn reconnect_tab(&mut self, ui: &mut egui::Ui) {
        let mut ed = Editor {
            cfg: &mut self.cfg,
            section: "Settings",
            slot: 0,
        };
        ui.columns(2, |cols| {
            cols[0].group(|ui| {
                ui.strong("Sober · Flatpak");
                ed.flag(ui, "AutoReconnect", "Auto reconnect");
                ui.small("Разрешает закрывать и запускать Sober.");
                ui.separator();
                for (key, label) in engine::recovery::LINKS.iter().zip([
                    "Private",
                    "Fallback 1",
                    "Fallback 2",
                    "Fallback 3",
                ]) {
                    ui.horizontal(|ui| {
                        ui.add_sized([72., 20.], egui::Label::new(label));
                        let mut v = ed.cfg.get_or("Settings", key, "");
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut v)
                                    .password(true)
                                    .hint_text("Roblox URL")
                                    .desired_width(190.),
                            )
                            .changed()
                        {
                            ed.cfg.set("Settings", key, v.trim());
                        }
                        if !engine::recovery::valid_link(&v) {
                            ui.colored_label(egui::Color32::DARK_RED, "URL!");
                        }
                    });
                }
                ed.flag(ui, "PublicFallback", "Public fallback");
                ui.small("Без ссылок используется публичный сервер.");
            });
            cols[1].group(|ui| {
                ui.strong("Recovery");
                ui.horizontal(|ui| {
                    ed.flag(ui, "MotionGuard", "Stuck detection");
                    ed.flag(ui, "FreezeGuard", "Freeze detection");
                });
                for (key, label, min, max) in [
                    ("RecoveryRetries", "Route / capture retries", 0., 5.),
                    ("ServerAttempts", "Attempts per server", 1., 5.),
                    ("ReconnectTimeout", "Loading timeout (s)", 30., 300.),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ed.number(ui, key, min, max, "");
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Claim hive");
                    ed.choice(ui, "ClaimMethod", &["ToSlot", "Detect"], 105.);
                });
                ui.separator();
                ui.strong("Daily reconnect · UTC");
                let mut enabled = ed.cfg.get_int("Settings", "ReconnectInterval", 0) > 0;
                if ui.checkbox(&mut enabled, "Scheduled reconnect").changed() {
                    ed.cfg.set(
                        "Settings",
                        "ReconnectInterval",
                        if enabled { "24" } else { "" },
                    );
                    for key in ["ReconnectHour", "ReconnectMin"] {
                        if ed.cfg.get_int("Settings", key, -1) < 0 {
                            ed.cfg.set("Settings", key, "0");
                        }
                    }
                }
                if enabled {
                    ui.horizontal(|ui| {
                        ui.label("Every");
                        ed.number(ui, "ReconnectInterval", 1., 24., " h");
                        ui.label("from");
                        ed.number(ui, "ReconnectHour", 0., 23., "");
                        ui.label(":");
                        ed.number(ui, "ReconnectMin", 0., 59., "");
                    });
                }
                ui.small("Для расписания включите Auto reconnect.");
            });
        });
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        let mut ed = Editor {
            cfg: &mut self.cfg,
            section: "Settings",
            slot: 0,
        };
        ui.columns(3, |cols| {
            cols[0].group(|ui| {
                ui.strong("Hive");
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Hive slot:");
                    ed.number(ui, "HiveSlot", 1., 6., "");
                });
                ui.small("6 — 5 — 4 — 3 — 2 — 1");
                ui.horizontal(|ui| {
                    ui.label("My hive has:");
                    ed.number(ui, "HiveBees", 1., 50., " bees");
                });
                ui.label("Convert balloon:");
                ed.choice(
                    ui,
                    "ConvertBalloon",
                    &["Never", "Every", "Always", "Gather"],
                    128.,
                );
                if ed
                    .cfg
                    .get_or("Settings", "ConvertBalloon", "Gather")
                    .eq_ignore_ascii_case("Every")
                {
                    ed.number(ui, "ConvertMins", 1., 1440., " min");
                }
            });
            cols[1].group(|ui| {
                ui.strong("Input");
                ui.separator();
                for (label, key) in [
                    ("Start", "StartHotkey"),
                    ("Pause", "PauseHotkey"),
                    ("Stop", "StopHotkey"),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        let mut v = ed.cfg.get_or("Settings", key, "");
                        if ui
                            .add(egui::TextEdit::singleline(&mut v).desired_width(95.))
                            .changed()
                        {
                            ed.cfg.set("Settings", key, v);
                        }
                    });
                }
                ui.small("Клавиши применятся после перезапуска.");
            });
            cols[2].group(|ui| {
                ui.strong("Character");
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Move speed:");
                    ed.number(ui, "MoveSpeedNum", 1., 200., "");
                });
                ui.label("Move method:");
                ed.choice(ui, "MoveMethod", &["Cannon", "Walk"], 128.);
                ui.label("Sprinkler:");
                ed.choice(
                    ui,
                    "SprinklerType",
                    &["None", "Basic", "Silver", "Golden", "Diamond", "Supreme"],
                    128.,
                );
                ed.flag(ui, "NewWalk", "New walk");
                ed.flag(ui, "WheelZoom", "Zoom with mouse wheel");
                ed.flag(ui, "DisableToolUse", "Disable tool use");
            });
        });
        ui.separator();
        ui.label(&self.hotkeys);
        ui.small(format!("Автосохранение: {}", ed.cfg.path.display()));
    }

    fn action(&mut self, cmd: &str) {
        match cmd {
            "start" if self.worker.is_none() => {
                if let Err(e) = self.cfg.write() {
                    self.ctl.report(e.to_string());
                    return;
                }
                self.ctl = Control::default();
                let ctl = self.ctl.clone();
                let cfg = self.cfg.clone();
                self.worker = Some(thread::spawn(move || engine::run(cfg, ctl)));
            }
            "pause" if self.worker.is_some() => {
                if self.ctl.pause.is_cancelled() {
                    self.ctl.pause.reset();
                } else {
                    self.ctl.pause.cancel();
                }
            }
            "stop" => self.ctl.stop.cancel(),
            "start" | "pause" => (),
            msg => self.hotkeys = msg.into(),
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.ctl.stop.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(p) = self
            .socket
            .local_addr()
            .ok()
            .and_then(|a| a.as_pathname().map(|p| p.to_owned()))
        {
            let _ = std::fs::remove_file(p);
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(100));
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let status = match self.worker.take().unwrap().join() {
                Ok(Ok(())) => "Остановлено".into(),
                Ok(Err(e)) => format!("{e:#}"),
                Err(_) => "Ошибка рабочего потока".into(),
            };
            self.ctl.report(status);
            if let Ok(saved) = Config::load(&self.cfg.path) {
                for key in ["LastConvertBalloon", "HiveSlot"]
                    .into_iter()
                    .chain(engine::recovery::LINKS)
                {
                    if let Some(value) = saved.get("Settings", key) {
                        self.cfg.set("Settings", key, value);
                    }
                }
                if let Some(keys) = saved.sections.get("Planters") {
                    for (key, value) in keys {
                        self.cfg.set("Planters", key, value);
                    }
                }
                for section in ["Collect", "Blender", "Shrine", "Quests", "Boost"] {
                    if let Some(keys) = saved.sections.get(section) {
                        for (key, value) in keys {
                            self.cfg.set(section, key, value);
                        }
                    }
                }
                for key in ["TotalViciousKills", "TotalQuestsComplete"] {
                    if let Some(total) = saved.get("Status", key) {
                        self.cfg.set("Status", key, total);
                    }
                }
            }
        }
        while let Ok(msg) = self.rx.try_recv() {
            self.action(&msg);
        }
        let mut buf = [0; 32];
        while let Ok(n) = self.socket.recv(&mut buf) {
            if let Ok(cmd @ ("start" | "pause" | "stop")) = std::str::from_utf8(&buf[..n]) {
                self.action(cmd);
            }
        }
        self.draw(ctx);
    }
}
pub fn open(cfg: Config) -> Result<()> {
    let socket = listen()?;
    let (tx, rx) = mpsc::channel();
    let settings = cfg.clone();
    thread::spawn(move || {
        let result = crate::capture::portal_runtime()
            .and_then(|rt| rt.block_on(shortcuts(settings, tx.clone())));
        if let Err(e) = result {
            let _ = tx.send(format!(
                "Глобальные клавиши недоступны. Назначьте --start / --pause / --stop в композиторе. ({e})"
            ));
        }
    });
    let app = App {
        patterns: patterns(&cfg),
        cfg,
        ctl: Control::default(),
        worker: None,
        tab: 0,
        log: Default::default(),
        reverse: true,
        match_options: false,
        season_days: 30,
        rx,
        hotkeys: "Запрос горячих клавиш…".into(),
        socket,
    };
    eframe::run_native(
        "NatroWaymacro",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([800., 420.])
                .with_min_inner_size([640., 340.]),
            ..Default::default()
        },
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
