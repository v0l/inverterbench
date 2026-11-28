use device::{FlagStatus, Group, Setting};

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

fn limit(setting: &Setting, raw: Option<i64>) -> String {
    raw.map_or(String::new(), |raw| setting.text(raw))
}

fn setting_row(setting: &Setting) -> Shown {
    let (min, max, mut notes) = if setting.is_flags() {
        let mask = setting.maximum.unwrap_or(0);
        let on = (setting.raw & mask).count_ones();
        (
            String::new(),
            String::new(),
            vec![format!("{on} of {} on, mask 0x{mask:04X}", mask.count_ones())],
        )
    } else {
        let range = if setting.contains(setting.raw) { None } else { Some("outside range".into()) };
        (
            limit(setting, setting.minimum),
            limit(setting, setting.maximum),
            range.into_iter().collect(),
        )
    };
    if !setting.writable {
        notes.push("read only on the device".to_string());
    }
    Shown {
        kind: Kind::Setting(setting.id),
        id: setting.key(),
        name: setting.name.clone(),
        value: setting.display(),
        on: None,
        min,
        max,
        state: notes.join(", "),
        badge: None,
    }
}

fn flag_rows(setting: &Setting) -> Vec<Shown> {
    setting
        .flags
        .iter()
        .map(|f| Shown {
            kind: Kind::Flag(f.bit),
            id: format!("bit {}", f.bit),
            name: f.name.clone(),
            value: if f.on { "on".into() } else { "off".into() },
            on: Some(f.on),
            min: String::new(),
            max: String::new(),
            state: if f.reported { String::new() } else { "not reported".into() },
            badge: Badge::of(f.status),
        })
        .collect()
}

fn matches(text: &str, filter: &str) -> bool {
    text.to_lowercase().contains(filter)
}

pub fn rows(settings: &[Setting], group: &Group, filter: &str) -> Vec<Shown> {
    let filter = filter.trim().to_lowercase();
    let mut out = Vec::new();
    for setting in settings.iter().filter(|s| s.group == *group) {
        let hit = filter.is_empty()
            || setting.key().to_lowercase() == filter
            || setting.id.to_string() == filter
            || matches(&setting.name, &filter);
        let flags: Vec<Shown> = flag_rows(setting)
            .into_iter()
            .filter(|f| hit || matches(&f.name, &filter) || f.id == filter)
            .collect();
        if hit || !flags.is_empty() {
            out.push(setting_row(setting));
            out.extend(flags);
        }
    }
    out
}

pub fn groups(settings: &[Setting]) -> Vec<Group> {
    let mut groups: Vec<Group> = settings.iter().map(|s| s.group.clone()).collect();
    groups.sort();
    groups.dedup();
    groups
}

pub fn all(settings: &[Setting], filter: &str) -> Vec<(Group, Vec<Shown>)> {
    groups(settings)
        .into_iter()
        .map(|g| {
            let shown = rows(settings, &g, filter);
            (g, shown)
        })
        .filter(|(_, r)| !r.is_empty())
        .collect()
}
