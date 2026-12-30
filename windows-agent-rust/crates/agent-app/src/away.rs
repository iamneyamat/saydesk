//! Is this PC ready to be left alone? Reads how Windows is set, so the
//! list on the Phone page shows what is really done.

/// Minutes until something happens by itself; 0 = never.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Power {
    pub screen_off_after: Option<u32>,
    pub sleep_after: Option<u32>,
    pub password_after_sleep: Option<bool>,
}

impl Power {
    pub fn never_sleeps(&self) -> bool {
        self.sleep_after == Some(0)
    }
    pub fn screen_goes_off(&self) -> bool {
        self.screen_off_after.is_some_and(|m| m > 0)
    }
}

#[cfg(windows)]
pub fn power() -> Power {
    use windows::core::GUID;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::System::Power::{PowerGetActiveScheme, PowerReadACValueIndex};

    const VIDEO: GUID = GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
    const SCREEN_OFF: GUID = GUID::from_u128(0x3c0bc021_c8a8_4e07_a973_6b14cbcb2b7e);
    const SLEEP: GUID = GUID::from_u128(0x238c9fa8_0aad_41ed_83f4_97be242c8f20);
    const SLEEP_AFTER: GUID = GUID::from_u128(0x29f6c1db_86da_48c5_9fdb_f2b67b1f44da);
    const NO_GROUP: GUID = GUID::from_u128(0xfea3413e_7e05_4911_9a71_700331f1c294);
    const PASSWORD: GUID = GUID::from_u128(0x0e796bdb_100d_47d6_a2d5_f7d2daa51f51);

    let mut scheme: *mut GUID = std::ptr::null_mut();
    // SAFETY: Windows allocates `scheme`; it is freed below.
    if unsafe { PowerGetActiveScheme(None, &mut scheme) }.is_err() || scheme.is_null() {
        return Power::default();
    }
    let read = |group: &GUID, setting: &GUID| {
        let mut value = 0u32;
        // SAFETY: every pointer lives until the call returns.
        unsafe { PowerReadACValueIndex(None, Some(scheme), Some(group), Some(setting), &mut value) }
            .is_ok()
            .then_some(value)
    };
    let found = Power {
        screen_off_after: read(&VIDEO, &SCREEN_OFF).map(|s| s / 60),
        sleep_after: read(&SLEEP, &SLEEP_AFTER).map(|s| s / 60),
        password_after_sleep: read(&NO_GROUP, &PASSWORD).map(|v| v == 1),
    };
    // SAFETY: allocated by PowerGetActiveScheme, not used after this.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(scheme as *mut _)));
    }
    found
}

#[cfg(not(windows))]
pub fn power() -> Power {
    Power::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_is_never_shown_as_done() {
        let nothing = Power::default();
        assert!(!nothing.never_sleeps() && !nothing.screen_goes_off());
        let set = Power { screen_off_after: Some(10), sleep_after: Some(0), password_after_sleep: Some(true) };
        assert!(set.never_sleeps() && set.screen_goes_off());
        assert!(!Power { sleep_after: Some(30), ..set }.never_sleeps());
    }

    #[cfg(windows)]
    #[test]
    fn windows_tells_how_it_is_set() {
        assert!(power().sleep_after.is_some());
    }
}
