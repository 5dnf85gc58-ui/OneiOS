//! The supported OneiOS host phones, as `lib/devices.json` for the OneOS app's device-support check and the switch's
//! host-row warning. The source of truth is `runtime/bridges/hw/host_device.rs`; [`crate::host::TABLE`] mirrors it and
//! `table_matches_the_bridges` keeps the two in sync, so this manifest always says what this tree's xnuhost knows.
//!
//! `oneios-tool devices --json` prints the manifest; `runtime/package.sh` writes it as `lib/devices.json` in every
//! runtime package, beside `lib/switches.json`. A phone added to the host table is in the manifest with no other change.

use std::path::PathBuf;

use clap::Parser;
use serde_json::{json, Value};

use crate::host::HostDevice;

#[derive(Parser)]
pub struct DevicesCli {
    /// print the device manifest as JSON (`lib/devices.json`), else a human table
    #[arg(long)]
    pub json: bool,
    /// a runtime folder the manifest is for; accepted for symmetry with `switches` (the table here is built-in)
    #[arg(long)]
    pub runtime: Option<PathBuf>,
}

pub fn devices_main(cli: DevicesCli) -> i32 {
    let table = crate::host::TABLE;
    if cli.json {
        let list: Vec<Value> = table.iter().map(device_json).collect();
        println!("{}", json!({"devices": list}));
    } else {
        for e in table {
            println!("{:<22} {}", e.name, e.label);
        }
    }
    0
}

/// One host device as a manifest object (the fields the app's device-support check and the switch's warning read).
fn device_json(e: &HostDevice) -> Value {
    json!({
        "name": e.name,
        "label": e.label,
        "models": e.models,
        "devices": e.devices,
        "socs": e.socs,
        "platforms": e.platforms,
        "takeover": e.takeover,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_lists_every_host_row() {
        let v = json!({"devices": crate::host::TABLE.iter().map(device_json).collect::<Vec<_>>()});
        let name = |i: usize| v["devices"][i]["name"].as_str().unwrap();
        // The home device first, and the S23 (issue #111) present as the last host row, matching host.rs's TABLE.
        assert_eq!(name(0), "galaxy-s24-ultra");
        assert_eq!(crate::host::TABLE.len(), v["devices"].as_array().unwrap().len());
        assert!(v["devices"].as_array().unwrap().iter().any(|d| d["name"] == "galaxy-s23"));
        let s23 = &v["devices"].as_array().unwrap()[crate::host::TABLE.len() - 1];
        assert_eq!(s23["models"][0], "SM-S911");
        assert_eq!(s23["socs"][0], "SM8550");
        assert_eq!(s23["takeover"], false);
    }
}