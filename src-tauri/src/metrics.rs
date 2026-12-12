//! Host and per-session resource sampling.
//!
//! Two things are measured on one timer: the machine as a whole, and each
//! session's process tree. The tree matters because the `claude` process
//! itself is often idle while a child — a build, a test run, a shell — burns
//! the CPU, and that work is the session's work.
//!
//! The process tree comes from sysinfo's parent pointers, which arrive with
//! the same refresh that carries CPU and memory. No separate (and far more
//! expensive) WMI query is needed, so the tree is rebuilt on every sample
//! rather than cached.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::Serialize;
use sysinfo::{MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::quota::{self, AccountQuota, Accounts};

/// 30 samples at the 2 s foreground interval — one minute of sparkline.
pub const HISTORY_LEN: usize = 30;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostMetrics {
    /// Whole-machine CPU, 0–100.
    pub cpu: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub mem_pct: f32,
    pub cores: usize,
    /// Oldest sample first, so the sparkline reads left to right.
    pub cpu_history: Vec<f32>,
    pub mem_history: Vec<f32>,
    pub sampled_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcMetrics {
    /// Share of the whole machine, 0–100: the per-core figures of the pid and
    /// every descendant, divided by the core count. Comparable with the host
    /// number above, and with what Task Manager shows.
    pub cpu: f32,
    pub mem: u64,
    /// Processes counted, the session's own included.
    pub procs: u32,
}

/// The latest sample, shared between the sampler thread and whatever needs to
/// read it (the session scan, for the permission heuristic).
#[derive(Debug, Default)]
pub struct Metrics {
    pub host: HostMetrics,
    pub per_pid: HashMap<u32, ProcMetrics>,
}

impl Metrics {
    pub fn for_pid(&self, pid: u32) -> Option<ProcMetrics> {
        self.per_pid.get(&pid).copied()
    }

    /// True once a sample has landed. Heuristics that read CPU must not fire
    /// before then, or every session looks idle on the first frame.
    pub fn is_primed(&self) -> bool {
        self.host.sampled_at.is_some()
    }
}

/// What the UI receives on each tick: the host, plus one entry per live
/// session keyed by pid.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsPayload {
    pub host: HostMetrics,
    pub sessions: HashMap<String, ProcMetrics>,
    /// Allowance spent, one entry per account the preferences name — and one
    /// unnamed entry when they name none, which is every file written before
    /// accounts existed. Not sampled here — read from the CLI's own cache —
    /// but it rides the same timer, so it rides the same payload.
    pub quotas: Vec<AccountQuota>,
}

impl MetricsPayload {
    /// `accounts` is passed in rather than read from disk here: the stored
    /// preferences are the frontend's file, and this runs every two seconds.
    pub fn of(metrics: &Metrics, accounts: &Accounts) -> Self {
        MetricsPayload {
            host: metrics.host.clone(),
            sessions: metrics
                .per_pid
                .iter()
                .map(|(pid, m)| (pid.to_string(), *m))
                .collect(),
            quotas: quota::read_all(accounts),
        }
    }
}

/// Owns the `System` whose CPU deltas are measured between its own samples.
/// Keeping it separate from the liveness scan's `System` matters: CPU usage is
/// the difference since that instance last refreshed, so an unrelated refresh
/// in between would halve the numbers.
pub struct Sampler {
    sys: System,
    cpu_history: VecDeque<f32>,
    mem_history: VecDeque<f32>,
}

impl Sampler {
    pub fn new() -> Self {
        Sampler {
            sys: System::new(),
            cpu_history: VecDeque::with_capacity(HISTORY_LEN),
            mem_history: VecDeque::with_capacity(HISTORY_LEN),
        }
    }

    /// Refreshes everything once and aggregates a tree per root pid.
    ///
    /// The first call after construction reports 0 % CPU for every process:
    /// there is no earlier sample to difference against.
    pub fn sample(&mut self, roots: &[u32]) -> Metrics {
        self.sys.refresh_cpu_usage();
        self.sys
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );

        let cores = self.sys.cpus().len().max(1);
        let total = self.sys.total_memory();
        let used = self.sys.used_memory();
        let mem_pct = if total > 0 {
            used as f32 / total as f32 * 100.0
        } else {
            0.0
        };
        let cpu = self.sys.global_cpu_usage().clamp(0.0, 100.0);

        push(&mut self.cpu_history, cpu);
        push(&mut self.mem_history, mem_pct);

        let children = self.children_by_parent();
        let per_pid = roots
            .iter()
            .map(|&root| (root, self.aggregate(root, &children, cores)))
            .collect();

        Metrics {
            host: HostMetrics {
                cpu,
                mem_used: used,
                mem_total: total,
                mem_pct,
                cores,
                cpu_history: self.cpu_history.iter().copied().collect(),
                mem_history: self.mem_history.iter().copied().collect(),
                sampled_at: Some(now_ms()),
            },
            per_pid,
        }
    }

    fn children_by_parent(&self) -> HashMap<u32, Vec<u32>> {
        let mut map: HashMap<u32, Vec<u32>> = HashMap::new();
        for (pid, proc) in self.sys.processes() {
            if let Some(parent) = proc.parent() {
                map.entry(parent.as_u32()).or_default().push(pid.as_u32());
            }
        }
        map
    }

    /// Sums the root and its descendants. A `seen` set guards the walk: pid
    /// reuse can make the parent chain appear to loop.
    fn aggregate(&self, root: u32, children: &HashMap<u32, Vec<u32>>, cores: usize) -> ProcMetrics {
        let mut out = ProcMetrics::default();
        let mut seen: HashSet<u32> = HashSet::new();
        let mut queue: VecDeque<u32> = VecDeque::new();
        queue.push_back(root);

        let mut per_core = 0.0f32;
        while let Some(pid) = queue.pop_front() {
            if !seen.insert(pid) {
                continue;
            }
            if let Some(proc) = self.sys.process(Pid::from_u32(pid)) {
                per_core += proc.cpu_usage();
                out.mem += proc.memory();
                out.procs += 1;
            }
            for &child in children.get(&pid).into_iter().flatten() {
                queue.push_back(child);
            }
        }

        out.cpu = (per_core / cores as f32).clamp(0.0, 100.0);
        out
    }
}

fn push(history: &mut VecDeque<f32>, value: f32) {
    if history.len() == HISTORY_LEN {
        history.pop_front();
    }
    history.push_back(value);
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_keeps_the_last_minute_oldest_first() {
        let mut history = VecDeque::new();
        for i in 0..(HISTORY_LEN as i32 + 5) {
            push(&mut history, i as f32);
        }
        assert_eq!(history.len(), HISTORY_LEN, "the window does not grow");
        assert_eq!(
            history.front().copied(),
            Some(5.0),
            "the oldest sample is the one that was dropped"
        );
        assert_eq!(
            history.back().copied(),
            Some(HISTORY_LEN as f32 + 4.0),
            "and the newest is at the end, so the sparkline reads left to right"
        );
    }

    #[test]
    fn nothing_is_primed_until_a_sample_lands() {
        let empty = Metrics::default();
        assert!(!empty.is_primed());
        assert_eq!(empty.for_pid(std::process::id()), None);
    }

    #[test]
    fn a_sample_measures_this_process_tree() {
        let me = std::process::id();
        let mut sampler = Sampler::new();
        let first = sampler.sample(&[me]);

        assert!(first.is_primed());
        assert!(first.host.cores >= 1);
        assert!(first.host.mem_total > 0);
        assert_eq!(first.host.cpu_history.len(), 1);

        let mine = first.for_pid(me).expect("the root is always reported");
        assert!(mine.procs >= 1, "the session's own process is counted");
        assert!(mine.mem > 0);

        // Every figure is a share of the whole machine, like the host number
        // beside it — never a per-core total above 100.
        let second = sampler.sample(&[me]);
        assert_eq!(second.host.cpu_history.len(), 2);
        assert!((0.0..=100.0).contains(&second.host.cpu));
        assert!((0.0..=100.0).contains(&second.for_pid(me).unwrap().cpu));
    }

    #[test]
    fn a_pid_that_is_not_running_reports_an_empty_tree() {
        let mut sampler = Sampler::new();
        // Well past the highest pid either platform hands out.
        let dead = u32::MAX - 8;
        let metrics = sampler.sample(&[dead]);
        let tree = metrics
            .for_pid(dead)
            .expect("a root is reported either way");
        assert_eq!(tree.procs, 0);
        assert_eq!(tree.mem, 0);
        assert_eq!(tree.cpu, 0.0);
    }

    #[test]
    fn a_looping_parent_chain_does_not_hang_the_walk() {
        // Pid reuse can make a parent point back into its own subtree. The
        // walk has to end anyway, and count each pid once.
        let sampler = Sampler::new();
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        children.insert(10, vec![11]);
        children.insert(11, vec![12]);
        children.insert(12, vec![10, 11]);

        let tree = sampler.aggregate(10, &children, 4);
        assert_eq!(
            tree.procs, 0,
            "none of these pids is running, so none is counted"
        );
        assert_eq!(tree.cpu, 0.0);
    }
}
