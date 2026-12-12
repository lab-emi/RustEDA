// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

//! Semantic cross-probing channel (`rusteda.focus.v1`) for RustEDA Studio.
//!
//! Bridges selections in [`super::studio::Studio`] with sibling tools (`RustSchem`, `RustLayout`,
//! `RustROAD`) over `.rusteda/focus.json` using atomic renames and `(origin, seq)` echo
//! suppression without any background daemon.

use std::path::{Path, PathBuf};

use rusteda_focus::{FocusChannel, FocusMessage, FocusTarget, FocusTargetKind};

use super::netlist::NetlistView;
use super::snapshot::Snapshot;
use super::studio::Focus;

/// Origin identifier published by RustEDA Studio on the shared focus channel.
pub const STUDIO_ORIGIN: &str = "rusteda-studio";

/// Resolved target inside the current Studio snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedFocus {
    /// Matched a netlist instance row.
    Instance(u32),
    /// Matched a ranked timing path row.
    Path(usize),
}

/// Default focus channel path for a workspace (`<workspace>/.rusteda/focus.json`).
pub fn default_focus_path(workspace: &Path) -> PathBuf {
    workspace.join(".rusteda").join("focus.json")
}

/// Live semantic focus bridge attached to a [`super::studio::Studio`] session.
#[derive(Debug)]
pub struct StudioFocusBridge {
    path: PathBuf,
    channel: FocusChannel,
    last_received: Option<FocusMessage>,
}

impl StudioFocusBridge {
    /// Creates a focus bridge watching and publishing to `path`.
    pub fn new(path: PathBuf) -> Self {
        Self {
            channel: FocusChannel::new(&path, STUDIO_ORIGIN),
            path,
            last_received: None,
        }
    }

    /// Path of the shared focus file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The last non-self message received from a sibling tool.
    pub fn last_received(&self) -> Option<&FocusMessage> {
        self.last_received.as_ref()
    }

    /// Publishes Studio's current semantic focus to sibling tools.
    pub fn publish(&mut self, snapshot: &Snapshot, focus: Focus) -> std::io::Result<FocusMessage> {
        let block = snapshot
            .netlist
            .as_ref()
            .map_or_else(|| "top".to_string(), |nl| nl.module_name().to_string());
        let targets = match focus {
            Focus::Instance(row) => {
                let name = snapshot
                    .netlist
                    .as_ref()
                    .map(|nl| nl.instance_name(row).to_string())
                    .filter(|s| !s.is_empty());
                vec![FocusTarget {
                    kind: FocusTargetKind::Instance,
                    block,
                    path: name,
                    uid: None,
                    net: None,
                    bit: None,
                }]
            }
            Focus::Path(row) => {
                let endpoint = snapshot
                    .timing
                    .as_ref()
                    .and_then(|t| t.row(row))
                    .map(|r| r.endpoint.clone());
                vec![FocusTarget {
                    kind: FocusTargetKind::TimingPath,
                    block,
                    path: endpoint,
                    uid: None,
                    net: None,
                    bit: None,
                }]
            }
        };
        self.channel.write(targets, None, Vec::new())
    }

    /// Polls for an incoming semantic focus update from another tool (self-echoes suppressed).
    pub fn poll(&mut self, snapshot: &Snapshot) -> std::io::Result<Option<ResolvedFocus>> {
        let Some(msg) = self.channel.poll()? else {
            return Ok(None);
        };
        let resolved = resolve_message(snapshot, &msg);
        self.last_received = Some(msg);
        Ok(resolved)
    }
}

/// Resolves an incoming [`FocusMessage`] into Studio's native snapshot coordinate space.
pub fn resolve_message(snapshot: &Snapshot, msg: &FocusMessage) -> Option<ResolvedFocus> {
    for target in &msg.targets {
        match target.kind {
            FocusTargetKind::Instance | FocusTargetKind::LvsMismatch => {
                if let Some(nl) = snapshot.netlist.as_ref()
                    && let Some(path) = target.path.as_deref()
                    && let Some(row) = find_instance_semantic(nl, path)
                {
                    return Some(ResolvedFocus::Instance(row));
                }
            }
            FocusTargetKind::Net | FocusTargetKind::Pin => {
                if let Some(nl) = snapshot.netlist.as_ref() {
                    let net_name = target.net.as_deref().or(target.path.as_deref());
                    if let Some(name) = net_name
                        && let Some(row) = find_instance_on_net(nl, name, target.bit)
                    {
                        return Some(ResolvedFocus::Instance(row));
                    }
                }
            }
            FocusTargetKind::TimingPath => {
                if let Some(timing) = snapshot.timing.as_ref()
                    && let Some(path) = target.path.as_deref()
                    && let Some(row) = timing.rows().iter().find(|r| {
                        r.endpoint == path
                            || r.startpoint == path
                            || r.endpoint.ends_with(&format!("/{path}"))
                            || path.ends_with(&format!("/{}", r.endpoint))
                    })
                {
                    return Some(ResolvedFocus::Path(row.row));
                }
            }
            FocusTargetKind::DrcMarker => {
                if let Some(nl) = snapshot.netlist.as_ref()
                    && let Some(path) = target.path.as_deref()
                    && let Some(row) = find_instance_semantic(nl, path)
                {
                    return Some(ResolvedFocus::Instance(row));
                }
            }
        }
    }
    None
}

fn find_instance_semantic(nl: &NetlistView, query: &str) -> Option<u32> {
    if let Some(row) = nl.find_instance(query) {
        return Some(row);
    }
    let normalized = query.replace('.', "/");
    if let Some(row) = nl.find_instance(&normalized) {
        return Some(row);
    }
    let leaf = normalized.rsplit('/').next().unwrap_or(&normalized);
    if let Some(row) = nl.find_instance(leaf) {
        return Some(row);
    }
    let suffix = format!("/{leaf}");
    (0..nl.instance_count() as u32).find(|&row| {
        let name = nl.instance_name(row);
        name.eq_ignore_ascii_case(&normalized)
            || name.ends_with(&suffix)
            || normalized.ends_with(&format!("/{name}"))
    })
}

fn find_instance_on_net(nl: &NetlistView, query: &str, bit: Option<i64>) -> Option<u32> {
    let base = query.split('[').next().unwrap_or(query);
    let wanted_bit = bit.and_then(|b| i32::try_from(b).ok());
    for net in 0..nl.net_count() as u32 {
        let Some((name, index)) = nl.net_name(net) else {
            continue;
        };
        let matches = (name == query && wanted_bit.is_none())
            || (name == base && (wanted_bit.is_none() || index == wanted_bit));
        if matches && let Some(&pin) = nl.net_pins(net).first() {
            return Some(nl.pin_instance(pin));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn three_tool_focus_round_trip_echo_suppressed_under_300ms() {
        let dir =
            std::env::temp_dir().join(format!("rusteda-studio-focus-rt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let focus_path = dir.join(".rusteda/focus.json");

        let mut studio = FocusChannel::new(&focus_path, STUDIO_ORIGIN);
        let mut schem = FocusChannel::new(&focus_path, "rustschem");
        let mut layout = FocusChannel::new(&focus_path, "rustlayout");

        let t0 = Instant::now();
        let target = FocusTarget {
            kind: FocusTargetKind::Instance,
            block: "sar_adc_top".into(),
            path: Some("uctrl/u_sar_fsm".into()),
            uid: Some("uid-ctrl-01".into()),
            net: None,
            bit: None,
        };
        let m1 = studio
            .write(vec![target.clone()], None, Vec::new())
            .unwrap();
        assert_eq!(m1.seq, 1);
        // Self-echo is suppressed.
        assert!(studio.poll().unwrap().is_none());

        // RustSchem and RustLayout both receive the exact semantic target.
        let r_schem = schem.poll().unwrap().expect("rustschem receives focus");
        let r_layout = layout.poll().unwrap().expect("rustlayout receives focus");
        assert_eq!(r_schem.origin, STUDIO_ORIGIN);
        assert_eq!(r_schem.targets, vec![target.clone()]);
        assert_eq!(r_layout.targets, vec![target]);

        // RustLayout replies with an LVS/Net target; Studio receives it cleanly.
        let reply_target = FocusTarget {
            kind: FocusTargetKind::Net,
            block: "sar_adc_top".into(),
            path: None,
            uid: None,
            net: Some("vdac".into()),
            bit: None,
        };
        let m2 = layout
            .write(vec![reply_target.clone()], None, vec!["Metal3".into()])
            .unwrap();
        assert_eq!(m2.seq, 2);
        assert!(layout.poll().unwrap().is_none());
        let back_studio = studio.poll().unwrap().expect("studio receives reply");
        assert_eq!(back_studio.origin, "rustlayout");
        assert_eq!(back_studio.targets, vec![reply_target]);
        let back_schem = schem.poll().unwrap().expect("schem receives reply");
        assert_eq!(back_schem.seq, 2);

        // Second poll yields zero echoes across all three tools.
        assert!(studio.poll().unwrap().is_none());
        assert!(schem.poll().unwrap().is_none());
        assert!(layout.poll().unwrap().is_none());

        let elapsed = t0.elapsed();
        assert!(
            elapsed.as_millis() <= 300,
            "3-tool round-trip took {} ms (> 300 ms)",
            elapsed.as_millis()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
