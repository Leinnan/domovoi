//! The warning shown while the machine the server runs on is nearly out of
//! memory or disk. One that is only busy is working as intended.

use crate::model::{Connection, Model};
use crate::present::bytes_label;
use crate::view::MachineWarningView;
use domovoi_model::typed::HostPressureLevel;

pub fn view(model: &Model) -> Option<MachineWarningView> {
    // After the connection is lost the last word is old, not a warning.
    if model.connection != Connection::Connected {
        return None;
    }
    let pressure = &model.host_pressure;
    let (since, hidden) = (&pressure.severe_since, &model.hidden_pressure);
    let memory = pressure.memory == HostPressureLevel::Severe
        && (since.memory.is_none() || since.memory != hidden.memory);
    let disk = pressure.disk == HostPressureLevel::Severe
        && (since.disk.is_none() || since.disk != hidden.disk);
    let place = model
        .active_environment()
        .map(|environment| environment.label.as_str())
        .filter(|label| !label.is_empty())
        .unwrap_or("The server's machine");
    let free = pressure
        .disk_free_bytes
        .map(|free| format!("About {} free. ", bytes_label(free as f64)))
        .unwrap_or_default();
    let (short, detail) = match (memory, disk) {
        (false, false) => return None,
        (true, false) => (
            "memory",
            "Agents may slow down or be stopped by the system. Stopping threads you don't need helps.".to_owned(),
        ),
        (false, true) => (
            "disk space",
            format!("{free}Agents fail when the disk is full. Old worktrees are a good place to look."),
        ),
        (true, true) => (
            "memory and disk space",
            format!("{free}Agents may slow down, fail or be stopped by the system."),
        ),
    };
    Some(MachineWarningView {
        title: format!("{place} is low on {short}"),
        detail,
    })
}
