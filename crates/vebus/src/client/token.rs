use crate::write::Grant;

#[derive(Debug)]
pub struct Unlocked {
    _sealed: (),
    grant: Grant,
}

#[derive(Debug)]
pub struct SessionProof {
    address: u8,
    grant: Grant,
}

impl SessionProof {
    pub(in crate::client) fn issue(address: u8, grant: Grant) -> SessionProof {
        SessionProof { address, grant }
    }

    pub fn address(&self) -> u8 {
        self.address
    }

    pub fn grant(&self) -> Grant {
        self.grant
    }

    pub fn target(&self) -> Option<crate::write::Target> {
        match self.grant {
            Grant::Write(target) => Some(target),
            _ => None,
        }
    }
}

impl Unlocked {
    pub(in crate::client) fn for_session(proof: &SessionProof) -> Unlocked {
        Unlocked { _sealed: (), grant: proof.grant }
    }

    pub fn grant(&self) -> Grant {
        self.grant
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Tag, WinmonMode};
    use crate::scale::SettingInfo;
    use crate::special::{BolLimits, CurrentLimit, PanelState, SwitchState};
    use crate::table::table;
    use crate::write::{
        Target, ViaIdPlan, WritePlan, reset_devices, send_bol, send_panel_state, write_setting,
        write_via_id,
    };

    #[test]
    fn a_token_for_one_command_encodes_no_other() {
        let info = SettingInfo {
            sc: -100,
            offset: 0,
            default: 2880,
            minimum: 1900,
            maximum: 3200,
            access_level: None,
        };
        let plan = WritePlan::setting(table(), 2, 2840, 2880, Some(&info)).unwrap();
        let via = ViaIdPlan::new(plan.clone(), WinmonMode::Long, 2_629_459, false).unwrap();
        let limits = BolLimits { charge_voltage: Some(5600), ..Default::default() };
        let panel = PanelState {
            switch: SwitchState::On,
            limit: CurrentLimit::Pot { value: 0xC0, scale: 0x10 },
            flags: 1,
        };
        let grants = [
            Grant::Write(Target::Setting(2)),
            Grant::Write(Target::Setting(3)),
            Grant::Reset(0),
            Grant::Reset(7),
            Grant::Bol,
            Grant::PanelState,
        ];
        for grant in grants {
            let token = Unlocked::for_session(&SessionProof::issue(0, grant));
            let write = grant == Grant::Write(Target::Setting(2));
            assert_eq!(write_setting(&token, &plan).is_some(), write, "{grant:?}");
            assert_eq!(write_via_id(&token, &via, Tag::X).is_some(), write, "{grant:?}");
            assert_eq!(reset_devices(&token, 0).is_some(), grant == Grant::Reset(0), "{grant:?}");
            assert_eq!(send_bol(&token, &limits).is_some(), grant == Grant::Bol, "{grant:?}");
            assert_eq!(
                send_panel_state(&token, &panel).is_some(),
                grant == Grant::PanelState,
                "{grant:?}"
            );
        }
    }
}
