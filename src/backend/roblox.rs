use super::background::Progress;
use super::download::{
    download_file, remove_directory_if_present, replace_directory, stop_others_from_writing,
};
use super::req_agent::api_agent;
use super::{fast_flags, native_arm64, paths};
use crate::state::Client;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::path::PathBuf;

const LATEST_RELEASE_BASE_URL: &str = "https://clientsettingscdn.roblox.com/v2/client-version";

#[cfg(target_os = "windows")]
const DOWNLOAD_BASE_URL: &str = "https://setup.rbxcdn.com/win";
#[cfg(not(target_os = "windows"))]
const DOWNLOAD_BASE_URL: &str = "https://setup.rbxcdn.com/mac";

const INSTALLED_RELEASE_FILE: &str = "release.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RobloxRelease {
    pub version: String,
    pub client_version_upload: String,
}

#[cfg(not(target_os = "windows"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Build {
    #[default]
    Intel,
    Arm64,
}

#[cfg(not(target_os = "windows"))]
impl Build {
    pub fn for_this_computer() -> Self {
        match std::env::consts::ARCH {
            "aarch64" if native_arm64::roblox_arm64_runs_natively() => Build::Arm64,
            _ => Build::Intel,
        }
    }

    fn download_url(self, archive_name: &str) -> String {
        match self {
            Build::Intel => format!("{DOWNLOAD_BASE_URL}/{archive_name}"),
            Build::Arm64 => format!("{DOWNLOAD_BASE_URL}/arm64/{archive_name}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[cfg(target_os = "windows")]
struct InstalledRelease {
    #[serde(flatten)]
    release: RobloxRelease,
}

#[derive(Serialize, Deserialize)]
#[cfg(not(target_os = "windows"))]
struct InstalledRelease {
    #[serde(flatten)]
    release: RobloxRelease,
    #[serde(default)]
    build: Build,
}

struct ClientFiles {
    release_channel: &'static str,
    archive_suffix: &'static str,
    app_name: &'static str,
    executable_inside_app: &'static str,
    directory: PathBuf,
}

fn files_of(client: Client) -> ClientFiles {
    #[cfg(target_os = "windows")]
    match client {
        Client::Player => ClientFiles {
            release_channel: "WindowsPlayer",
            archive_suffix: "RobloxPlayer.zip",
            app_name: "RobloxPlayerBeta.exe",
            executable_inside_app: "RobloxPlayerBeta.exe",
            directory: paths::roblox_directory(),
        },
        Client::Studio => ClientFiles {
            release_channel: "WindowsStudio",
            archive_suffix: "RobloxStudio.zip",
            app_name: "RobloxStudioBeta.exe",
            executable_inside_app: "RobloxStudioBeta.exe",
            directory: paths::studio_directory(),
        },
    }

    #[cfg(not(target_os = "windows"))]
    match client {
        Client::Player => ClientFiles {
            release_channel: "MacPlayer",
            archive_suffix: "RobloxPlayer.zip",
            app_name: "RobloxPlayer.app",
            executable_inside_app: "Contents/MacOS/RobloxPlayer",
            directory: paths::roblox_directory(),
        },
        Client::Studio => ClientFiles {
            release_channel: "MacStudio",
            archive_suffix: "RobloxStudioApp.zip",
            app_name: "RobloxStudio.app",
            executable_inside_app: "Contents/MacOS/RobloxStudio",
            directory: paths::studio_directory(),
        },
    }
}

pub fn app_path(client: Client) -> PathBuf {
    let files = files_of(client);
    files.directory.join(files.app_name)
}

pub fn installed_release(client: Client) -> Option<RobloxRelease> {
    let files = files_of(client);
    if !app_path(client).join(files.executable_inside_app).is_file() {
        return None;
    }
    let release = fs::read_to_string(files.directory.join(INSTALLED_RELEASE_FILE)).ok()?;
    let installed: InstalledRelease = toml::from_str(&release).ok()?;
    #[cfg(not(target_os = "windows"))]
    if installed.build != Build::for_this_computer() {
        return None;
    }
    Some(installed.release)
}

pub fn latest_release(client: Client) -> anyhow::Result<RobloxRelease> {
    let url = format!(
        "{LATEST_RELEASE_BASE_URL}/{}",
        files_of(client).release_channel
    );
    api_agent()
        .get(&url)
        .call()
        .and_then(|mut response| response.body_mut().read_json())
        .with_context(|| format!("Couldn't check for the latest {} version", client.name()))
}

pub fn install(client: Client, release: &RobloxRelease, progress: &Progress) -> anyhow::Result<()> {
    let files = files_of(client);
    let name = client.name();
    let archive_name = format!("{}-{}", release.client_version_upload, files.archive_suffix);
    let archive = paths::downloads_directory().join(&archive_name);
    let is_update = installed_release(client).is_some();
    if is_update {
        progress.step(format!("Downloading the {name} {} update", release.version));
    } else {
        progress.step(format!("Downloading {name} {}", release.version));
    }
    let url = download_url(&archive_name);
    download_file(&url, &archive, progress)?;

    if is_update {
        progress.step(format!("Updating {name} to {}", release.version));
    } else {
        progress.step(format!("Installing {name} {}", release.version));
    }
    let unpacking = files.directory.join(".unpacking");
    remove_directory_if_present(&unpacking)?;
    zip::ZipArchive::new(File::open(&archive)?)
        .and_then(|mut zip| zip.extract(&unpacking))
        .with_context(|| format!("Couldn't unpack the {name} download"))?;
    stop_others_from_writing(&unpacking)?;

    let unpacked_app = unpacking.join(files.app_name);
    ensure!(
        unpacked_app.join(files.executable_inside_app).is_file(),
        "The {name} download has no {}.",
        files.app_name
    );
    replace_directory(&unpacked_app, &app_path(client))?;
    remove_directory_if_present(&unpacking)?;
    if client == Client::Player {
        fast_flags::reapply_remembered()?;
    }
    fs::write(
        files.directory.join(INSTALLED_RELEASE_FILE),
        toml::to_string(&InstalledRelease {
            #[cfg(not(target_os = "windows"))]
            build: Build::for_this_computer(),
            release: release.clone(),
        })?,
    )?;
    let _ = fs::remove_file(&archive);

    Ok(())
}

fn download_url(archive_name: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        format!("{DOWNLOAD_BASE_URL}/{archive_name}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        Build::for_this_computer().download_url(archive_name)
    }
}

pub fn install_or_update(
    client: Client,
    installed: Option<&RobloxRelease>,
    progress: &Progress,
) -> anyhow::Result<()> {
    progress.step(format!("Checking for {} updates", client.name()));
    match latest_release(client) {
        Ok(latest) if Some(&latest) != installed => install(client, &latest, progress),
        Ok(_) => Ok(()),
        Err(error) if installed.is_some() => {
            eprintln!(
                "Starting the installed {} without updating: {error:#}",
                client.name()
            );
            Ok(())
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_from_before_builds_were_recorded_are_intel() {
        let installed: InstalledRelease =
            toml::from_str("version = \"0.700.0\"\nclientVersionUpload = \"version-abc\"\n")
                .unwrap();
        #[cfg(not(target_os = "windows"))]
        assert_eq!(installed.build, Build::Intel);
        assert_eq!(installed.release.client_version_upload, "version-abc");
    }

    #[test]
    fn the_build_is_recorded_beside_the_release() {
        let written = toml::to_string(&InstalledRelease {
            #[cfg(not(target_os = "windows"))]
            build: Build::Arm64,
            release: RobloxRelease {
                version: "0.700.0".to_owned(),
                client_version_upload: "version-abc".to_owned(),
            },
        })
        .unwrap();
        let read: InstalledRelease = toml::from_str(&written).unwrap();
        #[cfg(not(target_os = "windows"))]
        assert_eq!(read.build, Build::Arm64);
    }

    #[test]
    fn each_build_downloads_from_its_own_folder() {
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(
                Build::Intel.download_url("version-abc-RobloxPlayer.zip"),
                "https://setup.rbxcdn.com/mac/version-abc-RobloxPlayer.zip"
            );
            assert_eq!(
                Build::Arm64.download_url("version-abc-RobloxPlayer.zip"),
                "https://setup.rbxcdn.com/mac/arm64/version-abc-RobloxPlayer.zip"
            );
        }
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                download_url("version-abc-RobloxPlayer.zip"),
                "https://setup.rbxcdn.com/win/version-abc-RobloxPlayer.zip"
            );
        }
    }
}
