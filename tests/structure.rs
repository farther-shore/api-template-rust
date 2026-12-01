//! Keeps the layout this template recommends: business rules know nothing
//! about HTTP or Farther Shore, one module reads the environment, and
//! modules depend on each other in one direction. A new module must be
//! placed in `MODULES` to pass.

// Test helpers should fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Every module under `src/`, and the modules of this crate it may use.
const MODULES: &[(&str, &[&str])] = &[
    ("config", &[]),
    ("domain", &[]),
    ("database", &["config"]),
    ("state", &["database", "error"]),
    ("telemetry", &["config"]),
    ("error", &["database", "domain"]),
    ("routes/mod", &[]),
    ("routes/health", &["state"]),
    ("routes/example", &["domain", "error", "state"]),
    ("startup", &["config", "database", "routes", "state"]),
    ("lib", &[]),
    ("main", &[]),
];

/// What business rules must never mention.
const NOT_IN_DOMAIN: &[&str] = &["axum", "farthershore_backend", "tower", "http::", "tokio"];

/// Removes a file's unit-test module, wherever it sits, and keeps the rest.
fn without_tests(source: &str) -> String {
    let Some((before, tests)) = source.split_once("\n#[cfg(test)]\nmod tests {") else {
        return source.to_owned();
    };
    let after = tests.split_once("\n}\n").map_or("", |(_, after)| after);
    format!("{before}\n{after}")
}

fn code_of(module: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(format!("{module}.rs"));
    without_tests(&fs::read_to_string(path).unwrap())
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn files(directory: &Path, prefix: &str, found: &mut Vec<String>) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if entry.file_type().unwrap().is_dir() {
            files(&entry.path(), &format!("{prefix}{name}/"), found);
        } else if let Some(module) = name.strip_suffix(".rs") {
            found.push(format!("{prefix}{module}"));
        }
    }
}

#[test]
fn every_module_is_known_and_depends_only_on_what_it_may() {
    let rules: BTreeMap<&str, &[&str]> = MODULES.iter().copied().collect();
    let mut found = Vec::new();
    files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        "",
        &mut found,
    );
    found.sort();
    let known: Vec<&str> = rules.keys().copied().collect();
    assert_eq!(
        found, known,
        "every file in src/ must be placed in MODULES, and nothing else"
    );

    let top_level: Vec<&str> = known
        .iter()
        .filter_map(|module| module.split('/').next())
        .collect();
    for (module, allowed) in MODULES {
        if matches!(*module, "lib" | "main") {
            continue;
        }
        let code = code_of(module);
        for unfollowable in ["super::", "crate::*", "crate::{", "crate as "] {
            assert!(
                !code.contains(unfollowable),
                "{module}.rs uses {unfollowable}; name what it uses as crate::module::item"
            );
        }
        for (index, _) in code.match_indices("crate::") {
            let name: String = code[index + "crate::".len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            assert!(
                top_level.contains(&name.as_str()),
                "{module}.rs names the unknown module crate::{name}"
            );
            assert!(
                allowed.contains(&name.as_str()),
                "{module}.rs must not depend on crate::{name}; it may use only {allowed:?}"
            );
        }
    }
}

#[test]
fn business_rules_know_nothing_about_http_or_the_sdk() {
    let domain = code_of("domain");
    for forbidden in NOT_IN_DOMAIN {
        assert!(
            !domain.contains(forbidden),
            "domain.rs mentions {forbidden}"
        );
    }
}

#[test]
fn only_the_config_module_reads_the_environment() {
    for (module, _) in MODULES {
        if *module == "config" {
            continue;
        }
        let code = code_of(module);
        for read in [
            "std::env",
            "env::var",
            "env!(",
            "from_default_env",
            "from_env_lossy",
            "EnvFilter::from_env",
            "try_from_env",
        ] {
            assert!(
                !code.contains(read),
                "{module}.rs reads the environment ({read}); only config.rs may"
            );
        }
    }
}

#[test]
fn logs_are_structured() {
    let telemetry = code_of("telemetry");
    assert!(
        telemetry.contains(".json()"),
        "telemetry.rs must offer JSON logs"
    );
    assert!(
        telemetry.contains("std::io::stderr"),
        "logs go to standard error"
    );
}
