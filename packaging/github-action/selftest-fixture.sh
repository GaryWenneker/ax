#!/usr/bin/env bash
# Make a pull request for the gate action to check, in the folder given: a
# small crate whose branch changes a function that one test covers, checked
# out as actions/checkout leaves a pull request (one commit deep, detached).
# CI runs the action on it (`uses: ./`), so `action.yml` itself is tested.
set -euo pipefail

root="${1:?usage: selftest-fixture.sh <empty folder>}"
mkdir -p "$root/source/src"
cd "$root/source"

cat >Cargo.toml <<'TOML'
[package]
name = "calc"
version = "0.1.0"
edition = "2021"

[workspace]
TOML
printf 'pub mod price;\n\n#[cfg(test)]\nmod price_test;\n' >src/lib.rs
printf 'pub fn with_tax(cents: i64) -> i64 {\n    cents + cents / 5\n}\n' >src/price.rs
printf 'use crate::price::with_tax;\n\n#[test]\nfn tax_is_a_fifth() {\n    assert_eq!(with_tax(100), 120);\n}\n' >src/price_test.rs
printf 'target/\nCargo.lock\n' >.gitignore

git init -q -b main .
git config user.email ax@example.invalid
git config user.name "ax selftest"
git add -A
git commit -q -m "A price with tax"
git checkout -q -b tax-first
printf 'pub fn with_tax(cents: i64) -> i64 {\n    cents / 5 + cents\n}\n' >src/price.rs
git commit -q -am "Add the tax first"

cd "$root"
git clone -q --bare source origin.git
git clone -q --depth 1 --branch tax-first "file://$root/origin.git" calc
git -C calc checkout -q --detach
printf '%s\n' "$root/calc"
