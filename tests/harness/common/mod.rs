//! Shared setup for harness self-tests.

use std::net::SocketAddr;

use integration_tests_sv2::{
    mocks::{MockServer, ServerSetupConnection},
    TEST_AUTHORITY_PUBLIC_KEY,
};
use interoperability_tests_sv2::{
    app_type::AppType,
    endpoint::Endpoint,
    scenarios::{mining_server, ScenarioFn},
};
use stratum_apps::stratum_core::common_messages_sv2::Protocol;

/// Builds an endpoint presenting the shared test authority used by mock servers.
pub fn endpoint(address: SocketAddr, app_type: AppType) -> Endpoint {
    endpoint_with_authority(address, app_type, TEST_AUTHORITY_PUBLIC_KEY)
}

/// Builds an endpoint whose certificate must verify against `authority_public_key`.
pub fn endpoint_with_authority(
    address: SocketAddr,
    app_type: AppType,
    authority_public_key: &str,
) -> Endpoint {
    Endpoint {
        addr: address,
        app_type,
        user_identity: "interoperability_tests_sv2".to_string(),
        authority_public_key: authority_public_key
            .parse()
            .expect("the test authority key is valid"),
    }
}

/// Starts a mock that accepts the Mining Protocol with no setup flags.
pub async fn mock_mining_server(address: SocketAddr) -> MockServer {
    MockServer::new(
        address,
        Some(ServerSetupConnection::new([(Protocol::MiningProtocol, 0)])),
    )
    .await
}

/// Returns the mining-server scenario registered under exactly `id`.
pub fn mining_scenario(id: &str) -> ScenarioFn {
    mining_server()
        .into_iter()
        .find_map(|(name, scenario)| (name.split(' ').next() == Some(id)).then_some(scenario))
        .unwrap_or_else(|| panic!("{id} is registered in the mining server suite"))
}
