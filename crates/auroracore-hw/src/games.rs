use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_DISCOVERED_GAMES: usize = 200;
const MAX_SCAN_DEPTH: usize = 3;

const IGNORED_EXE_PREFIXES: &[&str] = &[
    "unins",
    "crash",
    "unitycrashhandler",
    "ue4prereq",
    "ueprereq",
    "vc_redist",
    "vcredist",
    "dxsetup",
    "dotnet",
    "easyanticheat",
    "battleye",
    "beservice",
    "launcher",
    "updater",
    "redist",
    "setup",
    "install",
];

/// Launcher/storefront source for an installed game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameLauncher {
    Steam,
    Epic,
    Gog,
    Xbox,
    Ea,
    BattleNet,
    Ubisoft,
}

/// Installed game entry discovered on disk for quick profile creation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredGame {
    pub name: String,
    pub exe_name: String,
    pub install_dir: String,
    pub launcher: GameLauncher,
}

/// Scans standard Windows game launcher directories and returns deduplicated installed games.
pub fn scan_installed_games() -> Vec<DiscoveredGame> {
    let mut results = Vec::new();

    for root in steam_candidate_roots() {
        results.extend(scan_steam_root(&root));
    }

    if let Some(pd) = std::env::var_os("ProgramData").filter(|v| !v.is_empty()) {
        let epic_dir = PathBuf::from(&pd)
            .join("Epic")
            .join("EpicGamesLauncher")
            .join("Data")
            .join("Manifests");
        results.extend(scan_epic_manifests_dir(&epic_dir));
    }

    for (dir, launcher) in simple_launcher_dirs() {
        results.extend(scan_simple_games_dir(&dir, launcher));
    }

    dedup_and_sort(results)
}

fn steam_candidate_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)").filter(|v| !v.is_empty()) {
        roots.push(PathBuf::from(pf86).join("Steam"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles").filter(|v| !v.is_empty()) {
        roots.push(PathBuf::from(pf).join("Steam"));
    }
    roots
}

fn simple_launcher_dirs() -> Vec<(PathBuf, GameLauncher)> {
    let mut dirs = Vec::new();
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)").filter(|v| !v.is_empty()) {
        let base = PathBuf::from(pf86);
        dirs.push((base.join("GOG Galaxy").join("Games"), GameLauncher::Gog));
        dirs.push((
            base.join("Ubisoft").join("Ubisoft Game Launcher").join("games"),
            GameLauncher::Ubisoft,
        ));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles").filter(|v| !v.is_empty()) {
        let base = PathBuf::from(pf);
        dirs.push((base.join("EA Games"), GameLauncher::Ea));
        dirs.push((base.join("GOG Games"), GameLauncher::Gog));
    }
    for drive in ["C:\\", "D:\\", "E:\\"] {
        let xbox = PathBuf::from(drive).join("XboxGames");
        if xbox.is_dir() {
            dirs.push((xbox, GameLauncher::Xbox));
        }
        let gog = PathBuf::from(drive).join("GOG Games");
        if gog.is_dir() {
            dirs.push((gog, GameLauncher::Gog));
        }
    }
    dirs
}

/// Parses a Steam root (`steamapps/libraryfolders.vdf` + `appmanifest_*.acf`) and locates main `.exe` files.
pub fn scan_steam_root(steam_root: &Path) -> Vec<DiscoveredGame> {
    let mut games = Vec::new();
    let vdf_path = steam_root.join("steamapps").join("libraryfolders.vdf");
    let mut library_paths = vec![steam_root.to_path_buf()];

    if let Ok(vdf) = fs::read_to_string(&vdf_path) {
        for lib in parse_steam_library_paths(&vdf) {
            if !library_paths.iter().any(|p| p == &lib) {
                library_paths.push(lib);
            }
        }
    }

    for lib in library_paths {
        let steamapps = lib.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !fname.starts_with("appmanifest_") || !fname.ends_with(".acf") {
                continue;
            }
            let Ok(acf) = fs::read_to_string(&path) else {
                continue;
            };
            let Some((name, installdir)) = parse_steam_acf(&acf) else {
                continue;
            };
            if name.eq_ignore_ascii_case("Steamworks Common Redistributables") {
                continue;
            }
            let game_dir = steamapps.join("common").join(&installdir);
            if let Some(exe_name) = find_primary_exe(&game_dir) {
                games.push(DiscoveredGame {
                    name,
                    exe_name,
                    install_dir: game_dir.to_string_lossy().into_owned(),
                    launcher: GameLauncher::Steam,
                });
            }
        }
    }
    games
}

fn parse_steam_library_paths(vdf: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in vdf.lines() {
        if let Some((key, val)) = parse_vdf_kv(line) {
            if key.eq_ignore_ascii_case("path") && !val.is_empty() {
                paths.push(PathBuf::from(val.replace("\\\\", "\\")));
            }
        }
    }
    paths
}

fn parse_steam_acf(acf: &str) -> Option<(String, String)> {
    let mut name = None;
    let mut installdir = None;
    for line in acf.lines() {
        if let Some((key, val)) = parse_vdf_kv(line) {
            if key.eq_ignore_ascii_case("name") {
                name = Some(val);
            } else if key.eq_ignore_ascii_case("installdir") {
                installdir = Some(val);
            }
        }
    }
    Some((name?, installdir?))
}

fn parse_vdf_kv(line: &str) -> Option<(String, String)> {
    let mut parts = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut token = String::new();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    if let Some(next_ch) = chars.next() {
                        token.push(next_ch);
                    }
                } else if ch == '"' {
                    break;
                } else {
                    token.push(ch);
                }
            }
            parts.push(token);
            if parts.len() == 2 {
                return Some((parts.remove(0), parts.remove(0)));
            }
        }
    }
    None
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicManifest {
    display_name: Option<String>,
    install_location: Option<String>,
    launch_executable: Option<String>,
}

/// Parses Epic Games Store `*.item` JSON manifests inside `dir`.
pub fn scan_epic_manifests_dir(dir: &Path) -> Vec<DiscoveredGame> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut games = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("item") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<EpicManifest>(&raw) else {
            continue;
        };
        let (Some(name), Some(install_dir)) = (manifest.display_name, manifest.install_location)
        else {
            continue;
        };
        let exe_from_manifest = manifest
            .launch_executable
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .filter(|e| !is_ignored_exe(e));
        let exe_name = exe_from_manifest.or_else(|| find_primary_exe(Path::new(&install_dir)));
        if let Some(exe_name) = exe_name {
            games.push(DiscoveredGame {
                name,
                exe_name,
                install_dir,
                launcher: GameLauncher::Epic,
            });
        }
    }
    games
}

/// Scans immediate subdirectories of `root`, picking the primary `.exe` in each game folder.
pub fn scan_simple_games_dir(root: &Path, launcher: GameLauncher) -> Vec<DiscoveredGame> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut games = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        if let Some(exe_name) = find_primary_exe(&path) {
            games.push(DiscoveredGame {
                name,
                exe_name,
                install_dir: path.to_string_lossy().into_owned(),
                launcher,
            });
        }
    }
    games
}

fn is_ignored_exe(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if !lower.ends_with(".exe") {
        return true;
    }
    IGNORED_EXE_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix) || lower.contains("crashhandler"))
}

fn find_primary_exe(dir: &Path) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }
    let mut best: Option<(u64, String)> = None;
    collect_best_exe(dir, 0, &mut best);
    best.map(|(_, name)| name)
}

fn collect_best_exe(dir: &Path, depth: usize, best: &mut Option<(u64, String)>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_best_exe(&path, depth + 1, best);
        } else if meta.is_file() {
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if is_ignored_exe(fname) {
                continue;
            }
            let size = meta.len();
            if best.as_ref().is_none_or(|(best_size, _)| size > *best_size) {
                *best = Some((size, fname.to_owned()));
            }
        }
    }
}

fn dedup_and_sort(games: Vec<DiscoveredGame>) -> Vec<DiscoveredGame> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for game in games {
        let key = game.exe_name.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(game);
        }
    }
    out.sort_by_key(|a| a.name.to_ascii_lowercase());
    out.truncate(MAX_DISCOVERED_GAMES);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scan_steam_root_parses_vdf_acf_and_filters_helpers() {
        let root = std::env::temp_dir().join(format!("auroracore-steam-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let steamapps = root.join("steamapps");
        let game_dir = steamapps.join("common").join("Cyberpunk 2077");
        fs::create_dir_all(game_dir.join("bin").join("x64")).unwrap();

        let escaped_root = root.to_string_lossy().replace('\\', "\\\\");
        fs::write(
            steamapps.join("libraryfolders.vdf"),
            format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{escaped_root}\"\n\t}}\n}}"),
        )
        .unwrap();
        fs::write(
            steamapps.join("appmanifest_1091500.acf"),
            "\"AppState\"\n{\n\t\"name\"\t\t\"Cyberpunk 2077\"\n\t\"installdir\"\t\t\"Cyberpunk 2077\"\n}",
        )
        .unwrap();
        fs::write(game_dir.join("unins000.exe"), vec![0u8; 4096]).unwrap();
        fs::write(game_dir.join("UnityCrashHandler64.exe"), vec![0u8; 4096]).unwrap();
        fs::write(
            game_dir.join("bin").join("x64").join("Cyberpunk2077.exe"),
            vec![0u8; 512],
        )
        .unwrap();

        let found = scan_steam_root(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Cyberpunk 2077");
        assert_eq!(found[0].exe_name, "Cyberpunk2077.exe");
        assert_eq!(found[0].launcher, GameLauncher::Steam);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_scan_epic_manifests_dir_parses_item_json() {
        let root = std::env::temp_dir().join(format!("auroracore-epic-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();

        fs::write(
            root.join("abc.item"),
            r#"{
                "DisplayName": "Alan Wake 2",
                "InstallLocation": "C:\\Games\\AlanWake2",
                "LaunchExecutable": "AlanWake2.exe"
            }"#,
        )
        .unwrap();

        let found = scan_epic_manifests_dir(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Alan Wake 2");
        assert_eq!(found[0].exe_name, "AlanWake2.exe");
        assert_eq!(found[0].launcher, GameLauncher::Epic);

        let _ = fs::remove_dir_all(&root);
    }
}
