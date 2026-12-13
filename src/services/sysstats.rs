//! System numbers for the desktop tiles: every CPU core and its temperature, memory
//! and swap, disk usage per mount, disk and network throughput, each with a short
//! history for graphs.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use amane::Service;

pub const HISTORY: usize = 90;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CpuTimes {
    pub busy: u64,
    pub total: u64,
}

/// `cpu` and `cpuN` lines of /proc/stat; the first entry is the total.
pub fn parse_stat(text: &str) -> Vec<CpuTimes> {
    text.lines()
        .filter(|line| line.starts_with("cpu"))
        .map(|line| {
            let values: Vec<u64> = line.split_whitespace().skip(1).filter_map(|value| value.parse().ok()).collect();
            let total: u64 = values.iter().take(8).sum();
            // idle and iowait
            let idle = values.get(3).copied().unwrap_or(0) + values.get(4).copied().unwrap_or(0);
            CpuTimes { busy: total.saturating_sub(idle), total }
        })
        .collect()
}

pub fn usage(before: CpuTimes, after: CpuTimes) -> f32 {
    let total = after.total.saturating_sub(before.total);
    if total == 0 {
        return 0.0;
    }
    (after.busy.saturating_sub(before.busy) as f32 / total as f32).clamp(0.0, 1.0)
}

/// Bytes read and written so far, summed over whole disks (not partitions).
pub fn parse_diskstats(text: &str) -> (u64, u64) {
    let mut read = 0;
    let mut written = 0;
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || !is_whole_disk(fields[2]) {
            continue;
        }
        read += fields[5].parse::<u64>().unwrap_or(0) * 512;
        written += fields[9].parse::<u64>().unwrap_or(0) * 512;
    }
    (read, written)
}

pub fn is_whole_disk(name: &str) -> bool {
    let digits_tail = |prefix: &str| name.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty());
    if name.starts_with("nvme") {
        // nvme0n1 yes, nvme0n1p2 no
        return name.contains('n') && !name.rsplit_once('n').is_some_and(|(_, tail)| tail.contains('p'));
    }
    if name.starts_with("mmcblk") {
        return !name.contains('p');
    }
    if let Some(rest) = name.strip_prefix("sd").or_else(|| name.strip_prefix("vd")).or_else(|| name.strip_prefix("hd")) {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase());
    }
    digits_tail("xvd") && name.chars().all(|c| c.is_ascii_lowercase())
}

/// Interfaces that only carry other interfaces' traffic, or none that leaves the machine.
fn is_virtual(name: &str) -> bool {
    name == "lo" || ["veth", "docker", "br-", "virbr", "podman", "cni", "flannel", "vnet"].iter().any(|prefix| name.starts_with(prefix))
}

/// Bytes received and sent so far per interface, from /proc/net/dev.
pub fn parse_net_dev(text: &str) -> Vec<(String, u64, u64)> {
    text.lines()
        .filter_map(|line| {
            let (name, values) = line.split_once(':')?;
            let values: Vec<u64> = values.split_whitespace().filter_map(|value| value.parse().ok()).collect();
            // receive bytes is the first column, transmit bytes the ninth
            Some((name.trim().to_string(), *values.first()?, *values.get(8)?))
        })
        .collect()
}

/// The interface the default route leaves through, the lowest metric winning.
pub fn default_interface(route: &str) -> Option<String> {
    route
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (name, destination, mask, metric) = (*fields.first()?, *fields.get(1)?, *fields.get(7)?, fields.get(6)?.parse::<u32>().ok()?);
            (destination == "00000000" && mask == "00000000").then(|| (metric, name.to_string()))
        })
        .min()
        .map(|(_, name)| name)
}

/// Received and sent bytes for the default route's interface, or for every real
/// interface when there is no default route.
pub fn net_totals(counters: &[(String, u64, u64)], interface: Option<&str>) -> (u64, u64) {
    counters
        .iter()
        .filter(|(name, ..)| match interface {
            Some(interface) => name == interface,
            None => !is_virtual(name),
        })
        .fold((0, 0), |(received, sent), (_, rx, tx)| (received + rx, sent + tx))
}

/// The first IPv4 address in `ip -4 -o addr show` output, without its prefix length.
pub fn parse_ipv4(text: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    words.find(|word| *word == "inet")?;
    Some(words.next()?.split('/').next()?.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mount {
    pub path: String,
    pub device: String,
    pub total: u64,
    pub used: u64,
}

impl Mount {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 { 0.0 } else { self.used as f32 / self.total as f32 }
    }
}

const REAL_FILESYSTEMS: [&str; 11] = ["ext4", "ext3", "ext2", "xfs", "btrfs", "f2fs", "zfs", "bcachefs", "exfat", "ntfs3", "vfat"];

/// Mount points of real disks, one per device (btrfs subvolumes share one).
pub fn parse_mounts(text: &str) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    let mut mounts: Vec<(String, String)> = text
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (device, path, kind) = (*fields.first()?, *fields.get(1)?, *fields.get(2)?);
            if !device.starts_with("/dev/") || !REAL_FILESYSTEMS.contains(&kind) {
                return None;
            }
            // /proc/mounts writes spaces in paths as \040
            Some((path.replace("\\040", " "), device.to_string()))
        })
        .collect();
    // the shortest path per device wins, so / beats /home on a shared btrfs volume
    mounts.sort_by_key(|(path, _)| path.len());
    mounts.retain(|(_, device)| seen.insert(device.clone()));
    // boot partitions are tiny and rarely interesting
    mounts.retain(|(path, _)| !path.starts_with("/boot") && !path.starts_with("/efi"));
    mounts
}

fn statvfs(path: &str) -> Option<(u64, u64)> {
    let stats = rustix::fs::statvfs(path).ok()?;
    let block = stats.f_frsize.max(1);
    let total = stats.f_blocks * block;
    let free = stats.f_bfree * block;
    Some((total, total.saturating_sub(free)))
}

fn meminfo() -> (u64, u64, u64, u64) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let field = |name: &str| {
        text.lines()
            .find(|line| line.starts_with(name))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    let total = field("MemTotal:");
    let available = field("MemAvailable:");
    let swap_total = field("SwapTotal:");
    let swap_free = field("SwapFree:");
    (total, total.saturating_sub(available), swap_total, swap_total.saturating_sub(swap_free))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SysStats {
    /// Overall CPU use, 0 to 1.
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub cpu_history: VecDeque<f32>,
    pub memory_total: u64,
    pub memory_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub memory_history: VecDeque<f32>,
    pub mounts: Vec<Mount>,
    /// Bytes per second.
    pub read_rate: f64,
    pub write_rate: f64,
    pub read_history: VecDeque<f64>,
    pub write_history: VecDeque<f64>,
    /// The CPU's temperature in °C, `None` without a sensor.
    pub cpu_temp: Option<f32>,
    /// Bytes per second through the network.
    pub down_rate: f64,
    pub up_rate: f64,
    pub down_history: VecDeque<f64>,
    pub up_history: VecDeque<f64>,
    /// The interface the default route uses, empty when offline.
    pub interface: String,
    pub address: Option<String>,
}

impl SysStats {
    pub fn memory_fraction(&self) -> f32 {
        if self.memory_total == 0 { 0.0 } else { self.memory_used as f32 / self.memory_total as f32 }
    }
}

fn push<T>(history: &mut VecDeque<T>, value: T) {
    history.push_back(value);
    while history.len() > HISTORY {
        history.pop_front();
    }
}

impl Service for SysStats {
    fn new() -> Self {
        Self::default()
    }

    fn listen() {
        let mut previous_cpu = parse_stat(&fs::read_to_string("/proc/stat").unwrap_or_default());
        let mut previous_io = parse_diskstats(&fs::read_to_string("/proc/diskstats").unwrap_or_default());
        let route = || default_interface(&fs::read_to_string("/proc/net/route").unwrap_or_default());
        let net = |interface: Option<&str>| net_totals(&parse_net_dev(&fs::read_to_string("/proc/net/dev").unwrap_or_default()), interface);
        let mut interface = route();
        let mut previous_net = net(interface.as_deref());
        let mut address: Option<String> = None;
        let mut address_checked: Option<Instant> = None;
        let mut previous_time = Instant::now();
        let mut mounts_checked: Option<Instant> = None;
        let mut mounts = Vec::new();

        loop {
            thread::sleep(Duration::from_secs(1));

            let cpu = parse_stat(&fs::read_to_string("/proc/stat").unwrap_or_default());
            let io = parse_diskstats(&fs::read_to_string("/proc/diskstats").unwrap_or_default());
            let elapsed = previous_time.elapsed().as_secs_f64().max(0.001);
            previous_time = Instant::now();

            let usages: Vec<f32> = cpu.iter().zip(previous_cpu.iter()).map(|(after, before)| usage(*before, *after)).collect();
            previous_cpu = cpu;

            let read_rate = io.0.saturating_sub(previous_io.0) as f64 / elapsed;
            let write_rate = io.1.saturating_sub(previous_io.1) as f64 / elapsed;
            previous_io = io;

            // a new default route (Wi-Fi to wired, say) restarts the counting
            let route_now = route();
            let net_now = net(route_now.as_deref());
            let (down_rate, up_rate) = if route_now == interface {
                (net_now.0.saturating_sub(previous_net.0) as f64 / elapsed, net_now.1.saturating_sub(previous_net.1) as f64 / elapsed)
            } else {
                address_checked = None;
                (0.0, 0.0)
            };
            interface = route_now;
            previous_net = net_now;

            if address_checked.is_none_or(|checked| checked.elapsed() > Duration::from_secs(10)) {
                address_checked = Some(Instant::now());
                address = interface.as_deref().and_then(|name| parse_ipv4(&amane::output(&format!("ip -4 -o addr show dev {}", crate::services::apps_index::shell_quote(name)))));
            }
            let cpu_temp = crate::services::thermal::read_celsius();

            // disk usage changes slowly; every 10 seconds is plenty
            if mounts_checked.is_none_or(|checked| checked.elapsed() > Duration::from_secs(10)) {
                mounts_checked = Some(Instant::now());
                mounts = parse_mounts(&fs::read_to_string("/proc/mounts").unwrap_or_default())
                    .into_iter()
                    .filter_map(|(path, device)| {
                        let (total, used) = statvfs(&path)?;
                        (total > 0).then_some(Mount { path, device, total, used })
                    })
                    .collect();
            }

            let (memory_total, memory_used, swap_total, swap_used) = meminfo();

            let mut stats = SysStats::write();
            stats.cpu = usages.first().copied().unwrap_or(0.0);
            stats.cores = usages.iter().skip(1).copied().collect();
            let cpu_now = stats.cpu;
            push(&mut stats.cpu_history, cpu_now);
            stats.memory_total = memory_total;
            stats.memory_used = memory_used;
            stats.swap_total = swap_total;
            stats.swap_used = swap_used;
            let memory_now = stats.memory_fraction();
            push(&mut stats.memory_history, memory_now);
            stats.mounts = mounts.clone();
            stats.read_rate = read_rate;
            stats.write_rate = write_rate;
            push(&mut stats.read_history, read_rate);
            push(&mut stats.write_history, write_rate);
            stats.cpu_temp = cpu_temp;
            stats.down_rate = down_rate;
            stats.up_rate = up_rate;
            push(&mut stats.down_history, down_rate);
            push(&mut stats.up_history, up_rate);
            stats.interface = interface.clone().unwrap_or_default();
            stats.address = address.clone();
        }
    }
}

/// "512 B", "3.4 MB", "1.2 GB": decimal units, like disk makers and `df -H`.
pub fn bytes(value: f64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = value;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < units.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 { format!("{value:.0} {}", units[unit]) } else { format!("{value:.1} {}", units[unit]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_cpu_usage_from_two_readings() {
        let first = parse_stat("cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0 0 0\n");
        let second = parse_stat("cpu  200 0 200 1000 0 0 0 0 0 0\ncpu0 100 0 100 500 0 0 0 0 0 0\n");
        assert_eq!(first.len(), 2);
        // 200 busy of 400 total
        assert!((usage(first[0], second[0]) - 0.5).abs() < 1e-6);
        assert!((usage(first[1], second[1]) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn counts_whole_disks_only() {
        for disk in ["sda", "nvme0n1", "mmcblk0", "vdb"] {
            assert!(is_whole_disk(disk), "{disk}");
        }
        for part in ["sda1", "nvme0n1p2", "mmcblk0p1", "loop0", "zram0", "dm-0"] {
            assert!(!is_whole_disk(part), "{part}");
        }
        let text = " 259 0 nvme0n1 10 0 100 0 20 0 300 0 0 0 0\n 259 1 nvme0n1p1 5 0 50 0 10 0 150 0 0 0 0\n";
        assert_eq!(parse_diskstats(text), (100 * 512, 300 * 512));
    }

    #[test]
    fn picks_one_mount_per_device() {
        let text = "/dev/nvme0n1p2 / btrfs rw 0 0\n/dev/nvme0n1p2 /home btrfs rw 0 0\nproc /proc proc rw 0 0\n/dev/nvme0n1p1 /boot/efi vfat rw 0 0\n/dev/sda1 /mnt/My\\040Disk ext4 rw 0 0\n";
        assert_eq!(
            parse_mounts(text),
            vec![(String::from("/"), String::from("/dev/nvme0n1p2")), (String::from("/mnt/My Disk"), String::from("/dev/sda1"))]
        );
    }

    #[test]
    fn reads_network_counters_for_the_default_route() {
        let dev = "Inter-|   Receive |  Transmit\n face |bytes packets|bytes packets\n    lo: 500 5 0 0 0 0 0 0 500 5 0 0 0 0 0 0\nenp4s0: 9000 90 0 0 0 0 0 0 1200 12 0 0 0 0 0 0\n wlan0: 300 3 0 0 0 0 0 0 40 1 0 0 0 0 0 0\nveth12: 70 1 0 0 0 0 0 0 70 1 0 0 0 0 0 0\n";
        let counters = parse_net_dev(dev);
        assert_eq!(counters.len(), 4);
        assert_eq!(counters[1], (String::from("enp4s0"), 9000, 1200));
        assert_eq!(net_totals(&counters, Some("wlan0")), (300, 40));
        // without a default route, loopback and container links don't count
        assert_eq!(net_totals(&counters, None), (9300, 1240));

        let route = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\nwlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\nenp4s0\t00000000\t01D50A0A\t0003\t0\t0\t100\t00000000\t0\t0\t0\nenp4s0\t00D50A0A\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n";
        assert_eq!(default_interface(route), Some(String::from("enp4s0")));
        assert_eq!(default_interface("Iface\tDestination\n"), None);
    }

    #[test]
    fn reads_an_ipv4_address() {
        let text = "2: enp4s0    inet 10.10.213.15/24 brd 10.10.213.255 scope global dynamic enp4s0\\       valid_lft 46821sec";
        assert_eq!(parse_ipv4(text), Some(String::from("10.10.213.15")));
        assert_eq!(parse_ipv4(""), None);
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(bytes(512.0), "512 B");
        assert_eq!(bytes(3_400_000.0), "3.4 MB");
        assert_eq!(bytes(512_000_000_000.0), "512 GB");
    }
}
