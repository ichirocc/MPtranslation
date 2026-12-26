//! What decides the speed besides the program: Windows' version, the power supply, the battery
//! saver and the power mode. Written into the speed check, before and after it runs.

/// As GetSystemPowerStatus gives them, and the power mode's GUID from the registry.
#[derive(Clone, Default)]
pub struct Power {
    /// 0 battery, 1 mains, 255 unknown
    pub ac: u8,
    /// 255 unknown
    pub percent: u8,
    pub saver: bool,
    pub has_battery: bool,
    pub mode: String,
}

pub fn power_line(p: &Power) -> String {
    let supply = match p.ac {
        0 => "電池で動作",
        1 => "コンセントにつないでいる",
        _ => "不明",
    };
    let mut s = format!("電源: {supply}");
    if !p.has_battery {
        s.push_str("、電池なし");
    } else if p.percent <= 100 {
        s.push_str(&format!("、残り {}%", p.percent));
    }
    s.push_str(if p.saver {
        "、電池の節約 オン"
    } else {
        "、電池の節約 オフ"
    });
    s.push_str("、電源モード ");
    s.push_str(match p.mode.to_lowercase().trim_matches(['{', '}']) {
        "" => "不明",
        "00000000-0000-0000-0000-000000000000" => "バランス",
        "961cc777-2547-4f9d-8174-7d86181b8a7a" => "電力の効率優先",
        "ded574b5-45a0-4f42-8737-46345c09c238" => "最高のパフォーマンス",
        "3af9b8d9-7c97-431d-ad78-34a8bfea439f" => "高パフォーマンス",
        _ => "ほか",
    });
    s
}

#[cfg(windows)]
mod read {
    use super::Power;
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };

    fn text(key: PCWSTR, name: PCWSTR) -> Option<String> {
        let mut buf = [0u16; 128];
        let mut n = std::mem::size_of_val(&buf) as u32;
        let to = Some(buf.as_mut_ptr().cast());
        // SAFETY: buf holds n bytes and outlives the call
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key,
                name,
                RRF_RT_REG_SZ,
                None,
                to,
                Some(&mut n),
            )
        };
        let s = String::from_utf16_lossy(&buf[..(n as usize / 2).min(buf.len())]);
        r.is_ok().then(|| s.trim_end_matches('\0').to_string())
    }

    fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
        let mut v = 0u32;
        let mut n = 4u32;
        let to = Some((&raw mut v).cast());
        // SAFETY: v holds n bytes and outlives the call
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key,
                name,
                RRF_RT_REG_DWORD,
                None,
                to,
                Some(&mut n),
            )
        };
        r.is_ok().then_some(v)
    }

    pub fn power() -> Power {
        let mut s = SYSTEM_POWER_STATUS::default();
        // SAFETY: s is a valid place for the answer
        if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
            return Power {
                ac: 255,
                percent: 255,
                ..Power::default()
            };
        }
        let mode = if s.ACLineStatus == 0 {
            w!("ActiveOverlayDcPowerScheme")
        } else {
            w!("ActiveOverlayAcPowerScheme")
        };
        Power {
            ac: s.ACLineStatus,
            percent: s.BatteryLifePercent,
            saver: s.SystemStatusFlag == 1,
            has_battery: s.BatteryFlag & 128 == 0,
            mode: text(
                w!(r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes"),
                mode,
            )
            .unwrap_or_default(),
        }
    }

    pub fn windows_line() -> String {
        let key = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let build = text(key, w!("CurrentBuildNumber")).unwrap_or_else(|| "不明".into());
        let release = text(key, w!("DisplayVersion")).unwrap_or_default();
        let update = number(key, w!("UBR")).map_or(String::new(), |u| format!(".{u}"));
        format!("Windows: {release} ビルド {build}{update}")
    }
}
#[cfg(windows)]
pub use read::{power, windows_line};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_power_supply_in_words() {
        let mut p = Power {
            ac: 0,
            percent: 63,
            saver: true,
            has_battery: true,
            mode: "961cc777-2547-4f9d-8174-7d86181b8a7a".into(),
        };
        assert_eq!(
            power_line(&p),
            "電源: 電池で動作、残り 63%、電池の節約 オン、電源モード 電力の効率優先"
        );
        p = Power {
            ac: 1,
            percent: 255,
            mode: "{DED574B5-45A0-4F42-8737-46345C09C238}".into(),
            ..Power::default()
        };
        assert_eq!(
            power_line(&p),
            "電源: コンセントにつないでいる、電池なし、電池の節約 オフ、電源モード 最高のパフォーマンス"
        );
        p.mode.clear();
        assert!(power_line(&p).ends_with("電源モード 不明"));
    }

    #[cfg(windows)]
    #[test]
    fn this_pc_answers() {
        let line = windows_line();
        println!("{line}\n{}", power_line(&power()));
        assert!(!line.contains("不明"), "{line}");
    }
}
