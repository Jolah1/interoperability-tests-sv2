//! CLI behavior when a target's certificate does not verify against its configured authority key.

use std::process::Command;

use integration_tests_sv2::{
    mocks::{MockServer, ServerSetupConnection},
    utils::get_available_address,
};
use stratum_apps::stratum_core::common_messages_sv2::Protocol;

/// The spec §4.7.1 test vector key: well-formed, unowned, and not the authority the mock server
/// presents.
const WRONG_AUTHORITY: &str = "9bXiEd8boQVhq7WddEcERUL5tyyJVFYdU8th3HfbNXK3Yw6GRXh";

#[tokio::test]
async fn wrong_authority_key_is_one_target_error_without_scenario_failures() {
    let address = get_available_address();
    let _server = MockServer::new(
        address,
        Some(ServerSetupConnection::new([(Protocol::MiningProtocol, 0)])),
    )
    .await;

    let config = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("wrong-authority.toml");
    std::fs::write(
        &config,
        format!(
            r#"
[[site]]
name = "Wrong key"
authority_public_key = "{WRONG_AUTHORITY}"
mining_server_address = "{address}"
"#
        ),
    )
    .unwrap();

    let output = tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_sv2-compliance"))
            .args(["--config", config.to_str().unwrap()])
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        !output.status.success(),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("target not tested"), "stdout: {stdout}");
    assert!(
        stdout.contains("certificate authentication failed"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("no scenarios ran"), "stdout: {stdout}");
    assert!(
        !stdout.contains("C-SC-"),
        "no scenario result may be attributed to a failed target: {stdout}"
    );
}
