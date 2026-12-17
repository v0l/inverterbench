use crate::app::{App, State};
use crate::edit::{self, Confirm, FlagControl};
use crate::worker::{Command, Event};
use egui::{Color32, Ui};
use egui_bench::prelude::*;
use vebus::SettingReading;
use vebus::table::FLAG_BITS_PER_SETTING;

fn readings(settings: &[device::Setting]) -> Vec<SettingReading> {
    settings.iter().filter_map(|s| vebus::session::reading(s).ok()).collect()
}

impl App {
    pub fn edit_offered(&self) -> bool {
        self.connected()
            && matches!(self.state, State::Connected { .. })
            && self.shown_family == device::Family::VeBus
            && (self.pick.is_simulated() || self.edit.allow_real)
    }

    pub fn readings(&self) -> Vec<SettingReading> {
        readings(self.settings())
    }

    pub(crate) fn edit_apply(&mut self, event: &Event) {
        match event {
            Event::SettingRead { address, setting } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.address() == *address)
                    && let Some(slot) = d.settings.iter_mut().find(|r| r.id == setting.id)
                {
                    *slot = setting.clone();
                }
            }
            Event::WriteDone { address, id, result } => {
                self.edit.waiting = self.edit.waiting.saturating_sub(1);
                let name = vebus::table::table().setting(*id).map_or("", |d| d.name.as_str());
                let entry = match result {
                    Ok(done) => {
                        let reading = self
                            .devices
                            .iter()
                            .find(|d| d.address() == *address)
                            .and_then(|d| d.settings.iter().find(|r| r.id == *id))
                            .and_then(|s| vebus::session::reading(s).ok());
                        let value = reading.map_or(done.read_back.to_string(), |r| {
                            edit::shown(&r, done.read_back)
                        });
                        (true, format!("device {address} {name}: written, read back {value}"))
                    }
                    Err(text) => (false, format!("device {address} {name}: {text}")),
                };
                self.notice = Some(entry.clone());
                self.edit.log.push(entry);
            }
            Event::SnapshotRefused(text) => {
                self.edit.snapshot = None;
                self.notice = Some((false, text.clone()));
            }
            _ => {}
        }
    }

    pub(crate) fn edit_panel(&mut self, ui: &mut Ui) {
        if !matches!(self.state, State::Connected { .. }) || !self.connected() {
            return;
        }
        if self.shown_family != device::Family::VeBus {
            note(ui, "Read only: VE.Direct settings are shown, never written to the device.", WARN);
            return;
        }
        let offered = self.edit_offered();
        let simulated = self.pick.is_simulated();
        let mut toggle = false;
        let mut review = None;
        let mut restore = false;
        let readings: Vec<SettingReading> = self.readings();
        let address = self.device().map_or(0, |d| d.address());
        section(ui, "edit", "change a setting on the device", |ui| {
            if !offered {
                note(
                    ui,
                    "Editing is only offered for the simulator link. Writing to a real inverter has not been verified on hardware. See docs/writing.md.",
                    WARN,
                );
                return;
            }
            if simulated {
                note(
                    ui,
                    "Simulator only: edits change the simulated Multi, never a real device.",
                    WARN,
                );
            } else {
                note(
                    ui,
                    "REAL WRITES ARE ENABLED by INVERTERBENCH_ALLOW_REAL_WRITES=1. A wrong setting can damage the inverter. This path has never been run on hardware.",
                    FAULT,
                );
            }
            let label = if self.edit.on { "leave edit mode" } else { "edit mode" };
            ui.horizontal_wrapped(|ui| {
                toggle = ui.add(Key::new(label).outline(READOUT)).clicked();
                if self.edit.on {
                    restore = ui
                        .add(
                            Key::new("restore from snapshot")
                                .outline(WARN)
                                .enabled(self.edit.snapshot.is_some()),
                        )
                        .clicked();
                }
            });
            if !self.edit.on {
                return;
            }
            if let Some(path) = &self.edit.snapshot {
                Line::new().legend("snapshot").show(ui);
                Line::new().value(path.display().to_string()).wrapped(ui);
            } else {
                hint(ui, "A snapshot of every setting is saved before the first write.");
            }
            review = self.edit_form(ui, &readings, address);
            let start = self.edit.log.len().saturating_sub(3);
            for (ok, text) in &self.edit.log[start..] {
                note(ui, text, if *ok { OK } else { FAULT });
            }
        });
        if toggle {
            self.edit.on = !self.edit.on;
            self.edit.select(None);
        }
        if let Some(confirm) = review {
            self.edit.confirm = Some(confirm);
        }
        if restore {
            self.start_restore();
        }
    }

    fn edit_form(
        &mut self,
        ui: &mut Ui,
        readings: &[SettingReading],
        address: u8,
    ) -> Option<Confirm> {
        let options: Vec<(u16, String)> = readings
            .iter()
            .map(|r| {
                let name = r.def().map_or("", |d| d.name.as_str());
                (r.id, format!("{} {name}", r.id))
            })
            .collect();
        let first = options.first()?.0;
        let mut current = self.edit.setting.filter(|id| readings.iter().any(|r| r.id == *id));
        let mut picked = current.unwrap_or(first);
        row(ui, "setting", |ui| {
            if choice(ui, "edit setting", &mut picked, options.clone()) {
                current = Some(picked);
            }
        });
        if current != self.edit.setting && current.is_some() {
            self.edit.select(current);
        }
        let reading = readings.iter().find(|r| r.id == picked)?;
        let def = reading.def()?;
        Line::new().legend("current").column(ui, 98.0).measured(reading.display()).show(ui);
        Line::new().legend("range").column(ui, 98.0).value(edit::range_text(reading)).show(ui);
        let unit = edit::unit_of(reading);
        if !unit.is_empty() {
            Line::new().legend("unit").column(ui, 98.0).value(unit).show(ui);
        }
        if let Some(text) = &def.detail {
            hint(ui, text);
        }
        let new = if def.is_flags() {
            Some(self.flag_editor(ui, reading))
        } else if !def.choices.is_empty() {
            let mut raw = self.edit.flags_raw.unwrap_or(reading.raw);
            let options: Vec<(u16, String)> = def
                .choices
                .iter()
                .enumerate()
                .map(|(i, c)| (i as u16, c.clone()))
                .filter(|(i, _)| reading.info.contains(*i))
                .collect();
            row(ui, "new value", |ui| {
                choice(ui, "edit choice", &mut raw, options);
            });
            self.edit.flags_raw = Some(raw);
            Some(raw)
        } else {
            row(ui, "new value", |ui| {
                field(ui, &mut self.edit.text, "new value");
            });
            edit::parse_value(reading, &self.edit.text)
        };
        let verdict = match new {
            Some(raw) if raw == reading.raw && def.is_flags() => None,
            None if self.edit.text.trim().is_empty() => None,
            None => Some(Err("not a number".to_string())),
            Some(raw) => Some(edit::plan(reading, raw).map(|_| raw).map_err(|e| e.to_string())),
        };
        match &verdict {
            Some(Ok(raw)) => {
                status(ui, true, &format!("will write {}", edit::shown(reading, *raw)))
            }
            Some(Err(text)) => status(ui, false, text),
            None => {}
        }
        let valid = matches!(verdict, Some(Ok(_)));
        let go = ui.add(Key::new("review change").solid(READOUT).enabled(valid)).clicked();
        if let (true, Some(Ok(raw))) = (go, verdict) {
            let item = edit::pending(address, reading, raw);
            return Some(Confirm {
                title: format!("Write {} to device {address}?", item.name),
                items: vec![item],
                skipped: Vec::new(),
                restore: false,
            });
        }
        None
    }

    fn flag_editor(&mut self, ui: &mut Ui, reading: &SettingReading) -> u16 {
        let base = reading.def().and_then(|d| d.flags_base).unwrap_or(0);
        let mut raw = self.edit.flags_raw.unwrap_or(reading.raw);
        for i in 0..FLAG_BITS_PER_SETTING {
            let name = vebus::table::table().flag(base + i).map_or("unused", |f| f.name.as_str());
            let label = format!("bit {} {name}", base + i);
            let mut on = raw & (1 << i) != 0;
            match edit::flag_control(reading, i) {
                FlagControl::Editable => {
                    if ui.checkbox(&mut on, label).changed() {
                        raw = (raw & !(1 << i)) | (u16::from(on) << i);
                    }
                }
                FlagControl::Disabled(why) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_enabled(false, egui::Checkbox::new(&mut on, label));
                        Line::new().note(why).wrapped(ui);
                    });
                }
            }
        }
        self.edit.flags_raw = Some(raw);
        raw
    }

    fn start_restore(&mut self) {
        let Some(path) = self.edit.snapshot.clone() else {
            return;
        };
        let snapshot = match crate::snapshot::open(&path) {
            Ok(s) => s,
            Err(e) => {
                self.notice = Some((false, e));
                return;
            }
        };
        let current: Vec<(u8, u32, Vec<SettingReading>)> = self
            .devices
            .iter()
            .map(|d| (d.address(), d.firmware(), readings(&d.settings)))
            .collect();
        let devices: Vec<(u8, u32, &[SettingReading])> =
            current.iter().map(|(a, f, r)| (*a, *f, r.as_slice())).collect();
        let plan = edit::restore_plan(&devices, &snapshot);
        if plan.items.is_empty() && plan.skipped.is_empty() {
            self.notice = Some((true, "every setting already matches the snapshot".into()));
            return;
        }
        self.edit.confirm = Some(Confirm {
            title: "Restore settings from the snapshot?".into(),
            items: plan.items,
            skipped: plan.skipped,
            restore: true,
        });
    }

    fn save_session_snapshot(&mut self) -> Result<(), String> {
        if self.edit.snapshot.is_some() {
            return Ok(());
        }
        let snapshot = self.snapshot().ok_or("no settings have been read yet")?;
        let dir = self.snapshot_dir.clone();
        let path = snapshot.save_in(&dir)?;
        let receipt = edit::receipt(path.clone(), &snapshot);
        self.send_command(Command::Snapshot(receipt));
        self.edit.snapshot = Some(path);
        Ok(())
    }

    fn send_command(&mut self, command: Command) {
        if let Some(c) = &self.connection {
            c.command(command);
            self.edit.sent += 1;
        }
    }

    fn accept_confirm(&mut self, confirm: &Confirm) {
        if let Err(e) = self.save_session_snapshot() {
            self.notice = Some((false, format!("not written, no snapshot: {e}")));
            return;
        }
        for item in &confirm.items {
            self.edit.waiting += 1;
            self.send_command(Command::Write { address: item.address, id: item.id, raw: item.new });
        }
        self.edit.text.clear();
        self.edit.flags_raw = None;
    }

    pub fn demo(&mut self, stage: u8) {
        self.edit.demo = Some((0, stage));
    }

    pub(crate) fn demo_step(&mut self) {
        let Some((done, last)) = self.edit.demo else {
            return;
        };
        let ready =
            self.devices.first().is_some_and(|d| d.live.is_some() && !d.settings.is_empty());
        if !ready || self.edit.waiting > 0 || done > last {
            return;
        }
        match done {
            0 => {
                self.tab = crate::app::Tab::Settings;
                self.edit.on = true;
                self.edit.select(Some(2));
                self.edit.text = "28.4".into();
            }
            1 => {
                let reading = self.readings().into_iter().find(|r| r.id == 2);
                let address = self.device().map_or(0, |d| d.address());
                if let Some(reading) = reading
                    && let Some(raw) = edit::parse_value(&reading, "28.4")
                {
                    let item = edit::pending(address, &reading, raw);
                    self.edit.confirm = Some(Confirm {
                        title: format!("Write {} to device {address}?", item.name),
                        items: vec![item],
                        skipped: Vec::new(),
                        restore: false,
                    });
                }
            }
            2 | 4 => {
                if let Some(confirm) = self.edit.confirm.take() {
                    self.accept_confirm(&confirm);
                }
            }
            _ => self.start_restore(),
        }
        self.edit.demo = Some((done + 1, last));
    }

    pub(crate) fn confirm_modal(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.edit.confirm.clone() else {
            return;
        };
        let (mut accept, mut cancel) = (false, false);
        let width = 520.0f32.min(ctx.content_rect().width() - 24.0).max(280.0);
        let devices: Vec<u8> = {
            let mut a: Vec<u8> = confirm.items.iter().map(|i| i.address).collect();
            a.dedup();
            a
        };
        let target = devices
            .iter()
            .map(|a| {
                let fw =
                    self.devices.iter().find(|d| d.address() == *a).map_or(0, |d| d.firmware());
                format!("device {a} firmware {fw}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        let link = self.pick.label();
        let first_write = self.edit.snapshot.is_none();
        let m = egui::Modal::new(egui::Id::unique("confirm write"))
            .backdrop_color(Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(width);
                modal_title(ui, &confirm.title);
                Line::new().legend("target").show(ui);
                Line::new().value(format!("{target} on {link}")).wrapped(ui);
                ui.add_space(6.0);
                let w = ui.available_width();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .max_height((ctx.content_rect().height() * 0.5).clamp(160.0, 520.0))
                    .show(ui, |ui| {
                        ui.set_max_width(w);
                        for item in &confirm.items {
                            section(ui, &format!("{} {}", item.id, item.name), "", |ui| {
                                Line::new()
                                    .legend("old")
                                    .column(ui, 60.0)
                                    .measured(&item.old_text)
                                    .show(ui);
                                Line::new()
                                    .legend("new")
                                    .column(ui, 60.0)
                                    .set(&item.new_text)
                                    .show(ui);
                                if !item.range.is_empty() {
                                    Line::new()
                                        .legend("range")
                                        .column(ui, 60.0)
                                        .value(&item.range)
                                        .wrapped(ui);
                                }
                                for change in &item.changes {
                                    Line::new().note(change).wrapped(ui);
                                }
                            });
                        }
                        for skipped in &confirm.skipped {
                            note(ui, format!("skipped: {skipped}"), WARN);
                        }
                    });
                if confirm.items.is_empty() {
                    note(ui, "Nothing can be written.", WARN);
                } else if first_write {
                    note(ui, "A snapshot of every current setting is saved first.", LEGEND);
                }
                note(ui, "Each value is read back after it is written.", LEGEND);
                footer(ui, |ui| {
                    let ok = ui
                        .add(
                            Key::new(if confirm.restore { "restore" } else { "write" })
                                .solid(WARN)
                                .min_width(100.0)
                                .enabled(!confirm.items.is_empty()),
                        )
                        .clicked();
                    accept = ok;
                    if ui.add(Key::new("cancel").outline(VALUE).min_width(100.0)).clicked() {
                        cancel = true;
                    }
                });
            });
        if m.should_close() {
            cancel = true;
        }
        if accept {
            self.accept_confirm(&confirm);
            self.edit.confirm = None;
        } else if cancel {
            self.edit.confirm = None;
        }
    }
}
