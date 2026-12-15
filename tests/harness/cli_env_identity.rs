use std::{
    path::Path,
    process::{Command, Output},
};

/// Runs the built CLI against `contents`, setting or removing each entry in
/// `env` on the child process, so the test never touches its own environment.
fn run_cli(config_name: &str, contents: &str, env: &[(&str, Option<&str>)]) -> Output {
    let config = Path::new(env!("CARGO_TARGET_TMPDIR")).join(config_name);
    std::fs::write(&config, contents).unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_sv2-compliance"));
    command.args(["--config", config.to_str().unwrap()]);
    for &(key, value) in env {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }

    command.output().unwrap()
}

const CONFIG: &str = r#"
[[site]]
name = "Local"
authority_public_key = "9auqWEzQDVyd2oe1JVGFLMLHZtCo2FFqZwtKA5gd9xbuEu7PH72"
mining_server_address = "localhost:9"
user_identity = "${SV2_TEST_ENV_IDENTITY}"
"#;

#[test]
fn cli_uses_an_environment_identity_without_printing_it() {
    let sentinel = "sv2-env-identity-sentinel";
    let output = run_cli(
        "env-identity.toml",
        CONFIG,
        &[("SV2_TEST_ENV_IDENTITY", Some(sentinel))],
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // The endpoint is dead, so the run fails, but it must fail on the
    // endpoint, not while parsing the config.
    assert!(
        !output.status.success(),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(!stderr.contains("failed to parse"), "stderr: {stderr}");
    assert!(
        stdout.contains("Local: MiningServer at localhost:9"),
        "stdout: {stdout}"
    );
    assert!(
        !stdout.contains(sentinel),
        "identity leaked to stdout: {stdout}"
    );
    assert!(
        !stderr.contains(sentinel),
        "identity leaked to stderr: {stderr}"
    );
}

#[test]
fn cli_rejects_an_unset_environment_identity() {
    let output = run_cli(
        "env-identity-missing.toml",
        CONFIG,
        &[("SV2_TEST_ENV_IDENTITY", None)],
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        !output.status.success(),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        !stdout.contains("Local:"),
        "no target should run before the config error: {stdout}"
    );
    assert!(stderr.contains("SV2_TEST_ENV_IDENTITY"), "stderr: {stderr}");
    assert!(stderr.contains("not set"), "stderr: {stderr}");
}
