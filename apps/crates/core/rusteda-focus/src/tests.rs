// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use super::*;
use serde_json::{Value, json};

fn sample() -> Value {
    json!({
        "schema": "rusteda.focus.v1", "origin": "rustschem", "seq": 42,
        "targets": [
            {"kind":"instance", "block":"bandgap_top", "path":"/X1/M3", "uid":"u91c2", "net":null, "bit":null},
            {"kind":"net", "block":"bandgap_top", "path":null, "uid":null, "net":"vref", "bit":null}
        ],
        "hint": {"space":"schematic:bandgap_top", "bbox_units":[0,0,10000,10000]},
        "layers":["1/0","5/0"]
    })
}

#[test]
fn exact_multi_target_wire_format_and_strict_schema() {
    let msg: FocusMessage = serde_json::from_value(sample()).unwrap();
    assert_eq!(serde_json::to_value(msg).unwrap(), sample());
    for name in ["instance", "net", "pin", "drc", "lvs", "timing_path"] {
        let kind: FocusTargetKind = serde_json::from_value(json!(name)).unwrap();
        assert_eq!(serde_json::to_value(kind).unwrap(), name);
    }
    let mut bad = sample();
    bad["targets"][0]["bbox_dbu"] = json!([0, 0, 1, 1]);
    assert!(serde_json::from_value::<FocusMessage>(bad).is_err());
    let mut bad = sample();
    bad["schema"] = json!("rusteda.focus.v2");
    assert!(serde_json::from_value::<FocusMessage>(bad).is_err());
}

#[test]
fn suppress_echo_duplicate_and_replayed_focus_across_writers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".rusteda/focus.json");
    let mut a = FocusChannel::new(&path, "rustschem");
    let mut b = FocusChannel::new(&path, "rustlayout");
    assert_eq!(b.poll().unwrap(), None);
    let sample: FocusMessage = serde_json::from_value(sample()).unwrap();
    let first = a.write(sample.targets, sample.hint, sample.layers).unwrap();
    assert_eq!(first.seq, 1);
    assert_eq!(a.poll().unwrap(), None);
    assert_eq!(b.poll().unwrap(), Some(first.clone()));
    assert_eq!(b.poll().unwrap(), None);
    let second = b.write(vec![], None, vec![]).unwrap();
    assert_eq!(second.seq, 2);
    assert_eq!(a.poll().unwrap(), Some(second));
    assert_eq!(b.poll().unwrap(), None);
    fs::write(&path, serde_json::to_vec(&first).unwrap()).unwrap();
    assert_eq!(b.poll().unwrap(), None);
    assert_eq!(a.write(vec![], None, vec![]).unwrap().seq, 3);
}

#[test]
fn atomic_replace_preserves_open_reader_and_serializes_publishers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("focus.json");
    let mut writer = FocusChannel::new(&path, "first");
    let first = writer.write(vec![], None, vec![]).unwrap();
    let old = File::open(&path).unwrap();
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..5)
            .map(|i| {
                let mut channel = FocusChannel::new(&path, format!("publisher-{i}"));
                scope.spawn(move || channel.write(vec![], None, vec![]).unwrap().seq)
            })
            .collect();
        let mut seqs: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        seqs.sort();
        assert_eq!(seqs, [2, 3, 4, 5, 6]);
    });
    assert_eq!(
        serde_json::from_reader::<_, FocusMessage>(old).unwrap(),
        first
    );
    assert_eq!(writer.poll().unwrap().unwrap().seq, 6);
    assert!(
        writer
            .write(vec![], None, vec!["x".repeat(MAX_BYTES as usize)])
            .is_err()
    );
    assert_eq!(
        serde_json::from_reader::<_, FocusMessage>(File::open(&path).unwrap())
            .unwrap()
            .seq,
        6
    );
}

#[test]
fn legacy_bbox_stays_in_layout_space_and_repeated_polls_are_quiet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("focus.json");
    let mut channel = FocusChannel::new(&path, "rustschem");
    let mut legacy = json!({"schema":"rustlayout.focus.v1", "bbox_dbu":[-1,2,3,4],
        "layers":["2/0"], "highlights":[], "message":"focus"});
    fs::write(&path, legacy.to_string()).unwrap();
    let first = channel.poll().unwrap().unwrap();
    assert_eq!(
        FocusChannel::new(&path, "rustlayout").poll().unwrap(),
        Some(first.clone())
    );
    assert!(first.targets.is_empty());
    assert_eq!(first.layers, ["2/0"]);
    assert_eq!(
        first.hint.unwrap(),
        FocusHint {
            space: "layout:dbu".into(),
            bbox_units: [-1, 2, 3, 4]
        }
    );
    assert_eq!(channel.poll().unwrap(), None);
    legacy["bbox_dbu"][0] = json!(0);
    fs::write(&path, legacy.to_string()).unwrap();
    assert_eq!(channel.poll().unwrap().unwrap().seq, 2);
    legacy["seq"] = json!(55);
    fs::write(&path, legacy.to_string()).unwrap();
    assert_eq!(channel.poll().unwrap().unwrap().seq, 55);
    assert_eq!(channel.poll().unwrap(), None);
}
