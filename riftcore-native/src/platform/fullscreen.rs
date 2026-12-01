//! Why Windows can hide the HUD over League's Fullscreen mode, and what RiftCore can fix.
//!
//! The HUD is a separate always-on-top window. Windows 10/11 show it over a Fullscreen game
//! while the game runs with "fullscreen optimizations" (the default): the game is then
//! presented much like a borderless window and other windows can appear on top. With those
//! optimizations off, League's Fullscreen is truly exclusive and no other window can show over
//! it. Two common settings turn them off:
//! - the "Disable fullscreen optimizations" box in `League of Legends.exe` > Properties >
//!   Compatibility, stored as an AppCompat layer flag in the registry (per user, or for all
//!   users);
//! - the system-wide `HKCU\System\GameConfigStore` tweak from "FPS boost" guides
//!   (`GameDVR_HonorUserFSEBehaviorMode = 1` with `GameDVR_FSEBehavior` or
//!   `GameDVR_FSEBehaviorMode` = 2), which turns them off for every game. Either value alone
//!   is no sign: Windows ships various defaults for them.
//!
//! When Windows still runs League's Fullscreen exclusively, no window can show over it, only
//! overlays injected into the game (which Vanguard blocks). Borderless then gives the HUD the
//! same picture; on Windows 11, "Optimizations for windowed games" (`SwapEffectUpgradeEnable`)
//! also gives Borderless games Fullscreen's fast presentation path.

/// AppCompat layer flag behind the "Disable fullscreen optimizations" checkbox.
pub const FSO_DISABLED_FLAG: &str = "DISABLEDXMAXIMIZEDWINDOWEDMODE";

/// League's game executable (the match itself, not the client).
const LEAGUE_GAME_EXE: &str = "league of legends.exe";

/// Where a compatibility setting is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompatScope {
    /// The signed-in user's settings: RiftCore can change these.
    CurrentUser,
    /// "Change settings for all users": needs administrator rights to change.
    AllUsers,
}

/// One executable's compatibility flags from the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompatEntry {
    pub scope: CompatScope,
    /// Full path of the executable (the registry value name).
    pub exe_path: String,
    /// Space-separated layer flags, e.g. `~ DISABLEDXMAXIMIZEDWINDOWEDMODE`.
    pub flags: String,
}

/// What on this PC stops the HUD from showing over League's Fullscreen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FullscreenBlockers {
    /// League game executables with fullscreen optimizations turned off.
    pub league_entries: Vec<CompatEntry>,
    /// Fullscreen optimizations are turned off for every game (`GameDVR_FSEBehaviorMode = 2`).
    pub disabled_for_all_games: bool,
}

impl FullscreenBlockers {
    pub fn any(&self) -> bool {
        !self.league_entries.is_empty() || self.disabled_for_all_games
    }

    /// True when RiftCore can fix a League entry itself (one stored for the current user).
    pub fn fixable(&self) -> bool {
        self.league_entries
            .iter()
            .any(|entry| entry.scope == CompatScope::CurrentUser)
    }
}

/// True for a path to League's game executable, in any install folder.
pub fn is_league_game_exe(path: &str) -> bool {
    path.trim()
        .rsplit(['\\', '/'])
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(LEAGUE_GAME_EXE))
}

/// True when `flags` turn fullscreen optimizations off.
pub fn has_fso_disabled(flags: &str) -> bool {
    flags
        .split_whitespace()
        .any(|flag| flag.eq_ignore_ascii_case(FSO_DISABLED_FLAG))
}

/// `flags` with fullscreen optimizations turned back on; `None` when nothing but the `~`
/// marker would remain, so the registry value can be deleted.
pub fn without_fso_disabled(flags: &str) -> Option<String> {
    let kept: Vec<&str> = flags
        .split_whitespace()
        .filter(|flag| !flag.eq_ignore_ascii_case(FSO_DISABLED_FLAG))
        .collect();
    if kept.iter().all(|flag| *flag == "~") {
        None
    } else {
        Some(kept.join(" "))
    }
}

/// True when the `GameConfigStore` values turn fullscreen optimizations off for every game:
/// the user's choice is honoured (`GameDVR_HonorUserFSEBehaviorMode = 1`) and that choice is
/// "disabled" (`GameDVR_FSEBehavior` or `GameDVR_FSEBehaviorMode` = 2).
pub fn fso_disabled_for_all_games(
    behavior_mode: Option<u32>,
    behavior: Option<u32>,
    honor_user_mode: Option<u32>,
) -> bool {
    honor_user_mode == Some(1) && (behavior == Some(2) || behavior_mode == Some(2))
}

/// Reads the settings that turn League's Fullscreen into exclusive mode.
pub fn detect() -> FullscreenBlockers {
    FullscreenBlockers {
        league_entries: registry::league_entries()
            .into_iter()
            .filter(|entry| has_fso_disabled(&entry.flags))
            .collect(),
        disabled_for_all_games: fso_disabled_for_all_games(
            registry::game_config_dword("GameDVR_FSEBehaviorMode"),
            registry::game_config_dword("GameDVR_FSEBehavior"),
            registry::game_config_dword("GameDVR_HonorUserFSEBehaviorMode"),
        ),
    }
}

/// Windows 11's "Optimizations for windowed games" (Settings > System > Display > Graphics).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowedGameOptimizations {
    /// Windows 11 or later, where the setting exists.
    pub supported: bool,
    /// Turned on explicitly (`SwapEffectUpgradeEnable=1`).
    pub enabled: bool,
}

/// `DirectXUserGlobalSettings` key for "Optimizations for windowed games".
const SWAP_EFFECT_UPGRADE: &str = "SwapEffectUpgradeEnable";

/// True when a `DirectXUserGlobalSettings` string (`Key=Value;Key=Value;`) turns the
/// windowed-game optimizations on.
pub fn swap_effect_upgrade_enabled(settings: &str) -> bool {
    settings.split(';').any(|pair| {
        pair.split_once('=').is_some_and(|(key, value)| {
            key.trim().eq_ignore_ascii_case(SWAP_EFFECT_UPGRADE) && value.trim() == "1"
        })
    })
}

/// `settings` with the windowed-game optimizations turned on, other entries kept.
pub fn with_swap_effect_upgrade(settings: &str) -> String {
    let mut out: Vec<String> = settings
        .split(';')
        .map(str::trim)
        .filter(|pair| !pair.is_empty())
        .filter(|pair| {
            pair.split_once('=')
                .is_none_or(|(key, _)| !key.trim().eq_ignore_ascii_case(SWAP_EFFECT_UPGRADE))
        })
        .map(str::to_owned)
        .collect();
    out.push(format!("{SWAP_EFFECT_UPGRADE}=1"));
    out.iter().map(|pair| format!("{pair};")).collect()
}

/// True for a Windows 11 (or later) `CurrentBuildNumber`.
pub fn is_windows_11_build(build: &str) -> bool {
    build
        .trim()
        .parse::<u32>()
        .is_ok_and(|build| build >= 22_000)
}

/// Reads whether Borderless games get Fullscreen's presentation path on this PC.
pub fn windowed_game_optimizations() -> WindowedGameOptimizations {
    WindowedGameOptimizations {
        supported: registry::windows_build().is_some_and(|build| is_windows_11_build(&build)),
        enabled: registry::directx_user_settings()
            .is_some_and(|settings| swap_effect_upgrade_enabled(&settings)),
    }
}

/// Turns on Windows 11's "Optimizations for windowed games" for the current user. Applies to
/// games started afterwards.
pub fn enable_windowed_game_optimizations() -> Result<(), String> {
    let current = registry::directx_user_settings().unwrap_or_default();
    registry::set_directx_user_settings(&with_swap_effect_upgrade(&current))
}

/// Turns fullscreen optimizations back on for every League entry stored for the current user.
/// Returns how many were fixed. Entries for all users need administrator rights and are left
/// alone. Takes effect the next time League starts.
pub fn enable_league_optimizations(blockers: &FullscreenBlockers) -> Result<usize, String> {
    let mut fixed = 0;
    for entry in blockers
        .league_entries
        .iter()
        .filter(|entry| entry.scope == CompatScope::CurrentUser)
    {
        registry::set_flags(
            &entry.exe_path,
            without_fso_disabled(&entry.flags).as_deref(),
        )?;
        fixed += 1;
    }
    Ok(fixed)
}

#[cfg(windows)]
mod registry {
    use super::{is_league_game_exe, CompatEntry, CompatScope};
    use std::ffi::c_void;

    type Hkey = *mut c_void;

    // Predefined keys are sign-extended 32-bit values.
    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    const KEY_QUERY_VALUE: u32 = 0x0001;
    const KEY_SET_VALUE: u32 = 0x0002;
    const KEY_WOW64_64KEY: u32 = 0x0100;
    const REG_SZ: u32 = 1;
    const REG_DWORD: u32 = 4;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const ERROR_NO_MORE_ITEMS: i32 = 259;
    /// Longest registry value name, in UTF-16 units (plus the terminator).
    const MAX_VALUE_NAME: usize = 16_384;
    const LAYERS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
    const GAME_CONFIG_STORE: &str = r"System\GameConfigStore";
    const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    const GPU_PREFERENCES: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    const DIRECTX_GLOBAL_SETTINGS: &str = "DirectXUserGlobalSettings";

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            key: Hkey,
            sub_key: *const u16,
            options: u32,
            desired: u32,
            result: *mut Hkey,
        ) -> i32;
        fn RegEnumValueW(
            key: Hkey,
            index: u32,
            name: *mut u16,
            name_len: *mut u32,
            reserved: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            data_len: *mut u32,
        ) -> i32;
        fn RegQueryValueExW(
            key: Hkey,
            name: *const u16,
            reserved: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            data_len: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            key: Hkey,
            name: *const u16,
            reserved: u32,
            kind: u32,
            data: *const u8,
            data_len: u32,
        ) -> i32;
        fn RegDeleteValueW(key: Hkey, name: *const u16) -> i32;
        fn RegCreateKeyExW(
            key: Hkey,
            sub_key: *const u16,
            reserved: u32,
            class: *mut u16,
            options: u32,
            desired: u32,
            security: *const c_void,
            result: *mut Hkey,
            disposition: *mut u32,
        ) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// An open registry key, closed on drop.
    struct Key(Hkey);

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: `self.0` came from a successful `RegOpenKeyExW` and is closed only here.
            unsafe { RegCloseKey(self.0) };
        }
    }

    fn open(root: isize, path: &str, access: u32) -> Option<Key> {
        let path = wide(path);
        let mut key: Hkey = std::ptr::null_mut();
        // SAFETY: `root` is a predefined key, `path` is NUL-terminated and `key` is a valid
        // out-pointer.
        let status = unsafe { RegOpenKeyExW(root as Hkey, path.as_ptr(), 0, access, &mut key) };
        (status == ERROR_SUCCESS).then_some(Key(key))
    }

    /// Compatibility entries for League's game executable, for this user and for all users.
    pub fn league_entries() -> Vec<CompatEntry> {
        let mut entries = Vec::new();
        for (scope, root, view) in [
            (CompatScope::CurrentUser, HKEY_CURRENT_USER, 0),
            (CompatScope::AllUsers, HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        ] {
            let Some(key) = open(root, LAYERS, KEY_QUERY_VALUE | view) else {
                continue;
            };
            let mut name = vec![0u16; MAX_VALUE_NAME];
            let mut data = vec![0u8; 4096];
            for index in 0..10_000 {
                let mut name_len = name.len() as u32;
                let mut data_len = data.len() as u32;
                let mut kind = 0u32;
                // SAFETY: both buffers are valid for the lengths passed with them.
                let status = unsafe {
                    RegEnumValueW(
                        key.0,
                        index,
                        name.as_mut_ptr(),
                        &mut name_len,
                        std::ptr::null_mut(),
                        &mut kind,
                        data.as_mut_ptr(),
                        &mut data_len,
                    )
                };
                if status == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if status != ERROR_SUCCESS || kind != REG_SZ {
                    continue;
                }
                let exe_path =
                    String::from_utf16_lossy(&name[..(name_len as usize).min(name.len())]);
                if !is_league_game_exe(&exe_path) {
                    continue;
                }
                let units: Vec<u16> = data[..(data_len as usize).min(data.len())]
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .take_while(|unit| *unit != 0)
                    .collect();
                entries.push(CompatEntry {
                    scope,
                    exe_path,
                    flags: String::from_utf16_lossy(&units),
                });
            }
        }
        entries
    }

    /// A DWORD value under `HKCU\System\GameConfigStore`, when set.
    pub fn game_config_dword(name: &str) -> Option<u32> {
        let key = open(HKEY_CURRENT_USER, GAME_CONFIG_STORE, KEY_QUERY_VALUE)?;
        let name = wide(name);
        let mut value = 0u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        let mut kind = 0u32;
        // SAFETY: `value` is a valid 4-byte buffer and `len` says so.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                (&mut value as *mut u32).cast(),
                &mut len,
            )
        };
        (status == ERROR_SUCCESS && kind == REG_DWORD).then_some(value)
    }

    /// A string (REG_SZ) value of an open key.
    fn string_value(key: &Key, name: &str) -> Option<String> {
        let name = wide(name);
        let mut data = vec![0u8; 4096];
        let mut len = data.len() as u32;
        let mut kind = 0u32;
        // SAFETY: `data` is valid for `len` bytes.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                data.as_mut_ptr(),
                &mut len,
            )
        };
        if status != ERROR_SUCCESS || kind != REG_SZ {
            return None;
        }
        let units: Vec<u16> = data[..(len as usize).min(data.len())]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    /// Windows' `CurrentBuildNumber`, e.g. "22631".
    pub fn windows_build() -> Option<String> {
        let key = open(
            HKEY_LOCAL_MACHINE,
            CURRENT_VERSION,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
        )?;
        string_value(&key, "CurrentBuildNumber")
    }

    /// The current user's `DirectXUserGlobalSettings`, when set.
    pub fn directx_user_settings() -> Option<String> {
        let key = open(HKEY_CURRENT_USER, GPU_PREFERENCES, KEY_QUERY_VALUE)?;
        string_value(&key, DIRECTX_GLOBAL_SETTINGS)
    }

    /// Writes the current user's `DirectXUserGlobalSettings`, creating the key if needed.
    pub fn set_directx_user_settings(settings: &str) -> Result<(), String> {
        let path = wide(GPU_PREFERENCES);
        let mut raw: Hkey = std::ptr::null_mut();
        // SAFETY: `path` is NUL-terminated, the optional pointers are null and `raw` is a
        // valid out-pointer.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER as Hkey,
                path.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut raw,
                std::ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "Could not open the graphics settings (error {status})"
            ));
        }
        let key = Key(raw);
        let name = wide(DIRECTX_GLOBAL_SETTINGS);
        let data = wide(settings);
        // SAFETY: `data` is a NUL-terminated UTF-16 string of `data.len()` units.
        let status = unsafe {
            RegSetValueExW(
                key.0,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("Windows refused the change (error {status})"))
        }
    }

    /// Writes `flags` for `exe_path` in the current user's settings, or deletes the value
    /// when `flags` is `None`.
    pub fn set_flags(exe_path: &str, flags: Option<&str>) -> Result<(), String> {
        let key = open(HKEY_CURRENT_USER, LAYERS, KEY_SET_VALUE)
            .ok_or_else(|| "Could not open Windows' compatibility settings".to_string())?;
        let name = wide(exe_path);
        let status = match flags {
            // SAFETY: `name` is NUL-terminated.
            None => match unsafe { RegDeleteValueW(key.0, name.as_ptr()) } {
                ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                status => status,
            },
            Some(flags) => {
                let data = wide(flags);
                // SAFETY: `data` is a NUL-terminated UTF-16 string of `data.len()` units.
                unsafe {
                    RegSetValueExW(
                        key.0,
                        name.as_ptr(),
                        0,
                        REG_SZ,
                        data.as_ptr().cast(),
                        (data.len() * 2) as u32,
                    )
                }
            }
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("Windows refused the change (error {status})"))
        }
    }
}

#[cfg(not(windows))]
mod registry {
    use super::CompatEntry;

    pub fn league_entries() -> Vec<CompatEntry> {
        Vec::new()
    }

    pub fn game_config_dword(_name: &str) -> Option<u32> {
        None
    }

    pub fn windows_build() -> Option<String> {
        None
    }

    pub fn directx_user_settings() -> Option<String> {
        None
    }

    pub fn set_directx_user_settings(_settings: &str) -> Result<(), String> {
        Err("Optimizations for windowed games are a Windows setting".to_string())
    }

    pub fn set_flags(_exe_path: &str, _flags: Option<&str>) -> Result<(), String> {
        Err("Fullscreen optimizations are a Windows setting".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_league_game_exe_in_any_folder() {
        assert!(is_league_game_exe(
            r"C:\Riot Games\League of Legends\Game\League of Legends.exe"
        ));
        assert!(is_league_game_exe(
            r"D:\Games\LoL\Game\league of legends.EXE"
        ));
        assert!(!is_league_game_exe(
            r"C:\Riot Games\League of Legends\LeagueClient.exe"
        ));
        assert!(!is_league_game_exe(
            r"C:\Games\Not League of Legends.exe.bak"
        ));
    }

    #[test]
    fn finds_and_removes_the_fullscreen_optimizations_flag() {
        assert!(has_fso_disabled("~ DISABLEDXMAXIMIZEDWINDOWEDMODE"));
        assert!(has_fso_disabled(
            "~ HIGHDPIAWARE disabledxmaximizedwindowedmode"
        ));
        assert!(!has_fso_disabled("~ HIGHDPIAWARE"));
        // Only the marker would be left: delete the value.
        assert_eq!(
            without_fso_disabled("~ DISABLEDXMAXIMIZEDWINDOWEDMODE"),
            None
        );
        assert_eq!(without_fso_disabled("DISABLEDXMAXIMIZEDWINDOWEDMODE"), None);
        // Other flags stay.
        assert_eq!(
            without_fso_disabled("~ DISABLEDXMAXIMIZEDWINDOWEDMODE HIGHDPIAWARE"),
            Some("~ HIGHDPIAWARE".to_string())
        );
    }

    /// Runs the real registry reads on Windows (the release workflow's test run): the FFI must
    /// not crash, and whatever it reports must be a League entry with the flag set.
    #[cfg(windows)]
    #[test]
    fn registry_reads_work_on_windows() {
        let blockers = detect();
        for entry in &blockers.league_entries {
            assert!(is_league_game_exe(&entry.exe_path), "{entry:?}");
            assert!(has_fso_disabled(&entry.flags), "{entry:?}");
        }
        // Every supported Windows has a build number; reading the DirectX value must not crash.
        assert!(registry::windows_build().is_some());
        let _ = windowed_game_optimizations();
    }

    #[test]
    fn all_games_tweak_needs_the_honour_flag() {
        // The usual "disable FSO" tweak: honour the user's mode, and that mode is disabled.
        assert!(fso_disabled_for_all_games(Some(2), Some(2), Some(1)));
        assert!(fso_disabled_for_all_games(None, Some(2), Some(1)));
        assert!(fso_disabled_for_all_games(Some(2), None, Some(1)));
        // A lone FSEBehaviorMode = 2 is a common Windows default, not a tweak.
        assert!(!fso_disabled_for_all_games(Some(2), None, None));
        assert!(!fso_disabled_for_all_games(Some(2), Some(2), Some(0)));
        assert!(!fso_disabled_for_all_games(Some(0), Some(0), Some(1)));
    }

    #[test]
    fn windowed_game_optimizations_string() {
        assert!(swap_effect_upgrade_enabled("SwapEffectUpgradeEnable=1;"));
        assert!(swap_effect_upgrade_enabled(
            "VRROptimizeEnable=0;SwapEffectUpgradeEnable=1;"
        ));
        assert!(!swap_effect_upgrade_enabled("SwapEffectUpgradeEnable=0;"));
        assert!(!swap_effect_upgrade_enabled(""));
        assert_eq!(with_swap_effect_upgrade(""), "SwapEffectUpgradeEnable=1;");
        assert_eq!(
            with_swap_effect_upgrade("VRROptimizeEnable=0;SwapEffectUpgradeEnable=0;"),
            "VRROptimizeEnable=0;SwapEffectUpgradeEnable=1;"
        );
        assert_eq!(
            with_swap_effect_upgrade("VRROptimizeEnable=0"),
            "VRROptimizeEnable=0;SwapEffectUpgradeEnable=1;"
        );
        assert!(is_windows_11_build("22631"));
        assert!(is_windows_11_build("26100"));
        assert!(!is_windows_11_build("19045"));
        assert!(!is_windows_11_build("not a build"));
    }

    #[test]
    fn only_current_user_entries_are_fixable() {
        let entry = |scope| CompatEntry {
            scope,
            exe_path: r"C:\Riot Games\League of Legends\Game\League of Legends.exe".into(),
            flags: "~ DISABLEDXMAXIMIZEDWINDOWEDMODE".into(),
        };
        let all_users = FullscreenBlockers {
            league_entries: vec![entry(CompatScope::AllUsers)],
            disabled_for_all_games: false,
        };
        assert!(all_users.any() && !all_users.fixable());
        // Nothing for the current user: nothing is written.
        assert_eq!(enable_league_optimizations(&all_users), Ok(0));
        let mine = FullscreenBlockers {
            league_entries: vec![entry(CompatScope::CurrentUser)],
            disabled_for_all_games: false,
        };
        assert!(mine.fixable());
        assert!(!FullscreenBlockers::default().any());
        let global = FullscreenBlockers {
            disabled_for_all_games: true,
            ..Default::default()
        };
        assert!(global.any() && !global.fixable());
    }
}
