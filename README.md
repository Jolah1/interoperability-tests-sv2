# interoperability-tests-sv2

Compliance testing for Stratum V2 implementations. Connects to Sv2 endpoints (pools, Job Declarator Servers, Template Providers) and runs a growing suite of spec-conformance scenarios against them, reporting pass/fail per scenario. The endpoints to test are listed in a TOML config file.

Built on top of [`integration_tests_sv2`](https://crates.io/crates/integration_tests_sv2).

## CLI

```sh
cargo run --bin sv2-compliance -- --config targets.toml
```

`--config` defaults to `targets.toml` in the current directory. Every `[[site]]` must set `authority_public_key` to the pool authority public key the target publishes (Sv2 spec §4.7); a missing or malformed key fails the run before any endpoint is contacted. Addresses accept either an IP or a hostname followed by a port (e.g. `stratum.ckpool.org:3336`); hostnames are resolved before the run starts, and an unresolvable one is reported as a failed target without stopping the remaining sites.

A target that accepts no TCP connection is reported once as *unreachable* and its scenarios do not run. The server may be down, or the configured address may be wrong, so this is not a scenario failure. The other targets still run, and the command exits non-zero.

If a target's Noise certificate signature does not verify against its configured authority key, that target is reported once as *not tested* and its scenarios do not run. This is a configuration/authentication error, not a scenario failure: the key may have rotated, or the local file may carry the wrong one. The other targets still run, and the command exits non-zero.

`user_identity` accepts either a literal string or a whole-value ${VAR} environment reference, so credentials can come from CI without being added to the file; a reference whose variable is unset or not UTF-8 fails the run before any endpoint is contacted.

Exits `0` when no scenario fails, no target fails authentication, and every target resolves and is reachable, `1` otherwise; a scenario the endpoint legitimately did not let the client exercise (e.g. a standard-channel scenario against a server that set `REQUIRES_EXTENDED_CHANNELS`) is reported but does not fail the run. See `targets.example.toml` for the config format and `--help` for all options.

Use `--verbose` to also print the underlying resolver message when a hostname fails to resolve.

## Library

The scenario suite is a public API: third-party implementers can add this crate as a dev-dependency and self-certify in their own CI:

```rust
#[tokio::test]
async fn sv2_compliance() {
    let endpoint = interoperability_tests_sv2::endpoint::Endpoint {
        addr: "127.0.0.1:34254".parse().unwrap(),
        app_type: interoperability_tests_sv2::app_type::AppType::MiningServer,
        user_identity: "my_miner".into(),
        authority_public_key: "9auqWEzQDVyd2oe1JVGFLMLHZtCo2FFqZwtKA5gd9xbuEu7PH72"
            .parse()
            .unwrap(),
    };
    let reports = interoperability_tests_sv2::runner::run_suite(&endpoint)
        .await
        .expect("the endpoint is reachable and its certificate verifies against its authority key");
    assert!(!reports.iter().any(|r| r.failed()));
}
```

For TOML batches, `interoperability_tests_sv2::config::Config::from_path` parses the file and `resolve_targets().await` returns `Targets`, whose `resolved` and `unresolved` fields separate targets with a known address from failed lookups. `Targets::is_empty()` reports a config with no addresses at all. `run_suite` returns `Err(TargetError::Unreachable(..))` when no TCP connection could be established, and `Err(TargetError::Authentication(..))` when the certificate signature does not verify against the endpoint's key. In both cases no scenario was run.

## Running the tests

The integration tests come in two kinds, each with its own Cargo target:

- `cargo test --test coverage` runs the scenario suite against a local SRI Template Provider and Pool, from `tests/coverage/` (binaries under `template-provider/` are downloaded on first run).
- `cargo test --test harness` validates the harness under `tests/harness/`. These tests use mock servers and the built CLI to check the suite's own reporting, and need no Sv2 endpoint.

`cargo test` runs both. Set `SV2_TEST_ENDPOINT=host:port` and `SV2_TEST_AUTHORITY_PUBLIC_KEY=<key>` (optionally `SV2_TEST_APP_TYPE`, `SV2_TEST_USER_IDENTITY`) to also run `tests/coverage/remote_endpoint.rs` against a remote endpoint.

## Adding scenarios

Integration tests follow the same split:

- Put tests that run the scenario suite against an Sv2 endpoint in
  `tests/coverage/` and register each module in `tests/coverage/main.rs`.
- Put tests of the harness itself, such as CLI, mock-server, and reporting tests, in
  `tests/harness/` and register each module in `tests/harness/main.rs`.

One module per Sv2 message family under `src/scenarios/{common,mining,...}/`. Scenario IDs are the stable `Proto-MSG-N` references from `COVERAGE.md` (e.g. `"C-SCS-2 used-version-within-range"`). Each scenario is an async fn returning `ScenarioResult` with a `/// Covers: <ID>` doc comment.

Register it in the appropriate `entries()` fn in its submodule, then wire the submodule into the suite fn(s) in `src/scenarios/mod.rs`. Scenario fns are registered only once; suites compose them by inclusion, not duplication.
