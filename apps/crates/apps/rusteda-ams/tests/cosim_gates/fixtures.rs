// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 RustEDA Studio contributors

use rusteda_ams::AmsRunConfig;
use std::path::Path;

pub(super) fn sar_fixtures_available(cfg: &AmsRunConfig, dir: &Path) -> bool {
    assert!(
        !cfg.analog.osdi.is_empty(),
        "missing SAR model configuration"
    );
    for include in &cfg.analog.includes {
        assert!(dir.join(include).is_file(), "missing SAR input {include:?}");
    }
    let missing: Vec<_> = cfg
        .analog
        .osdi
        .iter()
        .filter(|model| !dir.join(model).is_file())
        .collect();
    if missing.is_empty() {
        return true;
    }
    let external = missing.iter().all(|model| {
        model.parent() == Some(Path::new("../../../.work/osdi"))
            && matches!(
                model.file_name().and_then(|n| n.to_str()),
                Some("sar_cmp.osdi" | "sar_cdac.osdi" | "psp103.osdi" | "psp103_nqs.osdi")
            )
    });
    if external && std::env::var("RUSTEDA_AMS_ALLOW_MISSING_FIXTURES").as_deref() == Ok("1") {
        eprintln!("[Bench B] SKIPPED missing external fixtures {missing:?}");
        return false;
    }
    panic!("missing SAR fixtures {missing:?}");
}
