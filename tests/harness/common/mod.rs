//! Shared setup for harness self-tests.

use std::net::SocketAddr;

use integration_tests_sv2::TEST_AUTHORITY_PUBLIC_KEY;
use interoperability_tests_sv2::{app_type::AppType, endpoint::Endpoint};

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
