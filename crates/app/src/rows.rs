use vebus::SettingReading;
use vebus::table::{FLAG_BITS_PER_SETTING, FlagStatus, SettingDef, SettingSection, table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    NotPromoted,
    Unused,
}

impl Badge {
    pub fn text(self) -> &'static str {
        match self {
            Badge::NotPromoted => "not promoted, do not change",
            Badge::Unused => "unused, do not change",
        }
    }

    fn of(status: FlagStatus) -> Option<Badge> {
        match status {
            FlagStatus::Promoted => None,
            FlagStatus::NotPromoted => Some(Badge::NotPromoted),
            FlagStatus::Unused => Some(Badge::Unused),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Setting(u16),
    Flag(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub value: String,
    pub on: Option<bool>,
    pub min: String,
    pub max: String,
    pub state: String,
    pub badge: Option<Badge>,
}

fn limit(reading: &SettingReading, def: &SettingDef, raw: u16) -> String {
    if let Some(choice) = def.choice(raw) {
        return choice.to_string();
    }
    let text = format!("{:.*}", reading.info.decimals(), reading.info.display(raw));
    let symbol = &def.unit().symbol;
    if symbol.is_empty() { text } else { format!("{text} {symbol}") }
}

fn setting_row(reading: &SettingReading, def: &SettingDef) -> Shown {
    let (min, max, state) = if def.is_flags() {
        let mask = reading.info.supported_flag_mask();
        let on = (reading.raw & mask).count_ones();
        (
            String::new(),
            String::new(),
            format!("{on} of {} on, mask 0x{mask:04X}", mask.count_ones()),
        )
    } else {
        let state =
            if reading.info.contains(reading.raw) { String::new() } else { "outside range".into() };
        (
            limit(reading, def, reading.info.minimum),
            limit(reading, def, reading.info.maximum),
            state,
        )
    };
    Shown {
        kind: Kind::Setting(reading.id),
        id: reading.id.to_string(),
        name: def.name.clone(),
        value: reading.display(),
        on: None,
        min,
        max,
        state,
        badge: None,
    }
}

fn flag_rows(reading: &SettingReading, def: &SettingDef) -> Vec<Shown> {
    let Some(base) = def.flags_base else {
        return Vec::new();
    };
    let mask = reading.info.supported_flag_mask();
    (0..FLAG_BITS_PER_SETTING)
        .map(|i| {
            let bit = base + i;
            let on = reading.raw & (1 << i) != 0;
            let reported = mask & (1 << i) != 0;
            Shown {
                kind: Kind::Flag(bit),
                id: format!("bit {bit}"),
                name: table().flag(bit).map_or("unused".to_string(), |f| f.name.clone()),
                value: if on { "on".into() } else { "off".into() },
                on: Some(on),
                min: String::new(),
                max: String::new(),
                state: if reported { String::new() } else { "not reported".into() },
                badge: Badge::of(table().flag_status(bit)),
            }
        })
        .collect()
}

fn matches(text: &str, filter: &str) -> bool {
    text.to_lowercase().contains(filter)
}

pub fn rows(settings: &[SettingReading], section: SettingSection, filter: &str) -> Vec<Shown> {
    let filter = filter.trim().to_lowercase();
    let mut out = Vec::new();
    for reading in settings {
        let Some(def) = reading.def().filter(|d| d.section() == section) else {
            continue;
        };
        let hit =
            filter.is_empty() || reading.id.to_string() == filter || matches(&def.name, &filter);
        let flags: Vec<Shown> = flag_rows(reading, def)
            .into_iter()
            .filter(|f| hit || matches(&f.name, &filter) || f.id == filter)
            .collect();
        if hit || !flags.is_empty() {
            out.push(setting_row(reading, def));
            out.extend(flags);
        }
    }
    out
}

pub fn all(settings: &[SettingReading], filter: &str) -> Vec<(SettingSection, Vec<Shown>)> {
    SettingSection::ALL
        .into_iter()
        .map(|s| (s, rows(settings, s, filter)))
        .filter(|(_, r)| !r.is_empty())
        .collect()
}
