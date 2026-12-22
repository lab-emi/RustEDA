#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Run from a recursive checkout. Only the CLI is needed to inspect the contract.
set -eu
cd "$(dirname "$0")/../.."
root=$PWD
case "$1" in
    cli)
        cd apps
        CARGO_TARGET_DIR="$root/.work/target/RustEDA" \
            cargo build --locked --release --no-default-features --bin rusteda
        ;;
    companions)
        for module in RustSys RustROAD RustRCX RustSTA RustLayout RustDRC RustLVS
        do
            bin=$(printf '%s' "$module" | tr '[:upper:]' '[:lower:]')
            cd "$root/modules/$module"
            CARGO_TARGET_DIR="$root/.work/target/$module" \
                cargo build --locked --release --bin "$bin"
        done
        ;;
    *)
        echo 'Choose cli or companions' >&2
        exit 2
        ;;
esac
