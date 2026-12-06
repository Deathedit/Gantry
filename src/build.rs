//! Which larp build this machine takes. Linux has one (Proton). Windows has an
//! NVIDIA build and, from v1.2.0, an AMD Radeon (RX 6000 / RDNA 2 or newer)
//! one. Gantry picks between them by the GPUs Windows reports, unless the
//! settings name one.
//!
//! The two Windows builds differ only in `bin/larp.exe` and
//! `bin/shader-replace`; both packages carry the DLSS and FSR DLLs.

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::larp::{self, WINDOWS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Build {
    Linux,
    Nvidia,
    Amd,
}

impl Build {
    /// The names in the release zips, `larp-v1.2.0-<name>-UPDATE.zip`, newest
    /// first: v1.2.0 renamed `linux-proton` to `linux` and `windows-nvidia`
    /// to `windows`. `windows-amd` is a stable package from v1.2.0 on.
    pub fn packages(self) -> &'static [&'static str] {
        match self {
            Self::Linux => &["linux", "linux-proton"],
            Self::Nvidia => &["windows", "windows-nvidia"],
            Self::Amd => &["windows-amd"],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Linux => "Linux / Proton",
            Self::Nvidia => "NVIDIA",
            Self::Amd => "AMD Radeon",
        }
    }

    /// The build an installed package is, from its `BUILD.txt`: the first line
    /// (`LARP v1.2.0 (UPDATE — Windows AMD (amd-test))`) or the `Branch:` line
    /// (`amd-test`) names AMD; any other Windows package is the NVIDIA one.
    pub fn installed(larp_dir: &Path) -> Option<Self> {
        if !WINDOWS {
            return larp::is_larp_dir(larp_dir).then_some(Self::Linux);
        }
        let text = std::fs::read_to_string(larp_dir.join("BUILD.txt")).ok()?;
        Some(Self::of_build_txt(&text))
    }

    fn of_build_txt(text: &str) -> Self {
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        let first = lines.next().unwrap_or_default();
        let branch = lines.find(|l| l.trim_start().starts_with("Branch:"));
        let names_amd = |line: &str| {
            line.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| w.eq_ignore_ascii_case("amd"))
        };
        if names_amd(first) || branch.is_some_and(names_amd) {
            Self::Amd
        } else {
            Self::Nvidia
        }
    }
}

/// The build to install: on Windows the one the settings name, else the one
/// the GPUs call for. Waits for the GPU query the first time: call it from a
/// worker thread.
pub fn wanted(choice: Option<Build>) -> Build {
    if !WINDOWS {
        return Build::Linux;
    }
    choice
        .filter(|b| *b != Build::Linux)
        .unwrap_or_else(|| for_gpus(gpus()))
}

/// NVIDIA if there is an NVIDIA GPU (a laptop's Ryzen iGPU next to it does not
/// count), else AMD if there is an AMD one, else larp's main build, NVIDIA.
pub fn for_gpus(gpus: &[Gpu]) -> Build {
    if gpus.iter().any(|g| g.vendor == Vendor::Nvidia) {
        Build::Nvidia
    } else if gpus.iter().any(|g| g.vendor == Vendor::Amd) {
        Build::Amd
    } else {
        Build::Nvidia
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

#[derive(Debug, Clone)]
pub struct Gpu {
    pub vendor: Vendor,
    pub name: String,
}

static GPUS: OnceLock<Vec<Gpu>> = OnceLock::new();

/// The display adapters Windows reports (asked once, then remembered); none
/// elsewhere. Blocks while PowerShell answers: call it from a worker thread.
pub fn gpus() -> &'static [Gpu] {
    GPUS.get_or_init(|| if WINDOWS { query_gpus() } else { Vec::new() })
}

/// The GPUs if they have been asked for already: for the UI thread.
pub fn gpus_if_known() -> Option<&'static [Gpu]> {
    GPUS.get().map(Vec::as_slice)
}

/// The GPU worth naming: NVIDIA, then AMD, then any other.
pub fn main_gpu(gpus: &[Gpu]) -> Option<&Gpu> {
    [Vendor::Nvidia, Vendor::Amd, Vendor::Intel, Vendor::Other]
        .iter()
        .find_map(|v| gpus.iter().find(|g| g.vendor == *v))
}

fn query_gpus() -> Vec<Gpu> {
    let out = larp::hidden(Command::new("powershell"))
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_VideoController | ForEach-Object { $_.PNPDeviceID + '|' + $_.Name }",
        ])
        .output();
    match out {
        Ok(out) => parse_gpus(&String::from_utf8_lossy(&out.stdout)),
        Err(_) => Vec::new(),
    }
}

/// Lines of `PCI\VEN_1002&DEV_73BF&...|AMD Radeon RX 6800 XT`. The PCI vendor
/// id decides; without one (a virtual adapter), the name.
fn parse_gpus(text: &str) -> Vec<Gpu> {
    text.lines()
        .filter_map(|line| {
            let (id, name) = line.trim().split_once('|')?;
            let name = name.trim();
            let id = id.to_ascii_uppercase();
            let ven = id
                .split_once("VEN_")
                .map(|(_, rest)| &rest[..rest.len().min(4)]);
            let vendor = match ven {
                Some("10DE") => Vendor::Nvidia,
                Some("1002") => Vendor::Amd,
                Some("8086") => Vendor::Intel,
                Some(_) => Vendor::Other,
                None => {
                    let lower = name.to_ascii_lowercase();
                    if lower.contains("nvidia") {
                        Vendor::Nvidia
                    } else if lower.contains("radeon") || lower.contains("amd") {
                        Vendor::Amd
                    } else {
                        Vendor::Other
                    }
                }
            };
            (!name.is_empty()).then(|| Gpu {
                vendor,
                name: name.to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_vendor_from_pci_id() {
        let gpus = parse_gpus(
            "PCI\\VEN_1002&DEV_1681&SUBSYS_0B291028|AMD Radeon(TM) Graphics\r\n\
             PCI\\VEN_10DE&DEV_2860&SUBSYS_0B291028|NVIDIA GeForce RTX 4070 Laptop GPU\r\n\
             ROOT\\DISPLAY\\0000|Parsec Virtual Display Adapter\r\n",
        );
        let vendors: Vec<_> = gpus.iter().map(|g| g.vendor).collect();
        assert_eq!(vendors, [Vendor::Amd, Vendor::Nvidia, Vendor::Other]);
        assert_eq!(gpus[1].name, "NVIDIA GeForce RTX 4070 Laptop GPU");
    }

    #[test]
    fn nvidia_wins_over_an_amd_igpu() {
        let gpus = parse_gpus(
            "PCI\\VEN_1002&DEV_1681|AMD Radeon(TM) Graphics\n\
             PCI\\VEN_10DE&DEV_2860|NVIDIA GeForce RTX 4070 Laptop GPU\n",
        );
        assert_eq!(for_gpus(&gpus), Build::Nvidia);
        assert_eq!(main_gpu(&gpus).unwrap().vendor, Vendor::Nvidia);
    }

    #[test]
    fn amd_dgpu_next_to_intel_takes_amd() {
        let gpus = parse_gpus(
            "PCI\\VEN_8086&DEV_A780|Intel(R) UHD Graphics 770\n\
             PCI\\VEN_1002&DEV_744C|AMD Radeon RX 7900 XTX\n",
        );
        assert_eq!(for_gpus(&gpus), Build::Amd);
        assert_eq!(for_gpus(&[]), Build::Nvidia);
    }

    #[test]
    fn tells_builds_apart_by_build_txt() {
        let amd = "LARP v1.2.0 (UPDATE — Windows AMD (amd-test))\nBranch: amd-test\n";
        let amd_pre = "LARP v1.1.12-amd.2 - Windows (AMD Radeon) [Pre-release Test]\n\
                       Branch: amd-test @ 470523c\n";
        let nvidia = "LARP v1.2.0 (UPDATE — Windows NVIDIA (main))\nBranch: main\n";
        // "Ryzen" PRs further down do not make it the AMD build.
        let nvidia_old = "Larp Community Enhanced Fork v1.1.12 (Windows NVIDIA)\n\
                          Branch: main @ 0890fd3\nIncludes: VRAM/RAM/RT/Ryzen/HDR, AMD-safe\n";
        let nvidia_oneline = "larp v1.1.8 [Windows NVIDIA / Stable] - main 33974a0";
        assert_eq!(Build::of_build_txt(amd), Build::Amd);
        assert_eq!(Build::of_build_txt(amd_pre), Build::Amd);
        assert_eq!(Build::of_build_txt(nvidia), Build::Nvidia);
        assert_eq!(Build::of_build_txt(nvidia_old), Build::Nvidia);
        assert_eq!(Build::of_build_txt(nvidia_oneline), Build::Nvidia);
    }
}
