# shellcheck shell=bash
# The planted bugs that tools/plants.txt names. prove-checks runs each one in a copy of the tree.
# shellcheck disable=SC2329 # prove-checks calls each function by its name

time=crates/time/src/lib.rs
main=crates/app/src/main.rs
args=crates/app/src/args.rs

plant_unreviewed_tool() { sed -i -E 's/^(ARG PARANOID_TOOLS_REV=).*/\10000000000000000000000000000000000000000/' Dockerfile; }
plant_inexact_pin() { sed -i 's/^proptest = { version = "=/proptest = { version = "/' Cargo.toml; }
plant_uninherited_dependency() { sed -i 's/^proptest.workspace = true/proptest = "=1.12.0"/' crates/time/Cargo.toml; }
plant_short_git_commit() { sed -i 's|^proptest = .*|proptest = { git = "https://example.invalid/proptest", rev = "0123456" }|' Cargo.toml; }
plant_forgotten_crate() { sed -i '/^capstan-time$/d' tools/panic-crates.txt; }
plant_member_without_lints() { sed -i '/^\[lints\]/,$d' crates/app/Cargo.toml; }
plant_hidden_character() { printf '// \342\200\256\n' >> "$main"; }
plant_unexplained_constant() { sed -i '/^\/\/\/ Hours, minutes and seconds\. Days/d' "$time"; }
plant_secret() { printf '// %s%s\n' AKIA ABCDEFGHIJKLMNOP >> "$main"; }
# shellcheck disable=SC2016 # the variable is for the planted script
plant_unquoted_variable() { sed -i 's|^copy=.*|copy=$PWD/.cache/deny; ls $copy|' tools/deny; }
plant_script_not_executable() { chmod -x tools/deny; }
plant_stale_plant() { sed -i 's/use std::fmt;\$/use std::absent;$/' tools/plants.sh; }
plant_unformatted() { sed -i 's/^use std::fmt;$/use   std::fmt;/' "$time"; }
plant_unwrap() { sed -i 's/^    digits.parse().map_err(.*/    Ok(digits.parse().unwrap())/' "$time"; }
plant_unsafe_block() { printf '\npub fn planted() {\n    unsafe { std::hint::unreachable_unchecked() }\n}\n' >> "$time"; }
plant_unchecked_sum() { sed -i 's/seconds = sum.ok_or(Error::TooFar)?;/seconds = sum.ok_or(Error::TooFar)? + number;/' "$time"; }
plant_manifest_warning() { sed -i 's/^publish.workspace = true/&\nplanted = true/' crates/app/Cargo.toml; }
plant_refused_licence() { sed -i 's/^allow = \["MIT", /allow = [/' deny.toml; }
plant_dev_dependencies_unseen() { sed -i '/dev-dependencies\\\]/d' tools/deny; }
plant_debug_only() { printf '\n#[cfg(not(debug_assertions))]\ncompile_error!("planted: not in release");\n' >> "$time"; }
# In the release build alone, which is the one panic-sites reads: the tests would catch it first.
plant_new_panic() { sed -i 's/^    let missing = /    #[cfg(not(debug_assertions))]\n    let _ = digits.split_at(digits.len() \/ 2);\n&/' "$time"; }
plant_limit_off_by_one() { sed -i 's/number >= 60/number > 60/' "$time"; }
plant_sign_accepted() { sed -i 's/^    if digits.is_empty() || .*/    if digits.is_empty() {/' "$time"; }
plant_fraction_misplaced() { sed -i 's/FRACTION_DIGITS.saturating_sub(digits.len())/FRACTION_DIGITS.saturating_sub(digits.len().max(2))/' "$time"; }
plant_second_time_wins() { sed -i 's/if at.replace(time).is_some() {/if at.replace(time).is_some_and(|own| own != time) {/' "$args"; }
plant_endless_loop() { sed -i 's/^        let mut seconds = 0_u64;/        while std::hint::black_box(!text.is_empty()) {\n            std::hint::spin_loop();\n        }\n&/' "$time"; }
plant_wrong_status() { sed -i 's/ExitCode::FAILURE/ExitCode::from(3)/' "$main"; }
plant_lost_test() { sed -i 'N;/^#\[test\]\nfn every_error_says_what_is_wrong/,/^}/d;P;D' crates/time/tests/offset.rs; }
