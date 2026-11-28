use crate::rows::Kind;
use std::collections::BTreeMap;
use vebus::SettingReading;
use vebus::table::{FLAG_BITS_PER_SETTING, table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Changed,
    OnlyFirst,
    OnlySecond,
}

impl Change {
    pub fn text(self) -> &'static str {
        match self {
            Change::Changed => "changed",
            Change::OnlyFirst => "only in first",
            Change::OnlySecond => "only in second",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub first: String,
    pub second: String,
    pub change: Change,
}

fn name_of(reading: &SettingReading) -> String {
    reading.def().map_or_else(|| format!("setting {}", reading.id), |d| d.name.clone())
}

fn on_off(on: bool) -> String {
    if on { "on".into() } else { "off".into() }
}

pub fn diff(first: &[SettingReading], second: &[SettingReading]) -> Vec<Difference> {
    let a: BTreeMap<u16, &SettingReading> = first.iter().map(|r| (r.id, r)).collect();
    let b: BTreeMap<u16, &SettingReading> = second.iter().map(|r| (r.id, r)).collect();
    let ids: std::collections::BTreeSet<u16> = a.keys().chain(b.keys()).copied().collect();
    let mut out = Vec::new();
    for id in ids {
        match (a.get(&id), b.get(&id)) {
            (Some(x), Some(y)) => {
                if x.raw == y.raw {
                    continue;
                }
                out.push(Difference {
                    kind: Kind::Setting(id),
                    id: id.to_string(),
                    name: name_of(x),
                    first: x.display(),
                    second: y.display(),
                    change: Change::Changed,
                });
                let Some(base) = x.def().and_then(|d| d.flags_base) else {
                    continue;
                };
                for i in 0..FLAG_BITS_PER_SETTING {
                    let (was, is) = (x.raw & (1 << i) != 0, y.raw & (1 << i) != 0);
                    if was == is {
                        continue;
                    }
                    let bit = base + i;
                    out.push(Difference {
                        kind: Kind::Flag(bit),
                        id: format!("bit {bit}"),
                        name: table().flag(bit).map_or("unused".to_string(), |f| f.name.clone()),
                        first: on_off(was),
                        second: on_off(is),
                        change: Change::Changed,
                    });
                }
            }
            (Some(x), None) => out.push(Difference {
                kind: Kind::Setting(id),
                id: id.to_string(),
                name: name_of(x),
                first: x.display(),
                second: String::new(),
                change: Change::OnlyFirst,
            }),
            (None, Some(y)) => out.push(Difference {
                kind: Kind::Setting(id),
                id: id.to_string(),
                name: name_of(y),
                first: String::new(),
                second: y.display(),
                change: Change::OnlySecond,
            }),
            (None, None) => {}
        }
    }
    out
}
