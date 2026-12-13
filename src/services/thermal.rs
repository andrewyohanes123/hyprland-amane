//! CPU temperature from the kernel's hardware monitors.
//!
//! The sensor is found once: AMD's `k10temp`/`zenpower` (Tctl, then Tdie), Intel's
//! `coretemp` (the package), ARM's `cpu_thermal`, and finally the generic thermal
//! zones. [`CpuTemp`] holds whole degrees only, so the bar redraws when the number it
//! shows changes and not on every reading.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use amane::Service;

/// One temperature input a hardware monitor offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// The driver's name, from `hwmonN/name` or a thermal zone's `type`.
    pub driver: String,
    /// The input's label (`tempN_label`), empty when it has none.
    pub label: String,
    pub path: PathBuf,
}

/// Lower is better; `None` for inputs that aren't the CPU.
fn rank(candidate: &Candidate) -> Option<u32> {
    let label = candidate.label.as_str();
    match candidate.driver.as_str() {
        "k10temp" | "zenpower" => match label {
            "Tctl" => Some(0),
            "Tdie" => Some(1),
            "" => Some(2),
            _ => None,
        },
        "coretemp" => {
            if label.starts_with("Package") {
                Some(3)
            } else if label.is_empty() {
                Some(4)
            } else {
                None
            }
        }
        "cpu_thermal" | "cpu-thermal" | "soc_thermal" => Some(5),
        "x86_pkg_temp" => Some(6),
        "acpitz" => Some(7),
        _ => None,
    }
}

/// The best CPU sensor among the candidates.
pub fn pick_sensor(candidates: &[Candidate]) -> Option<PathBuf> {
    candidates
        .iter()
        .filter_map(|candidate| rank(candidate).map(|rank| (rank, candidate)))
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, candidate)| candidate.path.clone())
}

fn read_trimmed(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default().trim().to_string()
}

fn candidates() -> Vec<Candidate> {
    let mut found = Vec::new();

    for entry in fs::read_dir("/sys/class/hwmon").into_iter().flatten().flatten() {
        let dir = entry.path();
        let driver = read_trimmed(&dir.join("name"));
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix("_input").filter(|stem| stem.starts_with("temp")) else {
                continue;
            };
            found.push(Candidate { driver: driver.clone(), label: read_trimmed(&dir.join(format!("{stem}_label"))), path: file.path() });
        }
    }

    for entry in fs::read_dir("/sys/class/thermal").into_iter().flatten().flatten() {
        let dir = entry.path();
        if !entry.file_name().to_string_lossy().starts_with("thermal_zone") {
            continue;
        }
        found.push(Candidate { driver: read_trimmed(&dir.join("type")), label: String::new(), path: dir.join("temp") });
    }

    found
}

fn cpu_sensor() -> Option<&'static Path> {
    static SENSOR: OnceLock<Option<PathBuf>> = OnceLock::new();
    SENSOR.get_or_init(|| pick_sensor(&candidates())).as_deref()
}

/// The CPU temperature in °C, or `None` without a sensor.
pub fn read_celsius() -> Option<f32> {
    let millidegrees: f32 = fs::read_to_string(cpu_sensor()?).ok()?.trim().parse().ok()?;
    Some(millidegrees / 1000.0)
}

/// Hot enough to stand out.
pub const HOT: f32 = 85.0;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct CpuTemp {
    /// Whole degrees Celsius; `None` without a sensor.
    pub celsius: Option<u16>,
}

impl Service for CpuTemp {
    fn new() -> Self {
        Self { celsius: read_celsius().map(|value| value.round() as u16) }
    }

    fn listen() {
        loop {
            thread::sleep(Duration::from_secs(2));
            let next = read_celsius().map(|value| value.round() as u16);
            if CpuTemp::read().celsius != next {
                CpuTemp::write().celsius = next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(driver: &str, label: &str, path: &str) -> Candidate {
        Candidate { driver: driver.into(), label: label.into(), path: PathBuf::from(path) }
    }

    #[test]
    fn prefers_the_cpu_package_sensor() {
        let found = [
            candidate("acpitz", "", "/acpi"),
            candidate("nvme", "Composite", "/nvme"),
            candidate("amdgpu", "edge", "/gpu"),
            candidate("k10temp", "Tccd1", "/ccd"),
            candidate("k10temp", "Tctl", "/tctl"),
        ];
        assert_eq!(pick_sensor(&found), Some(PathBuf::from("/tctl")));

        let intel = [candidate("coretemp", "Core 0", "/core0"), candidate("coretemp", "Package id 0", "/package"), candidate("x86_pkg_temp", "", "/zone")];
        assert_eq!(pick_sensor(&intel), Some(PathBuf::from("/package")));
    }

    #[test]
    fn falls_back_to_thermal_zones_and_ignores_other_devices() {
        assert_eq!(pick_sensor(&[candidate("nvme", "", "/nvme"), candidate("acpitz", "", "/acpi")]), Some(PathBuf::from("/acpi")));
        assert_eq!(pick_sensor(&[candidate("nvme", "Composite", "/nvme"), candidate("amdgpu", "edge", "/gpu")]), None);
    }
}
