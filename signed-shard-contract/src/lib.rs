//! A contract holding one publisher-signed, versioned blob ("shard").
//!
//! Parameters: `[publisher_vk: 32 bytes][shard_name: 1..=64 bytes UTF-8]`.
//! A client that knows the publisher key can derive every shard's key from
//! its name, so no directory of keys is needed.
//!
//! State: `[version: u64 BE][signature: 64 bytes][payload]`. The signature is
//! ed25519 (checked with `verify_strict`) over `params ‖ version BE ‖ payload`,
//! so a state is bound to exactly one shard of one publisher.
//!
//! Merging keeps the state with the highest version. Two different states with
//! the same version are ordered by signature, then payload (both compared
//! lexicographically), so every peer converges on the same state.
//!
//! Summary: the version as u64 BE (empty for an empty state). Delta: the full
//! state if it is newer than the summary, otherwise empty. A delta is applied
//! exactly like a full state.

use ed25519_dalek::{Signature, VerifyingKey};
use freenet_stdlib::prelude::*;

/// Length of the publisher's ed25519 verifying key at the start of the params.
pub const PUBLISHER_KEY_LEN: usize = 32;
/// Maximum shard name length in bytes.
pub const MAX_SHARD_NAME_LEN: usize = 64;
/// Version (8) + signature (64).
pub const STATE_HEADER_LEN: usize = 8 + 64;
/// Maximum payload length in bytes (4 MiB).
pub const MAX_PAYLOAD_LEN: usize = 4 * 1024 * 1024;

/// Parsed contract parameters.
pub struct ShardParams<'a> {
    pub publisher: VerifyingKey,
    pub shard_name: &'a str,
}

impl<'a> ShardParams<'a> {
    pub fn parse(params: &'a [u8]) -> Result<Self, ContractError> {
        if params.len() <= PUBLISHER_KEY_LEN {
            return Err(ContractError::Other(format!(
                "Parameters must be a {PUBLISHER_KEY_LEN}-byte publisher key followed by a non-empty shard name, got {} bytes",
                params.len()
            )));
        }
        let (key, name) = params.split_at(PUBLISHER_KEY_LEN);
        let key: [u8; PUBLISHER_KEY_LEN] = key.try_into().expect("split at key length");
        let publisher = VerifyingKey::from_bytes(&key)
            .map_err(|e| ContractError::Other(format!("Invalid publisher key: {e}")))?;
        let shard_name = check_shard_name(name)?;
        Ok(Self {
            publisher,
            shard_name,
        })
    }
}

fn check_shard_name(name: &[u8]) -> Result<&str, ContractError> {
    if name.is_empty() || name.len() > MAX_SHARD_NAME_LEN {
        return Err(ContractError::Other(format!(
            "Shard name must be 1..={MAX_SHARD_NAME_LEN} bytes, got {}",
            name.len()
        )));
    }
    std::str::from_utf8(name)
        .map_err(|e| ContractError::Other(format!("Shard name is not valid UTF-8: {e}")))
}

/// Parsed (not yet verified) contract state.
pub struct ShardState<'a> {
    pub version: u64,
    pub signature: [u8; 64],
    pub payload: &'a [u8],
}

impl<'a> ShardState<'a> {
    pub fn parse(state: &'a [u8]) -> Result<Self, ContractError> {
        if state.len() < STATE_HEADER_LEN {
            return Err(ContractError::Other(format!(
                "State must be at least {STATE_HEADER_LEN} bytes (version + signature), got {}",
                state.len()
            )));
        }
        let payload = &state[STATE_HEADER_LEN..];
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(ContractError::Other(format!(
                "Payload is {} bytes, maximum is {MAX_PAYLOAD_LEN}",
                payload.len()
            )));
        }
        Ok(Self {
            version: u64::from_be_bytes(state[..8].try_into().expect("8 bytes")),
            signature: state[8..STATE_HEADER_LEN].try_into().expect("64 bytes"),
            payload,
        })
    }

    /// Checks the signature against the publisher key in `params`.
    /// `params` must be the raw parameter bytes the state is meant for.
    pub fn verify(&self, params: &[u8], publisher: &VerifyingKey) -> Result<(), ContractError> {
        let message = signed_message(params, self.version, self.payload);
        publisher
            .verify_strict(&message, &Signature::from_bytes(&self.signature))
            .map_err(|e| ContractError::Other(format!("Signature verification failed: {e}")))
    }

    /// Merge order: version, then signature, then payload.
    fn rank(&self) -> (u64, &[u8; 64], &[u8]) {
        (self.version, &self.signature, self.payload)
    }
}

fn signed_message(params: &[u8], version: u64, payload: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(params.len() + 8 + payload.len());
    message.extend_from_slice(params);
    message.extend_from_slice(&version.to_be_bytes());
    message.extend_from_slice(payload);
    message
}

fn parse_and_verify<'a>(
    params: &[u8],
    shard: &ShardParams<'_>,
    state: &'a [u8],
) -> Result<ShardState<'a>, ContractError> {
    let parsed = ShardState::parse(state)?;
    parsed.verify(params, &shard.publisher)?;
    Ok(parsed)
}

fn summary_version(summary: &[u8]) -> Result<Option<u64>, ContractError> {
    match summary.len() {
        0 => Ok(None),
        8 => Ok(Some(u64::from_be_bytes(
            summary.try_into().expect("8 bytes"),
        ))),
        n => Err(ContractError::Other(format!(
            "Summary must be empty or an 8-byte version, got {n} bytes"
        ))),
    }
}

pub struct SignedShardContract;

#[contract]
impl ContractInterface for SignedShardContract {
    fn validate_state(
        parameters: Parameters<'static>,
        state: State<'static>,
        _related: RelatedContracts<'static>,
    ) -> Result<ValidateResult, ContractError> {
        let shard = ShardParams::parse(parameters.as_ref())?;
        parse_and_verify(parameters.as_ref(), &shard, state.as_ref())?;
        Ok(ValidateResult::Valid)
    }

    fn update_state(
        parameters: Parameters<'static>,
        state: State<'static>,
        data: Vec<UpdateData<'static>>,
    ) -> Result<UpdateModification<'static>, ContractError> {
        let params = parameters.as_ref();
        let shard = ShardParams::parse(params)?;

        let mut candidates: Vec<&[u8]> = Vec::with_capacity(data.len() + 1);
        for update in &data {
            match update {
                UpdateData::State(s) => candidates.push(s.as_ref()),
                // An empty delta means "nothing newer"; see get_state_delta.
                UpdateData::Delta(d) => {
                    if !d.as_ref().is_empty() {
                        candidates.push(d.as_ref())
                    }
                }
                UpdateData::StateAndDelta { state, delta } => {
                    candidates.push(state.as_ref());
                    if !delta.as_ref().is_empty() {
                        candidates.push(delta.as_ref());
                    }
                }
                UpdateData::RelatedState { .. }
                | UpdateData::RelatedDelta { .. }
                | UpdateData::RelatedStateAndDelta { .. } => {
                    return Err(ContractError::InvalidUpdateWithInfo {
                        reason: "signed-shard-contract has no related contracts".to_string(),
                    });
                }
                // UpdateData is #[non_exhaustive]; reject kinds we don't know.
                _ => {
                    return Err(ContractError::InvalidUpdateWithInfo {
                        reason: "Unsupported update kind".to_string(),
                    });
                }
            }
        }

        // The stored state was validated when it was stored; parsing is enough.
        let mut best = if state.as_ref().is_empty() {
            None
        } else {
            Some(ShardState::parse(state.as_ref())?)
        };
        for candidate in candidates {
            let parsed = parse_and_verify(params, &shard, candidate)?;
            if best.as_ref().is_none_or(|b| parsed.rank() > b.rank()) {
                best = Some(parsed);
            }
        }

        let best = best.ok_or_else(|| ContractError::InvalidUpdateWithInfo {
            reason: "No current state and no non-empty update".to_string(),
        })?;
        let mut merged = Vec::with_capacity(STATE_HEADER_LEN + best.payload.len());
        merged.extend_from_slice(&best.version.to_be_bytes());
        merged.extend_from_slice(&best.signature);
        merged.extend_from_slice(best.payload);
        Ok(UpdateModification::valid(State::from(merged)))
    }

    fn summarize_state(
        _parameters: Parameters<'static>,
        state: State<'static>,
    ) -> Result<StateSummary<'static>, ContractError> {
        if state.as_ref().is_empty() {
            return Ok(StateSummary::from(Vec::new()));
        }
        let parsed = ShardState::parse(state.as_ref())?;
        Ok(StateSummary::from(parsed.version.to_be_bytes().to_vec()))
    }

    fn get_state_delta(
        _parameters: Parameters<'static>,
        state: State<'static>,
        summary: StateSummary<'static>,
    ) -> Result<StateDelta<'static>, ContractError> {
        if state.as_ref().is_empty() {
            return Ok(StateDelta::from(Vec::new()));
        }
        let current = ShardState::parse(state.as_ref())?.version;
        let newer = match summary_version(summary.as_ref())? {
            None => true,
            Some(theirs) => current > theirs,
        };
        if newer {
            Ok(StateDelta::from(state.as_ref().to_vec()))
        } else {
            Ok(StateDelta::from(Vec::new()))
        }
    }
}

/// Helpers for publishers (native only).
#[cfg(any(feature = "publisher", test))]
mod publisher {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    /// The committed, reproducibly built contract wasm (see `build-wasm.sh`).
    pub const CONTRACT_WASM: &[u8] = include_bytes!("../signed_shard_contract.wasm");

    /// Contract parameters for `shard_name` published by `publisher`.
    pub fn params(publisher: &VerifyingKey, shard_name: &str) -> Result<Vec<u8>, ContractError> {
        check_shard_name(shard_name.as_bytes())?;
        let mut params = Vec::with_capacity(PUBLISHER_KEY_LEN + shard_name.len());
        params.extend_from_slice(publisher.as_bytes());
        params.extend_from_slice(shard_name.as_bytes());
        Ok(params)
    }

    /// A signed state for `shard_name` at `version`, ready to PUT/UPDATE.
    pub fn sign_state(
        signing_key: &SigningKey,
        shard_name: &str,
        version: u64,
        payload: &[u8],
    ) -> Result<Vec<u8>, ContractError> {
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(ContractError::Other(format!(
                "Payload is {} bytes, maximum is {MAX_PAYLOAD_LEN}",
                payload.len()
            )));
        }
        let params = params(&signing_key.verifying_key(), shard_name)?;
        let signature = signing_key.sign(&signed_message(&params, version, payload));
        let mut state = Vec::with_capacity(STATE_HEADER_LEN + payload.len());
        state.extend_from_slice(&version.to_be_bytes());
        state.extend_from_slice(&signature.to_bytes());
        state.extend_from_slice(payload);
        Ok(state)
    }

    /// Instance id of the contract given its wasm and parameters.
    pub fn instance_id(wasm: &[u8], params: &[u8]) -> ContractInstanceId {
        ContractInstanceId::from_params_and_code(Parameters::from(params), ContractCode::from(wasm))
    }

    /// Full key (instance id + code hash) for `params` under [`CONTRACT_WASM`].
    pub fn contract_key(params: &[u8]) -> ContractKey {
        ContractKey::from_params_and_code(
            Parameters::from(params),
            ContractCode::from(CONTRACT_WASM),
        )
    }
}

#[cfg(any(feature = "publisher", test))]
pub use publisher::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
