//! Tests for the harness itself: they use mocks and the built CLI, so no endpoint is needed.

mod authority_key;
mod c_sc_7_probe;
mod cli_authentication;
mod cli_env_identity;
mod cli_unresolved;
mod common;
mod dead_endpoint;
mod extranonce_size_limit_probe;
mod extranonce_size_probe;
mod m_osmc_3;
mod refused_channel_open;
mod setup_connection_close;
mod unopened_extended_channel;
mod unopened_standard_channel;
