use crate::rows::Kind;
use device::Setting;
use std::collections::{BTreeMap, BTreeSet};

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

fn name_of(setting: &Setting) -> String {
    if setting.name.is_empty() {
        format!("setting {}", setting.key())
    } else {
        setting.name.clone()
    }
}

fn on_off(on: bool) -> String {
    if on { "on".into() } else { "off".into() }
}

fn one_sided(s: &Setting, change: Change) -> Difference {
    let (first, second) = match change {
        Change::OnlySecond => (String::new(), s.display()),
        _ => (s.display(), String::new()),
    };
    Difference { kind: Kind::Setting(s.id), id: s.key(), name: name_of(s), first, second, change }
}

pub fn diff(first: &[Setting], second: &[Setting]) -> Vec<Difference> {
    let a: BTreeMap<u16, &Setting> = first.iter().map(|s| (s.id, s)).collect();
    let b: BTreeMap<u16, &Setting> = second.iter().map(|s| (s.id, s)).collect();
    let ids: BTreeSet<u16> = a.keys().chain(b.keys()).copied().collect();
    let mut out = Vec::new();
    for id in ids {
        match (a.get(&id), b.get(&id)) {
            (Some(x), Some(y)) => {
                if x.raw == y.raw {
                    continue;
                }
                out.push(Difference {
                    kind: Kind::Setting(id),
                    id: x.key(),
                    name: name_of(x),
                    first: x.display(),
                    second: y.display(),
                    change: Change::Changed,
                });
                for (i, flag) in x.flags.iter().enumerate() {
                    let (was, is) = (x.raw & (1 << i) != 0, y.raw & (1 << i) != 0);
                    if was != is {
                        out.push(Difference {
                            kind: Kind::Flag(flag.bit),
                            id: format!("bit {}", flag.bit),
                            name: flag.name.clone(),
                            first: on_off(was),
                            second: on_off(is),
                            change: Change::Changed,
                        });
                    }
                }
            }
            (Some(x), None) => out.push(one_sided(x, Change::OnlyFirst)),
            (None, Some(y)) => out.push(one_sided(y, Change::OnlySecond)),
            (None, None) => {}
        }
    }
    out
}
