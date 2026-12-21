//! Linux host observations for Node builtins. No app-controlled paths or
//! changes to the process-wide environment. Spec: docs/specs/node-compat.md.
use anyhow::{Context, Result};
use nix::{
    ifaddrs::getifaddrs,
    net::if_::InterfaceFlags,
    sys::{
        resource::{getrusage, UsageWho},
        time::TimeValLike,
    },
    unistd::{Uid, User},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

pub(super) fn resource_usage(thread: bool) -> Result<Value> {
    let who = if thread {
        UsageWho::RUSAGE_THREAD
    } else {
        UsageWho::RUSAGE_SELF
    };
    let r = getrusage(who).context("getrusage")?;
    Ok(json!({
        "userCPUTime":r.user_time().num_microseconds(),
        "systemCPUTime":r.system_time().num_microseconds(),
        "maxRSS":r.max_rss(),
        "sharedMemorySize":r.shared_integral(),
        "unsharedDataSize":r.unshared_data_integral(),
        "unsharedStackSize":r.unshared_stack_integral(),
        "minorPageFault":r.minor_page_faults(),
        "majorPageFault":r.major_page_faults(),
        "swappedOut":r.full_swaps(),
        "fsRead":r.block_reads(),
        "fsWrite":r.block_writes(),
        "ipcSent":r.ipc_sends(),
        "ipcReceived":r.ipc_receives(),
        "signalsCount":r.signals(),
        "voluntaryContextSwitches":r.voluntary_context_switches(),
        "involuntaryContextSwitches":r.involuntary_context_switches(),
    }))
}

pub(super) fn rss() -> Result<u64> {
    let stat = fs::read_to_string("/proc/self/statm").context("read statm")?;
    let pages: u64 = stat
        .split_whitespace()
        .nth(1)
        .context("resident pages")?
        .parse()?;
    Ok(pages.saturating_mul(rustix::param::page_size() as u64))
}

fn number(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn cgroup() -> Option<(PathBuf, bool)> {
    let membership = fs::read_to_string("/proc/self/cgroup").ok()?;
    for line in membership.lines() {
        let mut parts = line.splitn(3, ':');
        let hierarchy = parts.next()?;
        let controllers = parts.next()?;
        let unified = controllers.is_empty() && hierarchy == "0";
        if !unified && !controllers.split(',').any(|n| n == "memory") {
            continue;
        }
        let root = if unified {
            "/sys/fs/cgroup"
        } else {
            "/sys/fs/cgroup/memory"
        };
        let relative = Path::new(parts.next()?.trim_start_matches('/'));
        if !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        {
            return None;
        }
        let path = Path::new(root).join(relative);
        return Some((
            if path.is_dir() {
                path
            } else {
                PathBuf::from(root)
            },
            unified,
        ));
    }
    None
}

pub(super) fn memory() -> Value {
    let stats = rustix::system::sysinfo();
    let unit = u64::from(stats.mem_unit);
    let free = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|info| {
            info.lines()
                .find_map(|line| {
                    line.strip_prefix("MemAvailable:")?
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()
                })
                .map(|kb| kb.saturating_mul(1024))
        })
        .unwrap_or(stats.freeram * unit);
    let mut constraint = 0;
    let mut available = free;
    if let Some((dir, unified)) = cgroup() {
        let (hard, soft, current) = if unified {
            ("memory.max", "memory.high", "memory.current")
        } else {
            (
                "memory.limit_in_bytes",
                "memory.soft_limit_in_bytes",
                "memory.usage_in_bytes",
            )
        };
        let bound = [hard, soft]
            .into_iter()
            .filter_map(|name| number(&dir.join(name)))
            .filter(|n| *n > 0 && *n < (i64::MAX as u64 - 65536))
            .min();
        if let Some(limit) = bound {
            constraint = limit;
            if limit <= stats.totalram * unit {
                if let Some(used) = number(&dir.join(current)) {
                    available = available.min(limit.saturating_sub(used));
                }
            }
        }
    }
    json!({"available":available,"constrained":constraint,"free":free})
}

pub(super) fn cpus() -> Result<Value> {
    let ticks = rustix::param::clock_ticks_per_second().max(1);
    let models = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let names: Vec<_> = models
        .lines()
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim() == "model name").then(|| value.trim())
        })
        .collect();
    let counters = fs::read_to_string("/proc/stat").context("read CPU counters")?;
    let mut entries = Vec::new();
    for row in counters.lines() {
        let mut fields = row.split_whitespace();
        let Some(id) = fields
            .next()
            .and_then(|field| field.strip_prefix("cpu"))
            .and_then(|s| s.parse::<usize>().ok())
        else {
            continue;
        };
        let mut ms = || {
            fields
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or_default()
                .saturating_mul(1000)
                / ticks
        };
        let (user, nice, sys, idle, _wait, irq) = (ms(), ms(), ms(), ms(), ms(), ms());
        let freq = format!("/sys/devices/system/cpu/cpu{id}/cpufreq/scaling_cur_freq");
        let speed = number(Path::new(&freq)).unwrap_or_default() / 1000;
        let model = names
            .get(id)
            .or_else(|| names.first())
            .copied()
            .unwrap_or("unknown");
        entries.push(json!({"model":model,"speed":speed,
            "times":{"user":user,"nice":nice,"sys":sys,"idle":idle,"irq":irq}}));
    }
    Ok(Value::Array(entries))
}

pub(super) fn user_info() -> Result<Value> {
    let user = User::from_uid(Uid::effective())?.context("no passwd entry for effective uid")?;
    Ok(
        json!({"uid":user.uid.as_raw(),"gid":user.gid.as_raw(),"username":user.name,
        "shell":user.shell.to_string_lossy(),"homedir":user.dir.to_string_lossy()}),
    )
}

pub(super) fn interfaces() -> Result<Value> {
    let all: Vec<_> = getifaddrs().context("getifaddrs")?.collect();
    let mut macs = BTreeMap::new();
    for iface in &all {
        if let Some(bytes) = iface
            .address
            .as_ref()
            .and_then(|a| a.as_link_addr())
            .and_then(|addr| addr.addr())
        {
            macs.insert(
                &iface.interface_name,
                bytes
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<Vec<_>>()
                    .join(":"),
            );
        }
    }
    let mut out: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for iface in &all {
        if !iface
            .flags
            .contains(InterfaceFlags::IFF_UP | InterfaceFlags::IFF_RUNNING)
        {
            continue;
        }
        let (Some(addr), Some(mask)) = (&iface.address, &iface.netmask) else {
            continue;
        };
        let internal = iface.flags.contains(InterfaceFlags::IFF_LOOPBACK);
        let mac = macs
            .get(&iface.interface_name)
            .map(String::as_str)
            .unwrap_or("00:00:00:00:00:00");
        let entry = if let (Some(a), Some(m)) = (addr.as_sockaddr_in(), mask.as_sockaddr_in()) {
            let bits = u32::from(m.ip()).count_ones();
            json!({"address":a.ip(),"family":"IPv4","netmask":m.ip(),"internal":internal,
                "mac":mac,"cidr":format!("{}/{bits}",a.ip())})
        } else if let (Some(a), Some(m)) = (addr.as_sockaddr_in6(), mask.as_sockaddr_in6()) {
            let bits = u128::from(m.ip()).count_ones();
            json!({"address":a.ip(),"family":"IPv6","netmask":m.ip(),"internal":internal,
                "mac":mac,"scopeid":a.scope_id(),"cidr":format!("{}/{bits}",a.ip())})
        } else {
            continue;
        };
        out.entry(&iface.interface_name).or_default().push(entry);
    }
    Ok(serde_json::to_value(out)?)
}

// Reading /proc avoids the race from temporarily changing the host umask.
pub(super) fn initial_mask() -> u32 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|line| u32::from_str_radix(line.strip_prefix("Umask:")?.trim(), 8).ok())
        })
        .unwrap_or(0o077)
}
