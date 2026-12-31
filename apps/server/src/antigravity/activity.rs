//! Turn liveness for `agy`. It can wait silently on a native shell command
//! while the command writes to its task log.

#![expect(
    clippy::disallowed_types,
    reason = "Antigravity's native ACP tool-call fields"
)]

use super::child_work;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, SystemTime};
use tokio::time::Instant;

const INACTIVITY_LIMIT: Duration = Duration::from_secs(15 * 60);
const MAX_COMMAND_WAIT: Duration = Duration::from_secs(60 * 60);
const CPU_QUIET_AFTER: Duration = Duration::from_secs(30);
const CPU_POLL_INTERVAL: Duration = Duration::from_secs(30);
/// Minimum descendant CPU advance (ms) between samples to count as real work.
const CPU_MIN_DELTA_MS: u64 = 100;

/// The integration tests shorten the 15-minute window.
pub fn inactivity_limit() -> Duration {
    std::env::var("DOMOVOI_ANTIGRAVITY_INACTIVITY_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(INACTIVITY_LIMIT, |ms| {
            Duration::from_millis(ms.max(50)).min(INACTIVITY_LIMIT)
        })
}

#[derive(Default)]
struct Command {
    started: Option<Instant>,
    awaiting_permission: bool,
    wait: Option<Duration>,
    step: Option<i64>,
    log_stamp: Option<(u64, SystemTime)>,
}

pub struct Activity {
    pub last_progress: Instant,
    pub source: &'static str,
    commands: HashMap<String, Command>,
    last_tree_cpu: Option<HashMap<u32, u64>>,
    cpu_checked_at: Option<Instant>,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            last_progress: Instant::now(),
            source: "prompt",
            commands: HashMap::new(),
            last_tree_cpu: None,
            cpu_checked_at: None,
        }
    }
}

fn is_command(call: &Value) -> bool {
    call["name"] == "run_command" && call["_meta"]["is_mcp_tool_call"] != true
}

fn notification_wait(call: &Value) -> Option<Duration> {
    ["rawInput", "args"]
        .into_iter()
        .find_map(|source| {
            call[source]["NotificationTimeoutSeconds"]
                .as_u64()
                .filter(|n| *n > 0)
        })
        .map(|seconds| Duration::from_secs(seconds).min(MAX_COMMAND_WAIT))
}

impl Activity {
    pub fn progress(&mut self, source: &'static str) {
        self.last_progress = Instant::now();
        self.source = source;
    }

    pub fn deadline(&self, inactivity: Duration) -> Instant {
        let quiet = self.last_progress + inactivity;
        self.commands
            .values()
            .filter_map(|command| Some(command.started? + command.wait?))
            .fold(quiet, Instant::max)
    }

    pub fn running_commands(&self) -> usize {
        self.commands
            .values()
            .filter(|command| command.started.is_some())
            .count()
    }

    pub fn tool_update(&mut self, id: &str, call: &Value, changed: bool) {
        if !changed {
            return;
        }
        self.progress("ACP tool update");
        if !is_command(call) {
            return;
        }
        match call["status"].as_str() {
            Some(status @ ("pending" | "in_progress")) => {
                let command = self.commands.entry(id.to_owned()).or_default();
                command.wait = command.wait.or_else(|| notification_wait(call));
                if status == "pending" {
                    command.started = None;
                } else if !command.awaiting_permission {
                    command.started.get_or_insert_with(Instant::now);
                }
            }
            Some("completed" | "failed" | "cancelled" | "canceled") => {
                self.commands.remove(id);
            }
            _ => {}
        }
    }

    pub fn permission_requested(&mut self, id: &str, call: &Value) {
        if !id.is_empty() && (self.commands.contains_key(id) || is_command(call)) {
            let command = self.commands.entry(id.to_owned()).or_default();
            command.wait = command.wait.or_else(|| notification_wait(call));
            command.awaiting_permission = true;
            command.started = None;
        }
    }

    pub fn permission_answered(&mut self, id: &str, allowed: bool) {
        if !allowed {
            self.commands.remove(id);
        } else if let Some(command) = self.commands.get_mut(id) {
            command.awaiting_permission = false;
            command.started = Some(Instant::now());
        }
    }

    pub fn poll_commands(&mut self, profile: &Path, session: &str, mark: Option<i64>) {
        let Some(mark) = mark else { return };
        let unresolved: HashSet<&str> = self
            .commands
            .iter()
            .filter(|(_, command)| command.started.is_some() && command.step.is_none())
            .map(|(id, _)| id.as_str())
            .collect();
        if !unresolved.is_empty() {
            for (id, idx) in child_work::command_steps(profile, session, mark, &unresolved) {
                if let Some(command) = self.commands.get_mut(&id) {
                    command.step = Some(idx);
                }
            }
        }

        let now = Instant::now();
        let wall_time = SystemTime::now();
        for command in self
            .commands
            .values_mut()
            .filter(|command| command.started.is_some())
        {
            let Some(stamp) = command
                .step
                .and_then(|idx| child_work::command_log_stamp(profile, session, idx))
            else {
                continue;
            };
            let (len, modified) = stamp;
            let progress = match command.log_stamp.replace(stamp) {
                Some((old_len, old_modified)) if len > old_len || modified > old_modified => {
                    Some(now)
                }
                // A late first read can discover old output. Use the write's
                // time so discovery alone cannot buy another inactivity window.
                None if len > 0 => wall_time
                    .duration_since(modified)
                    .ok()
                    .and_then(|age| now.checked_sub(age)),
                _ => None,
            };
            if let Some(at) = progress.filter(|at| *at > self.last_progress) {
                self.last_progress = at;
                self.source = "native task log";
            }
        }
    }

    /// Checks whether any strict descendant of `root_pid` accumulated CPU work
    /// while a `run_command` is active (e.g., silent `rustc` fat LTO / builds).
    /// Only polls once a running command has been quiet for `CPU_QUIET_AFTER`,
    /// at most every `CPU_POLL_INTERVAL`, and stops extending once every
    /// running command has passed `MAX_COMMAND_WAIT`.
    pub fn poll_command_cpu(&mut self, root_pid: u32) {
        let now = Instant::now();
        if !self.should_poll_cpu(now) {
            return;
        }
        self.cpu_checked_at = Some(now);
        if let Some(sample) = sample_descendant_cpu(root_pid) {
            self.record_tree_cpu(sample, now);
        }
    }

    fn should_poll_cpu(&mut self, now: Instant) -> bool {
        let has_eligible = self.commands.values().any(|command| {
            command
                .started
                .is_some_and(|started| now.saturating_duration_since(started) < MAX_COMMAND_WAIT)
        });
        if !has_eligible {
            self.last_tree_cpu = None;
            self.cpu_checked_at = None;
            return false;
        }
        if now.saturating_duration_since(self.last_progress) < CPU_QUIET_AFTER {
            return false;
        }
        self.cpu_checked_at
            .is_none_or(|at| now.saturating_duration_since(at) >= CPU_POLL_INTERVAL)
    }

    fn record_tree_cpu(&mut self, sample: HashMap<u32, u64>, now: Instant) -> bool {
        let advanced = match &self.last_tree_cpu {
            None => false,
            Some(prev) => {
                let delta: u64 = sample
                    .iter()
                    .map(|(pid, cpu)| cpu.saturating_sub(prev.get(pid).copied().unwrap_or(0)))
                    .sum();
                delta >= CPU_MIN_DELTA_MS
            }
        };
        self.last_tree_cpu = Some(sample);
        if advanced && now > self.last_progress {
            self.last_progress = now;
            self.source = "command cpu";
        }
        advanced
    }
}

fn sample_descendant_cpu(root_pid: u32) -> Option<HashMap<u32, u64>> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut sys = System::new().ok()?;
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cpu(),
    );
    let root = Pid::from_u32(root_pid);
    let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for (pid, proc_) in sys.processes() {
        if let Some(parent) = proc_.parent() {
            children.entry(parent).or_default().push(*pid);
        }
    }
    let mut stack = children.remove(&root).unwrap_or_default();
    let mut out = HashMap::new();
    while let Some(pid) = stack.pop() {
        if let Some(proc_) = sys.process(pid) {
            out.insert(pid.as_u32(), proc_.accumulated_cpu_time());
        }
        if let Some(next) = children.remove(&pid) {
            stack.extend(next);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn notification_wait_uses_positive_integer_seconds_and_caps_them() {
        for invalid in [json!(0), json!(-10), json!(2.5), json!("900")] {
            assert_eq!(
                notification_wait(&json!({"rawInput": {"NotificationTimeoutSeconds": invalid}})),
                None
            );
        }
        assert_eq!(
            notification_wait(&json!({"args": {"NotificationTimeoutSeconds": 1200}})),
            Some(Duration::from_secs(1200))
        );
        assert_eq!(
            notification_wait(&json!({"rawInput": {"NotificationTimeoutSeconds": u64::MAX}})),
            Some(MAX_COMMAND_WAIT)
        );
    }

    #[test]
    fn declared_wait_starts_after_approval_and_closes_with_its_command() {
        let mut activity = Activity::default();
        let running = json!({"name": "run_command", "status": "in_progress", "rawInput": {"NotificationTimeoutSeconds": 1200}});
        activity.tool_update("call", &running, true);
        let original_start = activity.commands["call"].started.unwrap();
        let future = original_start + Duration::from_secs(1200);
        assert_eq!(activity.deadline(INACTIVITY_LIMIT), future);

        activity.permission_requested("call", &running);
        activity.tool_update("call", &running, false);
        assert_eq!(
            activity.deadline(INACTIVITY_LIMIT),
            activity.last_progress + INACTIVITY_LIMIT
        );

        activity.permission_answered("call", true);
        let approved_deadline = activity.deadline(INACTIVITY_LIMIT);
        activity.tool_update("call", &running, false);
        assert_eq!(activity.deadline(INACTIVITY_LIMIT), approved_deadline);

        activity.tool_update(
            "call",
            &json!({"name": "run_command", "status": "completed"}),
            true,
        );
        assert_eq!(activity.running_commands(), 0);
        assert_eq!(
            activity.deadline(INACTIVITY_LIMIT),
            activity.last_progress + INACTIVITY_LIMIT
        );
    }

    #[test]
    fn silent_running_command_with_advancing_cpu_stays_alive_up_to_cap() {
        let mut activity = Activity::default();
        let start = Instant::now();
        activity.last_progress = start;
        activity.tool_update(
            "call",
            &json!({"name": "run_command", "status": "in_progress"}),
            true,
        );
        activity.commands.get_mut("call").unwrap().started = Some(start);
        activity.last_progress = start;

        let t1 = start + Duration::from_secs(60);
        assert!(activity.should_poll_cpu(t1));
        assert!(!activity.record_tree_cpu(HashMap::from([(42, 500)]), t1));
        assert_eq!(activity.last_progress, start, "baseline does not extend");

        let t2 = start + Duration::from_secs(120);
        assert!(!activity.record_tree_cpu(HashMap::from([(42, 550)]), t2));
        assert_eq!(activity.last_progress, start, "tiny idle jitter ignored");

        let t3 = start + Duration::from_secs(180);
        assert!(activity.record_tree_cpu(HashMap::from([(42, 900)]), t3));
        assert_eq!(activity.last_progress, t3);
        assert_eq!(activity.source, "command cpu");

        // Short-lived replacement child PID also counts as progress.
        let t4 = start + Duration::from_secs(240);
        assert!(activity.record_tree_cpu(HashMap::from([(99, 250)]), t4));
        assert_eq!(activity.last_progress, t4);

        // After MAX_COMMAND_WAIT, CPU polling stops extending the turn.
        assert!(!activity.should_poll_cpu(start + MAX_COMMAND_WAIT));
    }

    #[test]
    fn idle_turn_without_running_commands_skips_cpu_polling() {
        let mut activity = Activity::default();
        activity.last_progress = Instant::now() - Duration::from_secs(120);
        assert!(!activity.should_poll_cpu(Instant::now()));
    }
}
