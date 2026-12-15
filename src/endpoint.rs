use std::{fmt, net::SocketAddr, time::Duration};

use stratum_apps::{
    key_utils::Secp256k1PublicKey,
    network_helpers::{self, Error as NetworkError},
    stratum_core::{
        codec_sv2::Error as CodecError,
        noise_sv2::{CertificateError, Error as NoiseError},
    },
};

use crate::app_type::AppType;

const CONNECT_BUDGET: Duration = Duration::from_secs(3);

/// An Sv2 endpoint under test.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub addr: SocketAddr,
    pub app_type: AppType,
    pub user_identity: String,
    /// The pool authority public key the endpoint's Noise certificate must verify against.
    pub authority_public_key: Secp256k1PublicKey,
}

/// Why the preflight connection to an endpoint failed.
#[derive(Debug)]
pub enum PreflightError {
    /// No TCP connection could be established within the preflight budget.
    Unreachable(String),
    /// The endpoint's Noise certificate signature did not verify against the configured authority
    /// key.
    Authentication(String),
    /// The Noise handshake failed for a reason other than an authority-key mismatch.
    Handshake(String),
}

impl fmt::Display for PreflightError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(reason) => write!(f, "endpoint unreachable: {reason}"),
            Self::Authentication(reason) => write!(
                f,
                "certificate authentication failed: {reason}; check the configured authority_public_key"
            ),
            Self::Handshake(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for PreflightError {}

impl Endpoint {
    /// Fails fast when the endpoint is unreachable or refuses the Noise handshake, instead of
    /// stalling every scenario on a message timeout.
    ///
    /// TCP connect retries within the budget: a freshly started local service may not be listening
    /// yet, while a dead endpoint refuses every attempt instantly. The budget bounds the whole
    /// retry loop, since a single connect to an address that drops packets only returns once the
    /// kernel gives up on SYN retries, long after any reasonable wait. The handshake then gets its
    /// own budget on the open stream, as the responder may accept TCP and never answer.
    ///
    /// A certificate whose signature does not verify against [`Endpoint::authority_public_key`] is
    /// reported separately from other handshake failures (including certificate version and
    /// validity-window failures), so the caller can report a target-level
    /// configuration/authentication error rather than failures of the pool's scenarios.
    pub async fn preflight(&self) -> Result<(), PreflightError> {
        let mut last_error = None;
        let stream = tokio::time::timeout(CONNECT_BUDGET, async {
            loop {
                match tokio::net::TcpStream::connect(self.addr).await {
                    Ok(stream) => return stream,
                    Err(e) => last_error = Some(e),
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .map_err(|_| match last_error {
            Some(e) => PreflightError::Unreachable(e.to_string()),
            None => {
                PreflightError::Unreachable(format!("connect timed out after {CONNECT_BUDGET:?}"))
            }
        })?;

        let outcome = tokio::time::timeout(
            CONNECT_BUDGET,
            network_helpers::connect_with_noise(stream, self.authority_public_key),
        )
        .await;
        match outcome {
            Ok(Ok(_stream)) => Ok(()),
            Ok(Err(error)) if is_authority_mismatch_error(&error) => {
                Err(PreflightError::Authentication(error.to_string()))
            }
            Ok(Err(error)) => Err(PreflightError::Handshake(format!(
                "Noise handshake with endpoint failed: {error}"
            ))),
            Err(_) => Err(PreflightError::Handshake(format!(
                "Noise handshake with endpoint timed out after {CONNECT_BUDGET:?}"
            ))),
        }
    }
}

/// Whether `error` is a certificate signature failure, the only `InvalidCertificate` reason that
/// can mean the configured authority key and the certificate the endpoint presented do not match.
fn is_authority_mismatch_error(error: &NetworkError) -> bool {
    matches!(
        error,
        NetworkError::CodecError(CodecError::NoiseSv2Error(NoiseError::InvalidCertificate {
            reason: CertificateError::InvalidSignature,
            ..
        }))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use stratum_apps::stratum_core::noise_sv2::SignatureNoiseMessage;

    fn invalid_certificate_error(reason: CertificateError) -> NetworkError {
        NetworkError::CodecError(CodecError::NoiseSv2Error(NoiseError::InvalidCertificate {
            signature_noise_message: SignatureNoiseMessage {
                version: 0,
                valid_from: 0,
                not_valid_after: 0,
                signature: [0; 64],
            },
            reason,
        }))
    }

    #[test]
    fn only_invalid_signature_is_an_authority_mismatch() {
        assert!(is_authority_mismatch_error(&invalid_certificate_error(
            CertificateError::InvalidSignature
        )));

        for reason in [
            CertificateError::UnsupportedVersion { version: 1 },
            CertificateError::EmptyValidityWindow {
                valid_from: 10,
                not_valid_after: 5,
            },
            CertificateError::NotYetValid {
                valid_from: 10,
                now: 0,
            },
            CertificateError::Expired {
                not_valid_after: 10,
                now: 20,
            },
        ] {
            assert!(!is_authority_mismatch_error(&invalid_certificate_error(
                reason
            )));
        }
    }
}
