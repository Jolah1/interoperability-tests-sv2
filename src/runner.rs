use std::fmt;

use crate::{
    app_type::AppType,
    endpoint::{Endpoint, PreflightError},
    scenarios::{self, ScenarioReport},
};

/// A target-level failure that prevents the suite from running.
#[derive(Debug)]
pub enum TargetError {
    /// No TCP connection to the endpoint could be established, so no scenario could be exercised.
    /// The string is the reason reported by preflight. It says nothing about the endpoint's
    /// compliance: the server may be down, or the configured address may be wrong.
    Unreachable(String),
    /// The endpoint's Noise certificate signature did not verify against the configured authority
    /// key, so no scenario could be exercised. The string is the complete diagnostic from
    /// preflight. This may mean the pool rotated its key or the local configuration carries the
    /// wrong one; it is not evidence that the pool failed a scenario.
    Authentication(String),
}

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(reason) => write!(f, "target unreachable: {reason}"),
            Self::Authentication(message) => write!(f, "target not tested: {message}"),
        }
    }
}

impl std::error::Error for TargetError {}

/// Runs the suite applicable to the endpoint's app type, collecting all failures.
///
/// Each scenario runs in its own task on a fresh connection: a panic (ours or
/// `integration_tests_sv2`'s) becomes a failed report instead of killing the run.
///
/// An endpoint that cannot be reached, or whose certificate does not verify against the configured
/// authority key, returns a [`TargetError`]: the suite cannot run at all, and neither is a
/// compliance failure. Any other Noise handshake failure is reported as a failure of every scenario
/// in the suite.
pub async fn run_suite(endpoint: &Endpoint) -> Result<Vec<ScenarioReport>, TargetError> {
    let suite = match endpoint.app_type {
        AppType::MiningServer => scenarios::mining_server(),
        AppType::JobDeclarationServer => vec![], // no JDS suite until JDP scenarios land
        AppType::TemplateProvider => vec![],     // no TP suite until a TP test exists
    };

    if let Err(error) = endpoint.preflight().await {
        return match error {
            PreflightError::Unreachable(reason) => Err(TargetError::Unreachable(reason)),
            PreflightError::Authentication(_) => {
                Err(TargetError::Authentication(error.to_string()))
            }
            PreflightError::Handshake(_) => Ok(suite
                .into_iter()
                .map(|(id, _)| ScenarioReport {
                    id,
                    result: Err(error.to_string().into()),
                })
                .collect()),
        };
    }

    let mut reports = Vec::new();
    for (id, scenario) in suite {
        let result = match tokio::spawn(scenario(endpoint.clone())).await {
            Ok(r) => r,
            Err(e) => Err(e.to_string().into()),
        };
        reports.push(ScenarioReport { id, result });
    }
    Ok(reports)
}
